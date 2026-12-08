//! Per-point analysis (docs/ALGORITHME.md §5.5, §5.6): blur, final position, variance.
//!
//! Everything is computed on a small window of raw pixels around the point, in the
//! localisation channels (gamma-encoded sRGB by default, Oklab L alone for JPEG), projected on
//! the colour difference across the edge weighted by the noise (a matched filter): one scalar
//! image whose noise variance is 1 and whose step is the signal-to-noise ratio.
//!
//! The window is read along the dominant axis, without interpolation (§18.1, R5): `k` runs
//! along the axis (across the edge), `i` along the other image axis. An edge whose normal makes
//! the angle φ with the axis is seen 1/cos φ wider along `k`.

use super::chain::PixelIndex;
use super::{BlurMethod, EdgeConfig, LocSpace, Localizer};
use crate::RgbaImage;
use crate::analysis::Analysis;
use crate::calib::ScaleTables;
use crate::num::math::{exp, ln};
use crate::num::special::{normal_cdf, normal_pdf};
use crate::raster::gauss::Kernel;
use crate::raster::oklab::linear_lut;
use crate::raster::plane::mirror;

/// \[theory] Variance of a unit box (the pixel) and of the two-point central difference.
pub const BOX_VAR: f64 = 1.0 / 12.0;
pub const DIFF_VAR: f64 = 1.0 / 3.0;

/// \[calibration] Edges blurrier than this are localised by the erf fit, sharper ones by the partial-area
/// effect or Devernay (§5.5).
pub const SHARP_MAX_BLUR: f64 = 0.7;

/// \[taste] A JPEG edge is localised on lightness alone only if its signal-to-noise ratio there is at
/// least this, and this share of the ratio on the three colour channels.
const MIN_LIGHTNESS_SNR: f64 = 4.0;
const LIGHTNESS_SHARE: f64 = 0.5;

/// \[budget] The erf fit uses 2·cols + 1 columns: as few as give a predicted error under `ERF_TARGET` px
/// (a wider window averages more noise, but rounds corners and correlates neighbours more).
const ERF_MIN_COLS: i32 = 2;
const ERF_MAX_COLS: i32 = 4;
const ERF_TARGET: f64 = 0.03;

/// \[theory] A point is on a ramp if, this many pixels from its maximum, the response is still above
/// this share of the maximum (an edge of blur 4 px keeps 35 %).
const RAMP_REACH: i32 = 6;
const RAMP_SHARE: f64 = 0.7;

/// \[theory] Squared blur (px²) beyond which the estimators are not trusted at all: the response hardly
/// decays across the "edge", which is a ramp.
const RAMP_BLUR_SQ: f64 = 100.0;

/// \[taste] Points averaged on each side for the blur of a straight run, and the largest turn of the
/// normal inside a run (cos 20°).
const RUN: i64 = 8;
const RUN_COS: f32 = 0.94;

/// A point as the detection left it.
#[derive(Debug, Clone, Copy)]
pub struct Seed {
    pub px: u32,
    pub py: u32,
    pub horizontal: bool,
    /// Oriented normal (towards the brighter side).
    pub nx: f32,
    pub ny: f32,
    /// Detection offset along the axis.
    pub eta: f32,
}

/// What the first pass measures at a point.
#[derive(Debug, Clone, Copy)]
pub struct Measure {
    /// The profile was usable.
    pub ok: bool,
    /// Pixel of the maximum along the axis, relative to the seed pixel (−2..=2).
    pub shift: i8,
    /// Offset of the edge from that pixel's centre along the axis (|η| ≤ ½), uncorrected.
    pub eta: f32,
    /// `|n_axis|`.
    pub cos: f32,
    /// Squared peak of the axis derivative at the first and second scale (NaN: unusable).
    pub peak_a: f32,
    pub peak_b: f32,
    /// −½ × second difference of ln D²: 1/s² along the axis at the first scale.
    pub inv_s2: f32,
    /// Another edge crosses the window within the reach of the localisers.
    pub crowded: bool,
    /// The response does not decay away from its maximum: a ramp, not an edge.
    pub ramp: bool,
}

impl Measure {
    /// \[technique] An unusable measurement.
    const INVALID: Measure = Measure {
        ok: false,
        shift: 0,
        eta: 0.0,
        cos: 1.0,
        peak_a: f32::NAN,
        peak_b: f32::NAN,
        inv_s2: f32::NAN,
        crowded: false,
        ramp: false,
    };
}

/// Final values of a point.
#[derive(Debug, Clone, Copy)]
pub struct Located {
    /// Offset along the axis from the seed pixel's centre.
    pub offset: f64,
    pub localizer: Localizer,
    /// The chosen localiser failed and a simpler one answered.
    pub fallback: bool,
    pub sigma_loc: f32,
    /// Noise variance along the normal (px²).
    pub var_n: f32,
    /// Signal-to-noise ratio of the step in the localisation channels.
    pub snr: f32,
}

/// Where the localisers read the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Space {
    /// R, G, B encoded (premultiplied when the image has transparency, then alpha).
    Srgb,
    Oklab,
    /// Oklab L alone (JPEG: the chroma planes are subsampled and displaced, §5.5).
    Lightness,
}

