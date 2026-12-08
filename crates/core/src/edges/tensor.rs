//! Whitened colour tensor and non-maximum suppression, row by row (docs/ALGORITHME.md §5.1–5.3).
//!
//! The derivative rows of the channels advance together ([`Stream`]); the tensor of a row is
//! kept in a ring of three rows, on which the suppression runs. Nothing but the candidate
//! records outlives a row: the "strip" of §5.1 is three rows of four values (§18.1, R3).

use super::thresholds::{Histogram, LocalSamples};
use super::{Detection, EdgeConfig};
use crate::RgbaImage;
use crate::analysis::Analysis;
use crate::raster::Plane;
use crate::raster::gauss::{Kernel, Stream};
use crate::raster::noise::LevelFunction;
use crate::raster::oklab::{LMS_FLOOR, M1_INV, M2_INV, alpha_plane, decode_slope};

/// \[technique] Side of the activity tiles (§18.1, R2).
pub const TILE: u32 = 8;

/// A local maximum of λ+ along the dominant axis.
#[derive(Debug, Clone, Copy)]
pub struct Candidate {
    pub x: u32,
    pub y: u32,
    /// The dominant axis is x (the edge is closer to vertical).
    pub horizontal: bool,
    /// λ+ before, at and after the pixel along the axis, in units of `σ_g²`.
    pub lam: [f32; 3],
    /// g11, g22, g12 at the pixel.
    pub g: [f32; 3],
}

#[derive(Debug, Default)]
pub struct TensorOutput {
    pub candidates: Vec<Candidate>,
    /// Active channels C (§5.4).
    pub channels: u32,
    /// Histogram of the smaller eigenvalue over the active tiles (one pixel in four), if
    /// asked for.
    pub histogram: Histogram,
    /// Share of the pixels in tiles skipped as flat.
    pub skipped: f64,
    /// Samples of λ+ by tile, for the local factor of the thresholds (if asked for).
    pub local: LocalSamples,
}

/// How the image is read by the detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// R = G = B everywhere: one colour channel carries everything.
    pub grey: bool,
    /// Alpha is not constant: it is a channel of its own.
    pub alpha: bool,
}

impl Layout {
    pub fn of(image: &RgbaImage, transparent: bool) -> Self {
        let grey = image.data().as_chunks::<4>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2]);
        Layout { grey, alpha: transparent }
    }

    pub fn channels(self) -> u32 {
        (if self.grey { 1 } else { 3 }) + u32::from(self.alpha)
    }
}

/// Per-code tables of one colour channel: measured noise (encoded units) and the slope of the
/// decoding curve.
pub(super) struct ChannelNoise {
    model: [f32; 256],
    floor: f32,
    pub(super) slope: [f32; 256],
}

impl ChannelNoise {
    pub(super) fn new(lf: &LevelFunction) -> Self {
        let mut model = [0.0; 256];
        let mut slope = [0.0; 256];
        for code in 0..256 {
            let c = code as f64 / 255.0;
            model[code] = lf.model(c) as f32;
            slope[code] = if lf.srgb { decode_slope(c) as f32 } else { 1.0 };
        }
        ChannelNoise { model, floor: lf.floor as f32, slope }
    }

    /// Noise of the encoded value for local factor `k`.
    #[inline]
    pub(super) fn encoded(&self, code: u8, k: f32) -> f32 {
        (self.model[code as usize] * k).max(self.floor)
    }
}