/// Frame of a point's window.
#[derive(Debug, Clone, Copy)]
struct Frame {
    cx: i64,
    cy: i64,
    horizontal: bool,
    /// Unit vectors of `k` and `i` when the window follows the normal (comparison mode).
    rotated: Option<[f64; 4]>,
    cos: f64,
    /// Slope of the edge: its position along `k` moves by `slope` per unit of `i`.
    slope: f64,
}

/// The per-point analysis of one image.
#[derive(Debug)]
pub struct Local<'a> {
    image: &'a RgbaImage,
    analysis: &'a Analysis,
    config: &'a EdgeConfig,
    tables: &'a ScaleTables,
    index: &'a PixelIndex,
    space: Space,
    alpha: bool,
    k0: Kernel,
    kb: Kernel,
    /// Noise variance of the encoded channels (R, G, B, alpha) by code, when the local factor
    /// is the same everywhere.
    encoded_var: Option<Box<[[f32; 256]; 4]>>,
    w: u32,
    h: u32,
}

/// Reusable buffers.
#[derive(Debug, Default)]
pub struct Scratch {
    profile: Vec<f32>,
    window: Vec<f32>,
}

/// Table of Φ over [−6, 6] in steps of 1/64, interpolated linearly (error < 1e-5): the erf fit
/// evaluates the model at every pixel of its window.
struct PhiTable {
    cdf: Vec<f32>,
    pdf: Vec<f32>,
}

/// \[technique] Sampling of the slope correction table: steps per unit of tan φ, and its range.
const PHI_STEP: f64 = 64.0;
const PHI_RANGE: f64 = 6.0;

fn phi_table() -> &'static PhiTable {
    static TABLE: std::sync::OnceLock<PhiTable> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let n = (2.0 * PHI_RANGE * PHI_STEP) as usize + 2;
        let z = |k: usize| k as f64 / PHI_STEP - PHI_RANGE;
        PhiTable {
            cdf: (0..n).map(|k| normal_cdf(z(k)) as f32).collect(),
            pdf: (0..n).map(|k| normal_pdf(z(k)) as f32).collect(),
        }
    })
}

/// (Φ(z), φ(z)).
#[inline]
fn phi(z: f64) -> (f64, f64) {
    let t = phi_table();
    let u = (z.clamp(-PHI_RANGE, PHI_RANGE) + PHI_RANGE) * PHI_STEP;
    let k = u as usize;
    let f = u - k as f64;
    let at = |v: &[f32]| f64::from(v[k]) * (1.0 - f) + f64::from(v[k + 1]) * f;
    (at(&t.cdf), at(&t.pdf))
}

/// Offset of the maximum of the parabola through (−1, a), (0, b), (1, c), and −(second
/// difference). `None` if b is not a maximum.
fn parabola(a: f64, b: f64, c: f64) -> Option<(f64, f64)> {
    let den = a - 2.0 * b + c;
    if den >= 0.0 || a > b || c > b {
        return None;
    }
    Some(((0.5 * (a - c) / den).clamp(-0.5, 0.5), -den))
}

/// Projection of the localisation channels on one scalar: weights, and the contrast of the
/// step in that scalar, which is the signal-to-noise ratio (the weights give unit noise).
#[derive(Debug, Clone, Copy)]
struct Projection {
    space: Space,
    q: [f32; 4],
    snr: f64,
}

impl<'a> Local<'a> {
    pub fn new(
        image: &'a RgbaImage,
        analysis: &'a Analysis,
        config: &'a EdgeConfig,
        tables: &'a ScaleTables,
        index: &'a PixelIndex,
    ) -> Self {
        let space = if analysis.info.jpeg && config.jpeg_lightness {
            Space::Lightness
        } else {
            match config.loc_space {
                LocSpace::Srgb => Space::Srgb,
                LocSpace::Oklab => Space::Oklab,
            }
        };
        let noise = &analysis.noise;
        let encoded_var = noise.uniform_factor().map(|k| {
            let mut lut = Box::new([[0.0f32; 256]; 4]);
            for (c, row) in lut.iter_mut().enumerate() {
                let lf = if c == 3 {
                    noise.alpha.as_ref().unwrap_or(&noise.channels[0])
                } else {
                    &noise.channels[c]
                };
                for (code, v) in row.iter_mut().enumerate() {
                    let s = lf.sigma_encoded(code as f64 / 255.0, k);
                    *v = (s * s) as f32;
                }
            }
            lut
        });
        Local {
            image,
            analysis,
            config,
            tables,
            index,
            space,
            alpha: analysis.info.transparent && analysis.noise.alpha.is_some(),
            k0: Kernel::new(analysis.sigma0),
            kb: Kernel::new(2.0 * analysis.sigma0),
            encoded_var,
            w: image.width(),
            h: image.height(),
        }
    }

    fn channels(&self, space: Space) -> usize {
        match space {
            Space::Srgb => 3 + usize::from(self.alpha),
            Space::Oklab => 3,
            Space::Lightness => 1,
        }
    }

    /// Channel `c` at pixel (x, y), mirrored at the borders.
    #[inline]
    fn pixel(&self, space: Space, c: usize, x: i64, y: i64) -> f32 {
        // Mirroring costs a division: only at the borders.
        let x = if (0..i64::from(self.w)).contains(&x) { x as u32 } else { mirror(x, self.w) };
        let y = if (0..i64::from(self.h)).contains(&y) { y as u32 } else { mirror(y, self.h) };
        match space {
            Space::Srgb => {
                let p = &self.image.data()[(y as usize * self.w as usize + x as usize) * 4..][..4];
                if self.alpha {
                    let a = f32::from(p[3]) / 255.0;
                    if c == 3 { a } else { f32::from(p[c]) / 255.0 * a }
                } else {
                    f32::from(p[c]) / 255.0
                }
            }
            Space::Oklab | Space::Lightness => self.analysis.oklab[c].get(x, y),
        }
    }

    /// Channel `c` at window position (i, k).
    #[inline]
    fn sample(&self, f: &Frame, space: Space, c: usize, i: i32, k: i32) -> f32 {
        match f.rotated {
            None => {
                if f.horizontal {
                    self.pixel(space, c, f.cx + i64::from(k), f.cy + i64::from(i))
                } else {
                    self.pixel(space, c, f.cx + i64::from(i), f.cy + i64::from(k))
                }
            }
            Some([kx, ky, ix, iy]) => {
                // Bilinear interpolation between pixel centres.
                let x = f.cx as f64 + f64::from(k) * kx + f64::from(i) * ix;
                let y = f.cy as f64 + f64::from(k) * ky + f64::from(i) * iy;
                let (x0, y0) = (x.floor(), y.floor());
                let (tx, ty) = ((x - x0) as f32, (y - y0) as f32);
                let at = |dx: i64, dy: i64| self.pixel(space, c, x0 as i64 + dx, y0 as i64 + dy);
                (at(0, 0) * (1.0 - tx) + at(1, 0) * tx) * (1.0 - ty)
                    + (at(0, 1) * (1.0 - tx) + at(1, 1) * tx) * ty
            }
        }
    }

    fn frame(s: &Seed, shift: i32, axis: bool) -> Frame {
        let (n_axis, n_other) = if s.horizontal { (s.nx, s.ny) } else { (s.ny, s.nx) };
        let (mut cx, mut cy) = (i64::from(s.px), i64::from(s.py));
        if axis {
            if s.horizontal {
                cx += i64::from(shift);
            } else {
                cy += i64::from(shift);
            }
            let cos = f64::from(n_axis.abs()).max(0.5);
            Frame {
                cx,
                cy,
                horizontal: s.horizontal,
                rotated: None,
                cos,
                slope: -f64::from(n_other / n_axis),
            }
        } else {
            // `k` along the normal in the direction of the axis, `i` along the tangent.
            let sign = if n_axis < 0.0 { -1.0 } else { 1.0 };
            let (kx, ky) = (sign * f64::from(s.nx), sign * f64::from(s.ny));
            Frame { cx, cy, horizontal: s.horizontal, rotated: Some([kx, ky, -ky, kx]), cos: 1.0, slope: 0.0 }
        }
    }

    /// Noise variance of channel `c` at value `v` near pixel (x, y).
    fn noise_var(&self, space: Space, c: usize, v: f64, f: &Frame) -> f64 {
        let (x, y) = (f.cx as f64 + 0.5, f.cy as f64 + 0.5);
        let noise = &self.analysis.noise;
        match space {
            Space::Srgb => {
                if let Some(lut) = &self.encoded_var {
                    return f64::from(lut[c][(v.clamp(0.0, 1.0) * 255.0).round() as usize]);
                }
                let lf = if c == 3 {
                    noise.alpha.as_ref().unwrap_or(&noise.channels[0])
                } else {
                    &noise.channels[c]
                };
                let s = lf.sigma_encoded(v.clamp(0.0, 1.0), noise.factor(x, y));
                s * s
            }
            Space::Oklab | Space::Lightness => {
                // Propagated from the encoded noise at the pixel's colour (diagonal terms).
                let (px, py) = (mirror(f.cx, self.w) as usize, mirror(f.cy, self.h) as usize);
                let p = &self.image.data()[(py * self.w as usize + px) * 4..][..4];
                let lut = linear_lut();
                let rgb = [0, 1, 2].map(|i| f64::from(lut[p[i] as usize]));
                noise.oklab_covariance(rgb, x, y)[c][c]
            }
        }
    }

    /// Mean of channel `c` over the rows `near..near + 2` on the far side (`side` = ±1), three
    /// columns wide; also the difference between the two rows (0 on a plateau).
    fn side(&self, f: &Frame, space: Space, c: usize, side: i32, near: i32) -> (f64, f64) {
        let row =
            |k: i32| (-1..=1).map(|i| f64::from(self.sample(f, space, c, i, side * k))).sum::<f64>() / 3.0;
        let (a, b) = (row(near), row(near + 1));
        (f64::midpoint(a, b), b - a)
    }