/// Flat tiles: every byte of the tile and of the tiles around it (far enough for the kernel)
/// is the same, so every derivative in the tile is exactly zero and the tile can be skipped
/// without changing the result (§18.1, R2).
fn flat_tiles(image: &RgbaImage, radius: usize) -> (u32, u32, Vec<bool>) {
    let (w, h) = (image.width(), image.height());
    let (tw, th) = (w.div_ceil(TILE), h.div_ceil(TILE));
    let px = image.data().as_chunks::<4>().0;
    // Colour of each tile if it is uniform.
    let mut uniform: Vec<Option<[u8; 4]>> = Vec::with_capacity((tw * th) as usize);
    for ty in 0..th {
        for tx in 0..tw {
            let first = px[(ty * TILE * w + tx * TILE) as usize];
            let mut same = true;
            'tile: for y in ty * TILE..((ty + 1) * TILE).min(h) {
                let row = &px[(y * w + tx * TILE) as usize..(y * w + ((tx + 1) * TILE).min(w)) as usize];
                for p in row {
                    if *p != first {
                        same = false;
                        break 'tile;
                    }
                }
            }
            uniform.push(same.then_some(first));
        }
    }
    let reach = radius.div_ceil(TILE as usize) as i64;
    let mut flat = vec![false; (tw * th) as usize];
    for ty in 0..i64::from(th) {
        for tx in 0..i64::from(tw) {
            let Some(colour) = uniform[(ty * i64::from(tw) + tx) as usize] else { continue };
            let mut all = true;
            for ny in (ty - reach).max(0)..=(ty + reach).min(i64::from(th) - 1) {
                for nx in (tx - reach).max(0)..=(tx + reach).min(i64::from(tw) - 1) {
                    all &= uniform[(ny * i64::from(tw) + nx) as usize] == Some(colour);
                }
            }
            flat[(ty * i64::from(tw) + tx) as usize] = all;
        }
    }
    (tw, th, flat)
}

/// Runs of pixels of row `y` outside flat tiles, as [start, end) pairs.
fn active_spans(y: u32, w: u32, tw: u32, flat: &[bool], out: &mut Vec<(usize, usize)>) {
    out.clear();
    let row = &flat[((y / TILE) * tw) as usize..][..tw as usize];
    let mut start: Option<u32> = None;
    for (tx, &f) in row.iter().enumerate() {
        let x0 = tx as u32 * TILE;
        match (f, start) {
            (false, None) => start = Some(x0),
            (true, Some(s)) => {
                out.push((s as usize, x0 as usize));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s as usize, w as usize));
    }
}

/// The detection planes and the per-pixel whitening.
struct Whitener<'a> {
    image: &'a RgbaImage,
    analysis: &'a Analysis,
    mode: Detection,
    layout: Layout,
    noise: [ChannelNoise; 3],
    alpha_noise: Option<ChannelNoise>,
    /// 1/`σ_g`, with the 1/√3 of grey images folded in (three identical channels are summed).
    gain: f32,
    /// 1/`σ_g`.
    gain_one: f32,
    /// The local noise factor, if it is the same everywhere.
    uniform: Option<f32>,
    /// 1/(`σ_lin`(code)·`σ_g`) per channel when the factor is uniform (Oklab mode).
    inv_sigma: [[f32; 256]; 3],
    m1i: [[f32; 3]; 3],
    m2i: [[f32; 3]; 3],
    lms_floor: f32,
}

/// Variance-stabilised planes (§18.2, M1): `S_c`(v) = Σ_{u<v} 1/`σ_c`(u) in code units, so that the
/// noise of S is 1 wherever the level function describes it.
///
/// With transparency, the colours are premultiplied first: what lies under a transparent pixel
/// is arbitrary and must not make an edge, and the colour planes then fall along with alpha
/// across the border of a shape (§4.4).
fn stabilised_planes(
    image: &RgbaImage,
    noise: &[ChannelNoise; 3],
    k: f32,
    channels: usize,
    premultiply: bool,
) -> Vec<Plane<f32>> {
    let px = image.data().as_chunks::<4>().0;
    let code = |p: &[u8; 4], c: usize| -> usize {
        if premultiply { (u32::from(p[c]) * u32::from(p[3]) + 127) as usize / 255 } else { p[c] as usize }
    };
    (0..channels)
        .map(|c| {
            let mut lut = [0.0f32; 256];
            let mut acc = 0.0f64;
            for (code, slot) in lut.iter_mut().enumerate() {
                *slot = acc as f32;
                // Step from `code` to `code + 1`: 1/255 over the mean noise of the two codes.
                let s = f64::midpoint(
                    f64::from(noise[c].encoded(code as u8, k)),
                    f64::from(noise[c].encoded((code + 1).min(255) as u8, k)),
                );
                acc += 1.0 / (255.0 * s);
            }
            Plane::from_vec(image.width(), image.height(), px.iter().map(|p| lut[code(p, c)]).collect())
                .expect("the plane has the image's size")
        })
        .collect()
}