    /// Matched projection from the colours on both sides, read from row `near` outwards.
    /// `None` if there is no usable step. Also returns the worst relative slope of the sides.
    fn projection(&self, f: &Frame, near: i32) -> Option<(Projection, f64)> {
        let first = self.projection_in(f, self.space, near);
        if self.space != Space::Lightness {
            return first;
        }
        // Lightness alone cannot carry an edge between two colours of similar lightness: it is
        // used only when it holds a fair share of the signal.
        let all = self.projection_in(f, Space::Srgb, near);
        match (first, all) {
            (Some(l), Some(a)) if l.0.snr >= MIN_LIGHTNESS_SNR && l.0.snr >= LIGHTNESS_SHARE * a.0.snr => {
                Some(l)
            }
            (Some(l), None) => Some(l),
            (_, a) => a,
        }
    }

    fn projection_in(&self, f: &Frame, space: Space, near: i32) -> Option<(Projection, f64)> {
        let n = self.channels(space);
        let mut q = [0.0f32; 4];
        let (mut snr2, mut delta2, mut drift2) = (0.0, 0.0, 0.0);
        for (c, qc) in q.iter_mut().enumerate().take(n) {
            let (hi, dh) = self.side(f, space, c, 1, near);
            let (lo, dl) = self.side(f, space, c, -1, near);
            let var = f64::midpoint(self.noise_var(space, c, hi, f), self.noise_var(space, c, lo, f));
            let d = hi - lo;
            *qc = (d / var) as f32;
            snr2 += d * d / var;
            delta2 += d * d;
            drift2 += dh * dh + dl * dl;
        }
        if snr2.is_nan() || snr2 < 1.0 {
            return None;
        }
        let snr = snr2.sqrt();
        for qc in &mut q {
            *qc = (f64::from(*qc) / snr) as f32;
        }
        Some((Projection { space, q, snr }, (drift2 / delta2).sqrt()))
    }

    #[inline]
    fn scalar(&self, f: &Frame, p: &Projection, i: i32, k: i32) -> f32 {
        // The common case, read directly: opaque sRGB bytes, window along the axis, inside
        // the image.
        if p.space == Space::Srgb && f.rotated.is_none() {
            let (x, y) = if f.horizontal {
                (f.cx + i64::from(k), f.cy + i64::from(i))
            } else {
                (f.cx + i64::from(i), f.cy + i64::from(k))
            };
            if (0..i64::from(self.w)).contains(&x) && (0..i64::from(self.h)).contains(&y) {
                let b = &self.image.data()[(y as usize * self.w as usize + x as usize) * 4..][..4];
                if !self.alpha {
                    return (p.q[0] * f32::from(b[0]) + p.q[1] * f32::from(b[1]) + p.q[2] * f32::from(b[2]))
                        / 255.0;
                }
                // Premultiplied channels and alpha, as `pixel` reads them one by one (same
                // operations in the same order: the same bits).
                let a = f32::from(b[3]) / 255.0;
                let mut v = 0.0;
                for c in 0..3 {
                    v += p.q[c] * (f32::from(b[c]) / 255.0 * a);
                }
                return v + p.q[3] * a;
            }
        }
        let mut v = 0.0;
        for c in 0..self.channels(p.space) {
            v += p.q[c] * self.sample(f, p.space, c, i, k);
        }
        v
    }

    /// Whether another edge point lies on the centre column within `reach` pixels (beyond the
    /// point's own neighbours).
    fn other_edge(&self, f: &Frame, reach: i32) -> bool {
        (2..=reach).any(|k| {
            [-k, k].into_iter().any(|k| {
                let (x, y) =
                    if f.horizontal { (f.cx + i64::from(k), f.cy) } else { (f.cx, f.cy + i64::from(k)) };
                self.index.at(x, y).is_some()
            })
        })
    }

    /// First pass: the profile across the edge, its maximum and its width.
    pub fn measure(&self, s: &Seed, scratch: &mut Scratch) -> Measure {
        let f = Self::frame(s, 0, self.config.axis_profiles);
        let Some((proj, _)) = self.projection(&f, 3) else { return Measure::INVALID };
        let (g, d0, db) = (&self.k0.g, &self.k0.d, &self.kb.d);
        let two_scale = self.config.blur == BlurMethod::TwoScale;
        let (r0, rb) = (self.k0.radius() as i32, if two_scale { self.kb.radius() as i32 } else { 0 });
        // D is needed at k = −3..=3 at the first scale, at k* ± 1 at the second.
        let reach = (r0 + 3).max(rb + 3).max(r0 + 2 + RAMP_REACH);
        let along = (3.0 * self.analysis.sigma0).ceil() as usize;
        scratch.profile.clear();
        for k in -reach..=reach {
            // Smoothing along the edge at σ₀ (the taps of the detection, up to 3σ₀).
            let mut v = g[0] * self.scalar(&f, &proj, 0, k);
            for (j, &gj) in g.iter().enumerate().take(along + 1).skip(1) {
                let j = j as i32;
                v += gj * (self.scalar(&f, &proj, -j, k) + self.scalar(&f, &proj, j, k));
            }
            scratch.profile.push(v);
        }
        let p = &scratch.profile;
        let derive = |taps: &[f32], k: i32| -> f64 {
            let c = (k + reach) as usize;
            let mut v = 0.0f32;
            for (j, &dj) in taps.iter().enumerate().skip(1) {
                v += dj * (p[c + j] - p[c - j]);
            }
            f64::from(v)
        };
        let da: [f64; 7] = std::array::from_fn(|n| derive(d0, n as i32 - 3));
        // The maximum within two pixels of the detection, which ran in another space (the
        // centre, then the nearer positions, win ties).
        let mut best = 3;
        for n in [2, 4, 1, 5] {
            if da[n] > da[best] {
                best = n;
            }
        }
        let (a, b, c) = (da[best - 1], da[best], da[best + 1]);
        if !(a > 0.0 && b > 0.0 && c > 0.0) {
            return Measure::INVALID;
        }
        let (la, lb, lc) = (2.0 * ln(a), 2.0 * ln(b), 2.0 * ln(c));
        let Some((eta_log, curv)) = parabola(la, lb, lc) else { return Measure::INVALID };
        let eta = if self.config.log_devernay {
            eta_log
        } else {
            match parabola(a, b, c) {
                Some((e, _)) => e,
                None => return Measure::INVALID,
            }
        };
        let peak = |la: f64, lb: f64, lc: f64| -> f64 {
            let den = la - 2.0 * lb + lc;
            if den < 0.0 { exp(lb - (la - lc) * (la - lc) / (8.0 * den)) } else { exp(lb) }
        };
        let shift = best as i32 - 3;
        let crowded_far = self.other_edge(&f, reach);
        // Across an edge the response falls on both sides; on a ramp (a gradient, or the knee
        // that mirroring makes of it at the border of the image) it stays up on one side, half
        // way and all the way to `RAMP_REACH` (a second edge would leave a valley between).
        let plateau = |dir: i32| {
            derive(d0, shift + dir * RAMP_REACH / 2) > RAMP_SHARE * b
                && derive(d0, shift + dir * RAMP_REACH) > RAMP_SHARE * b
        };
        let ramp = plateau(-1) || plateau(1);
        let mut peak_b = f32::NAN;
        if two_scale && !crowded_far {
            let e: [f64; 3] = std::array::from_fn(|n| derive(db, shift + n as i32 - 1));
            if e.iter().all(|&v| v > 0.0) {
                peak_b = peak(2.0 * ln(e[0]), 2.0 * ln(e[1]), 2.0 * ln(e[2])) as f32;
            }
        }
        Measure {
            ok: true,
            shift: shift as i8,
            eta: eta as f32,
            cos: f.cos as f32,
            peak_a: peak(la, lb, lc) as f32,
            peak_b,
            inv_s2: (0.5 * curv) as f32,
            crowded: self.other_edge(&f, 5),
            ramp,
        }
    }

    /// Blur of each point of a chain (§5.5): the estimator's inputs are averaged over the
    /// straight run around the point, then the closed form is applied once. `raw_out` receives
    /// the uncorrected estimate of `σ_b²` (NaN when there is none).
    pub fn blur(
        &self,
        seeds: &[Seed],
        measures: &[Measure],
        closed: bool,
        out: &mut [f32],
        raw_out: &mut [f32],
    ) {
        let n = seeds.len() as i64;
        let s0 = self.analysis.sigma0;
        let (ta, tb) = (s0 * s0, 4.0 * s0 * s0);
        let method = usize::from(self.config.blur == BlurMethod::LogParabola);
        for j in 0..n {
            let (mut wa, mut wb, mut cos2, mut inv, mut weight, mut count) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            let me = &seeds[j as usize];
            for dir in [-1i64, 1] {
                for step in i64::from(dir < 0)..=RUN {
                    let l = j + dir * step;
                    let l = if closed { l.rem_euclid(n) } else { l };
                    if l < 0 || l >= n || (closed && step >= n) {
                        break;
                    }
                    let (sd, m) = (&seeds[l as usize], &measures[l as usize]);
                    if sd.nx * me.nx + sd.ny * me.ny < RUN_COS {
                        break;
                    }
                    if !m.ok {
                        continue;
                    }
                    let c2 = f64::from(m.cos) * f64::from(m.cos);
                    let pa = f64::from(m.peak_a);
                    match self.config.blur {
                        BlurMethod::TwoScale => {
                            if m.peak_b.is_nan() {
                                continue;
                            }
                            wa += pa;
                            wb += f64::from(m.peak_b);
                            cos2 += c2;
                            count += 1.0;
                        }
                        BlurMethod::LogParabola => {
                            // 1/s² along the normal, weighted by the squared response.
                            inv += pa * f64::from(m.inv_s2) / c2;
                            weight += pa;
                        }
                    }
                }
            }
            let raw = match self.config.blur {
                // No decay between the two scales: a ramp, not an edge of this level.
                BlurMethod::TwoScale
                    if count > 0.0 && wb > 0.0 && wa <= wb * (1.0 + 3.0 * ta / RAMP_BLUR_SQ) =>
                {
                    Some(f64::INFINITY)
                }
                BlurMethod::LogParabola if weight > 0.0 && inv * (RAMP_BLUR_SQ + ta) <= weight => {
                    Some(f64::INFINITY)
                }
                BlurMethod::TwoScale if count > 0.0 && wa > wb && wb > 0.0 => {
                    let r = wa / wb;
                    let c2 = cos2 / count;
                    // Variance of the profile along the axis before the second smoothing.
                    let s = (tb - r * ta) / (r - 1.0);
                    Some(s * c2 - ta * (1.0 - c2) - BOX_VAR)
                }
                BlurMethod::LogParabola if weight > 0.0 && inv > 0.0 => Some(weight / inv - ta - BOX_VAR),
                _ => None,
            };
            out[j as usize] = raw.map_or(0.0, |r| self.tables.blur_sq(method, r).sqrt() as f32);
            raw_out[j as usize] = raw.map_or(f32::NAN, |r| r as f32);
        }
    }