impl Whitener<'_> {
    /// Tensor of the pixels of `span` in row `y` from the derivative rows `dx`, `dy` (one per
    /// detection plane, then alpha).
    #[allow(clippy::too_many_arguments)]
    fn tensor(
        &self,
        y: u32,
        span: (usize, usize),
        dx: &[Vec<f32>],
        dy: &[Vec<f32>],
        g11: &mut [f32],
        g22: &mut [f32],
        g12: &mut [f32],
    ) {
        let w = self.image.width() as usize;
        let bytes = &self.image.data()[y as usize * w * 4..][..w * 4];
        let colour = if self.layout.grey { 1 } else { 3 };
        match self.mode {
            Detection::Oklab => {
                let sm: [&[f32]; 3] = [0, 1, 2].map(|c| self.analysis.smoothed[c].row(y));
                for x in span.0..span.1 {
                    let p = &bytes[4 * x..4 * x + 4];
                    let k = match self.uniform {
                        Some(_) => 1.0,
                        None => self.analysis.noise.factor(x as f64 + 0.5, f64::from(y) + 0.5) as f32,
                    };
                    let lab = [sm[0][x], sm[1][x], sm[2][x]];
                    // Inverse Jacobian of linear RGB → Oklab at the pixel: M1⁻¹·diag(3 l′²)·M2⁻¹.
                    let mut slope = [0.0f32; 3];
                    for m in 0..3 {
                        let l = (self.m2i[m][0] * lab[0] + self.m2i[m][1] * lab[1] + self.m2i[m][2] * lab[2])
                            .max(self.lms_floor);
                        slope[m] = 3.0 * l * l;
                    }
                    let alpha = if self.layout.alpha { f32::from(p[3]) / 255.0 } else { 1.0 };
                    let mut inv = [0.0f32; 3];
                    for c in 0..3 {
                        inv[c] = alpha
                            * if self.uniform.is_some() {
                                self.inv_sigma[c][p[c] as usize]
                            } else {
                                self.gain
                                    / (self.noise[c].encoded(p[c], k) * self.noise[c].slope[p[c] as usize])
                            };
                    }
                    let whiten = |d: [f32; 3]| -> [f32; 3] {
                        let mut v = [0.0f32; 3];
                        for m in 0..3 {
                            v[m] = (self.m2i[m][0] * d[0] + self.m2i[m][1] * d[1] + self.m2i[m][2] * d[2])
                                * slope[m];
                        }
                        let mut u = [0.0f32; 3];
                        for c in 0..3 {
                            u[c] = (self.m1i[c][0] * v[0] + self.m1i[c][1] * v[1] + self.m1i[c][2] * v[2])
                                * inv[c];
                        }
                        u
                    };
                    let ux = whiten([dx[0][x], dx[1][x], dx[2][x]]);
                    let uy = whiten([dy[0][x], dy[1][x], dy[2][x]]);
                    let (mut a, mut b, mut c) = (0.0f32, 0.0f32, 0.0f32);
                    // A grey image carries the same signal three times: the sum is divided by
                    // three through `gain`, and one channel remains.
                    for i in 0..3 {
                        a += ux[i] * ux[i];
                        b += uy[i] * uy[i];
                        c += ux[i] * uy[i];
                    }
                    g11[x] = a;
                    g22[x] = b;
                    g12[x] = c;
                }
            }
            Detection::Stabilized => {
                for x in span.0..span.1 {
                    let p = &bytes[4 * x..4 * x + 4];
                    let (mut a, mut b, mut c) = (0.0f32, 0.0f32, 0.0f32);
                    for i in 0..colour {
                        // The planes are stabilised for factor 1; correct for the local factor.
                        let scale = self.gain_one
                            * if self.uniform.is_some() {
                                1.0
                            } else {
                                let k = self.analysis.noise.factor(x as f64 + 0.5, f64::from(y) + 0.5) as f32;
                                self.noise[i].encoded(p[i], 1.0) / self.noise[i].encoded(p[i], k)
                            };
                        let (ux, uy) = (dx[i][x] * scale, dy[i][x] * scale);
                        a += ux * ux;
                        b += uy * uy;
                        c += ux * uy;
                    }
                    g11[x] = a;
                    g22[x] = b;
                    g12[x] = c;
                }
            }
        }
        if let Some(an) = &self.alpha_noise {
            let last = dx.len() - 1;
            for x in span.0..span.1 {
                let code = bytes[4 * x + 3];
                let inv = self.gain_one / an.encoded(code, 1.0);
                let (ux, uy) = (dx[last][x] * inv, dy[last][x] * inv);
                g11[x] += ux * ux;
                g22[x] += uy * uy;
                g12[x] += ux * uy;
            }
        }
    }
}