    /// Variance predicted for the Devernay position (§5.6), with the pixel's own box in s.
    fn devernay_variance(&self, snr: f64, sigma_b: f64) -> f64 {
        let s0 = self.analysis.sigma0;
        let s2 = s0 * s0 + sigma_b * sigma_b + BOX_VAR;
        0.375 / (snr * snr) * s2 * s2 * s2 / (s0 * s0 * s0 * s0 * s0 * s0)
            * f64::from(self.tables.variance_ratio[Localizer::Devernay as usize])
    }

    /// Second pass: choose the localiser and compute the final offset and its variance.
    pub fn locate(&self, s: &Seed, m: &Measure, sigma_b: f64, scratch: &mut Scratch) -> Located {
        let s0 = self.analysis.sigma0;
        let fallback = |snr: f64, failed: bool| {
            // The detection position, with the variance of Devernay at the detection SNR.
            Located {
                offset: f64::from(s.eta),
                localizer: Localizer::Devernay,
                fallback: failed,
                sigma_loc: s0 as f32,
                var_n: self.devernay_variance(snr.max(1.0), sigma_b) as f32,
                snr: snr as f32,
            }
        };
        if !m.ok {
            return fallback(1.0, true);
        }
        let f = Self::frame(s, i32::from(m.shift), true);
        // Half-height of the transition along the axis, and where the sides are read.
        // Half-height of the transition along the axis over three columns: the slope moves the
        // edge by |slope| from a column to the next, the sub-pixel offset by ½.
        let s_axis = (sigma_b * sigma_b + BOX_VAR).sqrt() / f.cos;
        let reach = ((f.slope.abs() + 0.5 + 2.5 * s_axis).ceil() as i32).clamp(2, 9);
        let Some((proj, drift)) = self.projection(&f, reach + 1) else { return fallback(1.0, true) };
        let snr = proj.snr;
        let slope = f.slope.abs();
        let eta = f64::from(m.eta);
        let devernay = || Located {
            offset: f64::from(m.shift) + eta - self.tables.devernay_bias(eta, slope, sigma_b),
            localizer: Localizer::Devernay,
            fallback: false,
            sigma_loc: s0 as f32,
            var_n: self.devernay_variance(snr, sigma_b) as f32,
            snr: snr as f32,
        };
        let clean = !m.crowded && drift < 0.15;
        let sys = |l: Localizer| self.tables.sigma_sys(l as usize, sigma_b, self.analysis.info.jpeg);
        let total = |var: f64, l: Localizer| var + sys(l) * sys(l);
        let (cols, erf_var) = self.erf_plan(s_axis, f.cos, snr);
        let choice = self.config.force_localizer.unwrap_or_else(|| {
            // The smallest predicted variance, noise and systematic error together (§3.1); the
            // cheaper method wins ties. The partial-area model needs a sharp edge and pixels
            // that compression has not touched.
            let mut best =
                (total(self.devernay_variance(snr, sigma_b), Localizer::Devernay), Localizer::Devernay);
            if clean && sigma_b < SHARP_MAX_BLUR && !self.analysis.info.jpeg {
                let v = total(self.partial_area_variance(reach, f.cos, snr), Localizer::PartialArea);
                if v < best.0 {
                    best = (v, Localizer::PartialArea);
                }
            }
            if clean && self.config.erf && total(erf_var, Localizer::ErfFit) < best.0 {
                best.1 = Localizer::ErfFit;
            }
            best.1
        });
        let located = match choice {
            Localizer::Devernay => None,
            _ if !clean => None,
            Localizer::PartialArea => self.partial_area(&f, &proj, reach, f64::from(m.shift)),
            Localizer::ErfFit => {
                self.erf_fit(&f, &proj, (reach, cols), sigma_b, (f64::from(m.shift), eta), scratch)
            }
        };
        match located {
            Some(l) => l,
            None => Located { fallback: choice != Localizer::Devernay, ..devernay() },
        }
    }

    /// Half-width (columns on each side) of the erf fit and its predicted noise variance along
    /// the normal: the narrowest window whose predicted error is below [`ERF_TARGET`], at most
    /// [`ERF_MAX_COLS`]. Per column, the matched filter of a step of scale s has variance
    /// 2√π·s/SNR²; the value at the centre of a parabola fitted to n columns has
    /// 3(3n² − 7)/(4n(n² − 4)) times that.
    fn erf_plan(&self, s_axis: f64, cos: f64, snr: f64) -> (i32, f64) {
        let per_column = 2.0 * std::f64::consts::PI.sqrt() * s_axis / (snr * snr)
            * cos
            * cos
            * f64::from(self.tables.variance_ratio[Localizer::ErfFit as usize]);
        let var = |half: i32| {
            let n = f64::from(2 * half + 1);
            per_column * 3.0 * (3.0 * n * n - 7.0) / (4.0 * n * (n * n - 4.0))
        };
        let mut half = ERF_MIN_COLS;
        while half < ERF_MAX_COLS && var(half) > ERF_TARGET * ERF_TARGET {
            half += 1;
        }
        (half, var(half))
    }