/// Tensor, λ+ and suppression over the whole image. `t_low` is the low threshold on λ+ (units
/// of `σ_g²`) under which nothing is recorded (§18.1, R1).
#[allow(clippy::too_many_lines)] // one pass over the rows: set-up, tensor, suppression
pub fn candidates(image: &RgbaImage, analysis: &Analysis, config: &EdgeConfig, t_low: f32) -> TensorOutput {
    let (w, h) = (image.width(), image.height());
    let wu = w as usize;
    let kernel = Kernel::new(analysis.sigma0);
    let layout = Layout::of(image, analysis.info.transparent);
    let noise = [0, 1, 2].map(|c| ChannelNoise::new(&analysis.noise.channels[c]));
    let alpha_noise = if layout.alpha { analysis.noise.alpha.as_ref().map(ChannelNoise::new) } else { None };
    let layout = Layout { alpha: alpha_noise.is_some(), ..layout };
    let sigma_g = kernel.derivative_noise_gain().sqrt();
    let gain = (1.0 / sigma_g / if layout.grey { 3.0f64.sqrt() } else { 1.0 }) as f32;
    let uniform = analysis.noise.uniform_factor().map(|k| k as f32);
    let mut inv_sigma = [[0.0f32; 256]; 3];
    if let Some(k) = uniform {
        for c in 0..3 {
            for code in 0..256usize {
                inv_sigma[c][code] = gain / (noise[c].encoded(code as u8, k) * noise[c].slope[code]);
            }
        }
    }
    let colour = if layout.grey { 1 } else { 3 };
    let stabilised = match config.detection {
        Detection::Oklab => Vec::new(),
        Detection::Stabilized => {
            stabilised_planes(image, &noise, uniform.unwrap_or(1.0), colour, layout.alpha)
        }
    };
    let alpha = layout.alpha.then(|| alpha_plane(image));
    let mut streams: Vec<Stream> = match config.detection {
        Detection::Oklab => analysis.oklab.iter().map(|p| Stream::new(p, &kernel)).collect(),
        Detection::Stabilized => stabilised.iter().map(|p| Stream::new(p, &kernel)).collect(),
    };
    if let Some(a) = &alpha {
        streams.push(Stream::new(a, &kernel));
    }
    let whitener = Whitener {
        image,
        analysis,
        mode: config.detection,
        layout,
        noise,
        alpha_noise,
        gain,
        gain_one: (1.0 / sigma_g) as f32,
        uniform,
        inv_sigma,
        m1i: M1_INV.map(|r| r.map(|v| v as f32)),
        m2i: M2_INV.map(|r| r.map(|v| v as f32)),
        lms_floor: crate::num::math::cbrt(LMS_FLOOR) as f32,
    };
    let (tw, _, flat) = if config.tile_skip {
        flat_tiles(image, kernel.radius())
    } else {
        (w.div_ceil(TILE), h.div_ceil(TILE), vec![false; (w.div_ceil(TILE) * h.div_ceil(TILE)) as usize])
    };
    let skipped_tiles = flat.iter().filter(|&&f| f).count();

    let n = streams.len();
    let mut dx = vec![vec![0.0f32; wu]; n];
    let mut dy = vec![vec![0.0f32; wu]; n];
    // Rings of three rows: λ+, g11, g22, g12.
    let mut ring: [Vec<Vec<f32>>; 4] = std::array::from_fn(|_| vec![vec![0.0f32; wu]; 3]);
    let mut spans = Vec::new();
    let mut out = TensorOutput {
        local: LocalSamples::new(w, h),
        channels: layout.channels(),
        skipped: skipped_tiles as f64 / flat.len().max(1) as f64,
        ..TensorOutput::default()
    };
    for y in 0..h {
        for (k, s) in streams.iter_mut().enumerate() {
            s.next_row(None, &mut dx[k], &mut dy[k]);
        }
        let slot = (y % 3) as usize;
        active_spans(y, w, tw, &flat, &mut spans);
        {
            let [lam, g11, g22, g12] = &mut ring;
            let (lam, g11, g22, g12) = (&mut lam[slot], &mut g11[slot], &mut g22[slot], &mut g12[slot]);
            lam.fill(0.0);
            g11.fill(0.0);
            g22.fill(0.0);
            g12.fill(0.0);
            for &span in &spans {
                whitener.tensor(y, span, &dx, &dy, g11, g22, g12);
                // λ+ = ½(g11 + g22 + √((g11 − g22)² + 4 g12²)), element by element.
                for x in span.0..span.1 {
                    let d = g11[x] - g22[x];
                    lam[x] = 0.5 * (g11[x] + g22[x] + (d * d + 4.0 * g12[x] * g12[x]).sqrt());
                }
            }
            if config.local_thresholds {
                out.local.add_row(y, lam);
                out.local.end_row(y, h);
            }
            if config.calibrate_thresholds && y % 2 == 0 {
                // The smaller eigenvalue λ− = trace − λ+ carries the noise alone (M2).
                for &(x0, x1) in &spans {
                    for x in (x0..x1).step_by(2) {
                        out.histogram.add(g11[x] + g22[x] - lam[x]);
                    }
                }
            }
        }
        if y >= 2 {
            // Suppression on row y − 1, whose two neighbours are now known.
            let yc = y - 1;
            let (prev, cur, next) = (((yc + 2) % 3) as usize, (yc % 3) as usize, slot);
            let (lp, lc, ln) = (&ring[0][prev], &ring[0][cur], &ring[0][next]);
            let (g11, g22, g12) = (&ring[1][cur], &ring[2][cur], &ring[3][cur]);
            active_spans(yc, w, tw, &flat, &mut spans);
            for &(x0, x1) in &spans {
                for x in x0.max(1)..x1.min(wu - 1) {
                    let l = lc[x];
                    if l < t_low {
                        continue;
                    }
                    let horizontal = g11[x] >= g22[x];
                    let (a, c) = if horizontal { (lc[x - 1], lc[x + 1]) } else { (lp[x], ln[x]) };
                    // Strict on one side: a plateau gives one maximum.
                    if a < l && l >= c {
                        out.candidates.push(Candidate {
                            x: x as u32,
                            y: yc,
                            horizontal,
                            lam: [a, l, c],
                            g: [g11[x], g22[x], g12[x]],
                        });
                    }
                }
            }
        }
    }
    out
}