    /// Noise variance (px² along the normal) of the partial-area position for a window of
    /// 2·`reach` + 1 rows: propagation of unit pixel noise through the closed form below.
    fn partial_area_variance(&self, reach: i32, cos: f64, snr: f64) -> f64 {
        let n = f64::from(2 * reach + 1);
        // a·h = 13/12·(nΣ/2 − S_M) − (nΣ − S_L − S_R)/24, with Σ = A + B read on 6 pixels each.
        let k = n * (13.0 / 12.0) * (13.0 / 12.0) + 2.0 * n / 576.0 + n * n / 12.0;
        k / (snr * snr) * cos * cos * f64::from(self.tables.variance_ratio[Localizer::PartialArea as usize])
    }

    /// Partial-area effect (Trujillo-Pino et al. 2013): every pixel value is the area-weighted
    /// mean of the two sides, so the sum of a column gives the position of the edge in that
    /// column. Three columns give the parabola a + b·i + c·i² (§5.5).
    fn partial_area(&self, f: &Frame, proj: &Projection, reach: i32, shift: f64) -> Option<Located> {
        let side = |sign: i32| -> f64 {
            let mut v = 0.0;
            for k in [reach + 1, reach + 2] {
                for i in -1..=1 {
                    v += f64::from(self.scalar(f, proj, i, sign * k));
                }
            }
            v / 6.0
        };
        let (hi, lo) = (side(1), side(-1));
        let h = hi - lo;
        if h <= 0.0 {
            return None;
        }
        let n = f64::from(2 * reach + 1);
        // Mean position of the edge in column i: (n(A + B)/2 − S_i)/(A − B).
        let column = |i: i32| -> f64 {
            let sum: f64 = (-reach..=reach).map(|k| f64::from(self.scalar(f, proj, i, k))).sum();
            (0.5 * n * (hi + lo) - sum) / h
        };
        let (yl, ym, yr) = (column(-1), column(0), column(1));
        let c = 0.5 * (yl + yr - 2.0 * ym);
        let a = ym - c / 12.0;
        if a.is_nan() || a.abs() > 1.0 {
            return None;
        }
        Some(Located {
            offset: shift + a,
            localizer: Localizer::PartialArea,
            fallback: false,
            sigma_loc: self.analysis.sigma0 as f32,
            var_n: self.partial_area_variance(reach, f.cos, h) as f32,
            snr: h as f32,
        })
    }

    /// Fit of a blurred step B + (A − B)·Φ((k − a − b·i − c·i²)·w) on the raw pixels of a few
    /// columns, by Gauss–Newton on (a, b, c, A, B). The width 1/w is fixed by the blur of the
    /// run and the pixel's own box (a box of variance 1/12 stands for the integration of the
    /// model over the pixel, exact to the fourth moment).
    fn erf_fit(
        &self,
        f: &Frame,
        proj: &Projection,
        (reach, cols): (i32, i32),
        sigma_b: f64,
        (shift, eta): (f64, f64),
        scratch: &mut Scratch,
    ) -> Option<Located> {
        let s_axis = (sigma_b * sigma_b + BOX_VAR).sqrt() / f.cos;
        let w = 1.0 / s_axis;
        // The edge moves by |slope| per column: farther at the outer ones than over the three
        // columns `reach` was computed for.
        let rows = (reach + (f64::from(cols - 1) * f.slope.abs()).ceil() as i32).min(12);
        scratch.window.clear();
        for i in -cols..=cols {
            for k in -rows..=rows {
                scratch.window.push(self.scalar(f, proj, i, k));
            }
        }
        let at =
            |i: i32, k: i32| f64::from(scratch.window[((i + cols) * (2 * rows + 1) + k + rows) as usize]);
        let mean = |k: i32| (-1..=1).map(|i| at(i, k)).sum::<f64>() / 3.0;
        // Parameters: a (relative to the window centre), b, c, A, B.
        let mut p = [eta, f.slope, 0.0, mean(rows), mean(-rows)];
        let mut cov_aa = f64::NAN;
        for _ in 0..4 {
            let mut jtj = [[0.0f64; 5]; 5];
            let mut jtr = [0.0f64; 5];
            for i in -cols..=cols {
                let fi = f64::from(i);
                let centre = p[0] + p[1] * fi + p[2] * fi * fi;
                for k in -rows..=rows {
                    let (cdf, pdf) = phi((f64::from(k) - centre) * w);
                    let h = p[3] - p[4];
                    let da = -h * pdf * w;
                    let jac = [da, da * fi, da * fi * fi, cdf, 1.0 - cdf];
                    let r = at(i, k) - (p[4] + h * cdf);
                    for u in 0..5 {
                        jtr[u] += jac[u] * r;
                        for v in u..5 {
                            jtj[u][v] += jac[u] * jac[v];
                        }
                    }
                }
            }
            let (step, inv00) = solve5(&jtj, &jtr)?;
            for u in 0..5 {
                p[u] += step[u];
            }
            cov_aa = inv00;
            if !(p[0] - eta).abs().is_finite() || (p[0] - eta).abs() > 1.5 || p[3] <= p[4] {
                return None;
            }
            if step[0].abs() < 1e-4 {
                break;
            }
        }
        let cos2 = f.cos * f.cos;
        Some(Located {
            offset: shift + p[0],
            localizer: Localizer::ErfFit,
            fallback: false,
            sigma_loc: (sigma_b * sigma_b + BOX_VAR).sqrt() as f32,
            var_n: (cov_aa * cos2 * f64::from(self.tables.variance_ratio[Localizer::ErfFit as usize])) as f32,
            snr: (p[3] - p[4]) as f32,
        })
    }
}

/// Solve the symmetric positive-definite system `a·x = b` (upper triangle given) by Cholesky;
/// also returns the first diagonal term of a⁻¹. `None` if `a` is not positive definite.
fn solve5(a: &[[f64; 5]; 5], b: &[f64; 5]) -> Option<([f64; 5], f64)> {
    let mut l = [[0.0f64; 5]; 5];
    for i in 0..5 {
        for j in 0..=i {
            let mut s = a[j][i];
            for k in 0..j {
                s -= l[i][k] * l[j][k];
            }
            if i == j {
                if s.is_nan() || s <= 1e-12 * a[i][i].abs().max(1e-300) {
                    return None;
                }
                l[i][i] = s.sqrt();
            } else {
                l[i][j] = s / l[j][j];
            }
        }
    }
    let solve = |rhs: &[f64; 5]| -> [f64; 5] {
        let mut y = [0.0; 5];
        for i in 0..5 {
            let mut s = rhs[i];
            for k in 0..i {
                s -= l[i][k] * y[k];
            }
            y[i] = s / l[i][i];
        }
        let mut x = [0.0; 5];
        for i in (0..5).rev() {
            let mut s = y[i];
            for k in i + 1..5 {
                s -= l[k][i] * x[k];
            }
            x[i] = s / l[i][i];
        }
        x
    };
    let x = solve(b);
    let e0 = solve(&[1.0, 0.0, 0.0, 0.0, 0.0]);
    Some((x, e0[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::needless_range_loop)] // matrix indices
    fn cholesky_solves_and_inverts() {
        let mut a = [[0.0; 5]; 5];
        for i in 0..5 {
            for j in i..5 {
                a[i][j] = if i == j { 4.0 + i as f64 } else { 1.0 / (1.0 + (j - i) as f64) };
            }
        }
        let b = [1.0, 2.0, 3.0, 4.0, 5.0];
        let (x, inv00) = solve5(&a, &b).expect("positive definite");
        for i in 0..5 {
            let r: f64 = (0..5).map(|j| if j >= i { a[i][j] } else { a[j][i] } * x[j]).sum();
            assert!((r - b[i]).abs() < 1e-12);
        }
        assert!(inv00 > 0.2 && inv00 < 0.3);
        assert!(solve5(&[[0.0; 5]; 5], &b).is_none());
    }

    #[test]
    fn the_direct_reading_of_premultiplied_pixels_is_the_generic_one_bit_for_bit() {
        let mut rng = crate::num::rng::Pcg32::new(11, 4);
        let (w, h) = (24u32, 20u32);
        let data: Vec<u8> = (0..w * h * 4).map(|_| rng.below(256) as u8).collect();
        let image = RgbaImage::new(w, h, data).expect("valid buffer");
        let (analysis, _) = crate::analysis::analyze(&image, &mut || 0.0);
        let config = EdgeConfig::default();
        let index = PixelIndex::new(h, std::iter::empty());
        let local = Local::new(&image, &analysis, &config, config.tables.for_sigma0(analysis.sigma0), &index);
        assert!(local.alpha, "the image must be read with its opacity");
        let proj = Projection { space: Space::Srgb, q: [0.31, -0.57, 0.12, 0.74], snr: 1.0 };
        for horizontal in [false, true] {
            let seed = Seed { px: 9, py: 8, horizontal, nx: 0.8, ny: 0.6, eta: 0.0 };
            let f = Local::frame(&seed, 0, true);
            for i in -3..=3 {
                for k in -6..=6 {
                    let mut generic = 0.0;
                    for (c, q) in proj.q.iter().enumerate() {
                        generic += q * local.sample(&f, Space::Srgb, c, i, k);
                    }
                    assert_eq!(local.scalar(&f, &proj, i, k).to_bits(), generic.to_bits(), "({i}, {k})");
                }
            }
        }
    }

    #[test]
    fn the_table_of_the_normal_law_is_accurate() {
        for z in [-5.5, -1.234, 0.0, 0.01, 2.2, 7.0] {
            let (c, p) = phi(z);
            let zc = f64::clamp(z, -6.0, 6.0);
            assert!((c - normal_cdf(zc)).abs() < 2e-5 && (p - normal_pdf(zc)).abs() < 2e-5, "{z}");
        }
        assert_eq!(parabola(1.0, 2.0, 1.0), Some((0.0, 2.0)));
        assert!(parabola(1.0, 2.0, 3.0).is_none());
    }
}
