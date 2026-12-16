//! Thin strokes as ridges (docs/ALGORITHM.md §5.7), after Steger, "An unbiased detector of
//! curvilinear structures" (PAMI 1998), implemented from the article.
//!
//! On the lightness plane smoothed at σ₀: Hessian by three-point differences, ridge points where
//! the first derivative across the line vanishes inside the pixel, chains, then width and
//! center corrected by a table built from the analytic profile of an asymmetric bar.

use super::chain::NONE;
use super::tensor::ChannelNoise;
use super::thresholds::LocalScale;
use super::{EdgeConfig, EdgePoints, FLAG_STROKE};
use crate::RgbaImage;
use crate::analysis::Analysis;
use crate::calib::ScaleTables;
use crate::raster::Plane;
use crate::raster::gauss::Kernel;
use crate::raster::oklab::{LMS_FLOOR, M1, M2_INV, M2_L};

/// \[probability] Normal quantiles of the two-sided false-alarm rates 10⁻² and 10⁻⁵ (§5.4).
const Z_LOW: f64 = 2.575_829_303_548_901;
const Z_HIGH: f64 = 4.417_173_413_469_02;

/// \[budget] Half-length (px) of the profile read across a ridge, and its sampling step.
const PROFILE_REACH: f64 = 6.0;
const PROFILE_STEP: f64 = 0.5;

/// \[taste] Shortest ridge chain kept.
const MIN_CHAIN: usize = 3;

/// Ridge points, in chain order.
#[derive(Debug, Clone, Default)]
pub struct Ridges {
    /// Center of the stroke, SVG coordinates.
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// Unit normal of the stroke (defined up to its sign).
    pub nx: Vec<f32>,
    pub ny: Vec<f32>,
    /// Corrected width (px).
    pub width: Vec<f32>,
    /// Lightness of the stroke minus the mean of its two sides (Oklab L).
    pub contrast: Vec<f32>,
    /// Scale-normalized strength `N_γ` = t^{4γ}(`L_pp²` − `L_qq²`)², γ = ¾.
    pub strength: Vec<f32>,
    /// Observed distance between the two flanks (px) and ratio of their gradients (weaker over
    /// stronger), before correction: calibration and debugging.
    pub flank_gap: Vec<f32>,
    pub flank_ratio: Vec<f32>,
    pub chain: Vec<u32>,
    /// (start, length, closed) of each chain.
    pub chains: Vec<(u32, u32, bool)>,
    /// Per chain, its a contrario significance −log₁₀ NFA (research 15 §2): the number of chains
    /// times the chance that L/2 pixels of the image all have a line response (|λ| of the Hessian)
    /// at least the chain's 10th percentile. At least 0 (NFA ≤ 1): significant.
    pub significance: Vec<f32>,
}

impl Ridges {
    pub fn len(&self) -> usize {
        self.x.len()
    }

    pub fn is_empty(&self) -> bool {
        self.x.is_empty()
    }

    /// \[technique] Bytes per point, for the memory report.
    pub const BYTES_PER_POINT: usize = 16 + 8 + 4 * 6;
}

/// `N_γ`-normalized ridge strength at scale t = σ² for the Hessian eigenvalues `lpp`, `lqq`.
/// The exponent is 4γ: with γ = ¾ a Gaussian ridge of variance t₀ is selected at t = t₀
/// (2γ would select t₀/3).
pub fn ridge_strength(t: f64, lpp: f64, lqq: f64) -> f64 {
    let d = lpp * lpp - lqq * lqq;
    t * t * t * d * d
}

#[derive(Debug, Clone, Copy)]
struct Cand {
    px: u32,
    py: u32,
    x: f64,
    y: f64,
    nx: f64,
    ny: f64,
    /// Eigenvalue of largest magnitude (negative on a light stroke) and the other one.
    lam: f64,
    other: f64,
    /// |lam| in units of its noise.
    z: f64,
}

/// Variance of the second difference of the smoothed plane for unit white noise.
fn second_difference_gain(kernel: &Kernel) -> f64 {
    let g = |j: i64| kernel.g.get(j.unsigned_abs() as usize).copied().map_or(0.0, f64::from);
    let r = kernel.radius() as i64 + 1;
    let k2: f64 = (-r..=r).map(|j| g(j - 1) - 2.0 * g(j) + g(j + 1)).map(|v| v * v).sum();
    let g2: f64 = (-r..=r).map(|j| g(j) * g(j)).sum();
    k2 * g2
}

fn bilinear(p: &Plane<f32>, x: f64, y: f64) -> f64 {
    // (x, y) in SVG coordinates; pixel centers at half-integers.
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let at = |dx: i64, dy: i64| f64::from(p.get_mirrored(x0 as i64 + dx, y0 as i64 + dy));
    (at(0, 0) * (1.0 - tx) + at(1, 0) * tx) * (1.0 - ty) + (at(0, 1) * (1.0 - tx) + at(1, 1) * tx) * ty
}

/// \[technique] Bins of the line-response histogram: the bits of |λ| as an `f32` shifted by this,
/// so 2^(23 − shift) bins per octave (exact and the same on every platform).
const RESPONSE_SHIFT: u32 = 17;

/// The histogram bin of a line response.
fn response_bin(lam: f64) -> usize {
    ((lam.abs() as f32).to_bits() >> RESPONSE_SHIFT) as usize
}

/// The line responses of the interior pixels: a histogram by [`response_bin`].
#[derive(Debug, Default)]
struct Responses {
    hist: Vec<u32>,
    total: u64,
}

impl Responses {
    fn add(&mut self, lam: f64) {
        let b = response_bin(lam);
        if b >= self.hist.len() {
            self.hist.resize(b + 1, 0);
        }
        self.hist[b] += 1;
        self.total += 1;
    }

    /// The share of the pixels whose response is in the bin of `lam` or above (at least one
    /// pixel's share).
    fn tail(&self, lam: f64) -> f64 {
        let b = response_bin(lam).min(self.hist.len());
        let above: u64 = self.hist[b..].iter().map(|&n| u64::from(n)).sum();
        (above.max(1) as f64) / (self.total.max(1) as f64)
    }
}

/// Ridge candidates of the plane: sub-pixel center, normal, strength; and the histogram of the
/// line response of every interior pixel.
fn candidates(
    image: &RgbaImage,
    a: &Analysis,
    config: &EdgeConfig,
    scale: &LocalScale,
) -> (Vec<Cand>, Responses) {
    let l = &a.smoothed[0];
    let (w, h) = (l.width(), l.height());
    let mut out = Vec::new();
    let mut responses = Responses::default();
    if w < 3 || h < 3 {
        return (out, responses);
    }
    let gain0 = second_difference_gain(&Kernel::new(a.sigma0));
    // A stroke at the perceptual floor, half a pixel wide, gives at least this curvature: a
    // cheap first test before the noise of the pixel is computed.
    let floor = 0.1 * config.delta_e_min;
    let noise = [0, 1, 2].map(|c| ChannelNoise::new(&a.noise.channels[c]));
    let uniform = a.noise.uniform_factor().map(|k| k as f32);
    let lms_floor = crate::num::math::cbrt(LMS_FLOOR);
    for y in 1..h - 1 {
        let (up, mid, down) = (l.row(y - 1), l.row(y), l.row(y + 1));
        for x in 1..w as usize - 1 {
            let rxx = f64::from(mid[x + 1] - 2.0 * mid[x] + mid[x - 1]);
            let ryy = f64::from(down[x] - 2.0 * mid[x] + up[x]);
            let rxy = 0.25 * f64::from(down[x + 1] - down[x - 1] - up[x + 1] + up[x - 1]);
            let mean = f64::midpoint(rxx, ryy);
            let root = (0.25 * (rxx - ryy) * (rxx - ryy) + rxy * rxy).sqrt();
            let lam = if mean < 0.0 { mean - root } else { mean + root };
            responses.add(lam);
            if lam.abs() < floor {
                continue;
            }
            let (vx, vy) =
                if (lam - ryy).abs() >= (lam - rxx).abs() { (lam - ryy, rxy) } else { (rxy, lam - rxx) };
            let len = (vx * vx + vy * vy).sqrt();
            if len <= 0.0 {
                continue;
            }
            let (nx, ny) = (vx / len, vy / len);
            let rx = 0.5 * f64::from(mid[x + 1] - mid[x - 1]);
            let ry = 0.5 * f64::from(down[x] - up[x]);
            let t = -(rx * nx + ry * ny) / lam;
            if (t * nx).abs() > 0.5 || (t * ny).abs() > 0.5 {
                continue;
            }
            // Noise of the smoothed lightness: the L row of the Jacobian at the smoothed color
            // (M2·diag(1/(3 l′²))·M1), times the noise of each linear channel.
            let p = &image.data()[(y as usize * w as usize + x) * 4..][..4];
            let lab = [mid[x], a.smoothed[1].row(y)[x], a.smoothed[2].row(y)[x]];
            let mut row = [0.0f64; 3];
            for (m, m2) in M2_INV.iter().enumerate() {
                let lp = (m2[0] * f64::from(lab[0]) + m2[1] * f64::from(lab[1]) + m2[2] * f64::from(lab[2]))
                    .max(lms_floor);
                let k = M2_L[m] / (3.0 * lp * lp);
                for (c, r) in row.iter_mut().enumerate() {
                    *r += k * M1[m][c];
                }
            }
            let factor = match uniform {
                Some(f) => f,
                None => a.noise.factor(x as f64 + 0.5, f64::from(y) + 0.5) as f32,
            };
            let mut var = 0.0;
            for c in 0..3 {
                let s = row[c] * f64::from(noise[c].encoded(p[c], factor) * noise[c].slope[p[c] as usize]);
                var += s * s;
            }
            let z = lam.abs() / (var * (gain0 * scale.at(x as u32, y))).sqrt();
            if z < Z_LOW {
                continue;
            }
            out.push(Cand {
                px: x as u32,
                py: y,
                x: x as f64 + 0.5 + t * nx,
                y: f64::from(y) + 0.5 + t * ny,
                nx,
                ny,
                lam,
                other: 2.0 * mean - lam,
                z,
            });
        }
    }
    (out, responses)
}

/// Chains of ridge candidates: each point has one slot on each side of its normal; links are
/// accepted shortest first (ties by indices).
fn link(cands: &[Cand], width: u32) -> Vec<(Vec<u32>, bool)> {
    let n = cands.len();
    // Candidates are in row-major order: find those of a pixel by binary search on the key.
    let key = |x: i64, y: i64| y * i64::from(width) + x;
    let keys: Vec<i64> = cands.iter().map(|c| key(i64::from(c.px), i64::from(c.py))).collect();
    let mut links: Vec<(u32, u32, u32)> = Vec::new();
    for (a, ca) in cands.iter().enumerate() {
        for dy in 0..=2i64 {
            for dx in -2..=2i64 {
                if dy == 0 && dx <= 0 {
                    continue;
                }
                let (x, y) = (i64::from(ca.px) + dx, i64::from(ca.py) + dy);
                if x < 0 || x >= i64::from(width) {
                    continue;
                }
                let Ok(b) = keys.binary_search(&key(x, y)) else { continue };
                let cb = &cands[b];
                if (ca.lam < 0.0) != (cb.lam < 0.0) || (ca.nx * cb.nx + ca.ny * cb.ny).abs() < 0.7 {
                    continue;
                }
                let (ex, ey) = (cb.x - ca.x, cb.y - ca.y);
                let len = (ex * ex + ey * ey).sqrt();
                // The link must run along both strokes.
                if len <= 0.0
                    || (ex * ca.nx + ey * ca.ny).abs() > 0.6 * len
                    || (ex * cb.nx + ey * cb.ny).abs() > 0.6 * len
                {
                    continue;
                }
                links.push(((len * 16.0) as u32, a as u32, b as u32));
            }
        }
    }
    links.sort_unstable();
    let mut slots = vec![[NONE; 2]; n];
    for (_, a, b) in links {
        let (ca, cb) = (&cands[a as usize], &cands[b as usize]);
        let (ex, ey) = (cb.x - ca.x, cb.y - ca.y);
        let sa = usize::from(-ex * ca.ny + ey * ca.nx > 0.0);
        let sb = usize::from(ex * cb.ny - ey * cb.nx > 0.0);
        if slots[a as usize][sa] == NONE && slots[b as usize][sb] == NONE {
            slots[a as usize][sa] = b;
            slots[b as usize][sb] = a;
        }
    }
    let mut seen = vec![false; n];
    let mut out = Vec::new();
    let walk = |first: usize, seen: &mut Vec<bool>| {
        let mut pts = vec![first as u32];
        seen[first] = true;
        let (mut prev, mut cur) = (NONE, first as u32);
        let mut closed = false;
        loop {
            let s = slots[cur as usize];
            // The slot we did not come from (at the first point: any linked slot).
            let next = if s[0] == prev {
                s[1]
            } else if s[1] == prev || s[0] != NONE {
                s[0]
            } else {
                s[1]
            };
            if next == NONE {
                break;
            }
            if seen[next as usize] {
                closed = next as usize == first;
                break;
            }
            seen[next as usize] = true;
            pts.push(next);
            prev = cur;
            cur = next;
        }
        (pts, closed)
    };
    for p in 0..n {
        let free = slots[p].iter().filter(|&&s| s == NONE).count();
        if !seen[p] && free >= 1 {
            out.push(walk(p, &mut seen));
        }
    }
    for p in 0..n {
        if !seen[p] {
            out.push(walk(p, &mut seen));
        }
    }
    out
}

/// Flanks of a ridge from the profile across it: distances of the two extrema of the first
/// derivative from the center (left negative, right positive) and their magnitudes.
fn flanks(l: &Plane<f32>, c: &Cand) -> Option<(f64, f64, f64, f64)> {
    let n = (PROFILE_REACH / PROFILE_STEP) as i64;
    // First derivative across the stroke, by differences over one pixel.
    let g = |m: i64| {
        let u = m as f64 * PROFILE_STEP;
        bilinear(l, c.x + (u + 0.5) * c.nx, c.y + (u + 0.5) * c.ny)
            - bilinear(l, c.x + (u - 0.5) * c.nx, c.y + (u - 0.5) * c.ny)
    };
    // On a light stroke the lightness rises on the left flank and falls on the right one.
    let polarity = if c.lam < 0.0 { 1.0 } else { -1.0 };
    let side = |dir: i64| -> Option<(f64, f64)> {
        let s = -polarity * dir as f64;
        let mut prev = s * g(0);
        let mut cur = s * g(dir);
        for m in 1..n {
            let next = s * g(dir * (m + 1));
            if cur > 0.0 && cur >= prev && cur > next {
                let den = prev - 2.0 * cur + next;
                let off = if den < 0.0 { (0.5 * (prev - next) / den).clamp(-0.5, 0.5) } else { 0.0 };
                let peak = cur - 0.25 * (prev - next) * off;
                return Some((dir as f64 * (m as f64 + off) * PROFILE_STEP, peak));
            }
            prev = cur;
            cur = next;
        }
        None
    };
    let (el, gl) = side(-1)?;
    let (er, gr) = side(1)?;
    Some((el, er, gl, gr))
}

/// \[budget] Half-height (px along the axis) of the window of the width measurement: strokes up to 4 px
/// wide at 45°, one pixel of margin, two rows for each side's color.
const WIDTH_REACH: i32 = 6;

/// Width and contrast of a stroke from the raw pixels, by the partial-area effect: over a
/// column across the stroke, the sum of (value − side) is width × contrast whatever the blur,
/// and the contrast is the extreme value once a pixel is fully covered. Under about 1.5 px no
/// pixel is, and width and contrast cannot be told apart: the width is then an upper bound.
/// `(x, y)` is the center of the stroke, `(nx, ny)` its normal.
fn area_width(raw: &Plane<f32>, x: f64, y: f64, nx: f64, ny: f64, light: bool) -> Option<(f64, f64)> {
    let horizontal = nx.abs() >= ny.abs();
    let (n_axis, n_other, along) = if horizontal { (nx, ny, x) } else { (ny, nx, y) };
    let cos = n_axis.abs();
    let slope = -n_other / n_axis;
    let (px, py) = (x.floor() as i64, y.floor() as i64);
    let c0 = along - along.floor() - 0.5;
    let at = |i: i64, k: i64| {
        f64::from(if horizontal {
            raw.get_mirrored(px + k, py + i)
        } else {
            raw.get_mirrored(px + i, py + k)
        })
    };
    let reach = i64::from(WIDTH_REACH);
    let inner = (reach - 2) as f64 + 0.5;
    let sign = if light { 1.0 } else { -1.0 };
    let (mut area, mut peak, mut sides) = (0.0, f64::NEG_INFINITY, 0.0);
    for i in -1..=1i64 {
        let center = c0 + slope * i as f64;
        let low = f64::midpoint(at(i, -reach), at(i, -reach + 1));
        let high = f64::midpoint(at(i, reach - 1), at(i, reach));
        let sum: f64 = (-reach + 2..=reach - 2).map(|k| at(i, k)).sum();
        area += (sum - low * (center + inner) - high * (inner - center)) / 3.0;
        sides += f64::midpoint(low, high) / 3.0;
        for k in -reach + 2..=reach - 2 {
            peak = peak.max(sign * at(i, k));
        }
    }
    let contrast = sign * peak - sides;
    if contrast * sign <= 0.0 {
        return None;
    }
    let width = cos * area / contrast;
    (width > 0.0).then_some((width, contrast))
}

/// Detect the thin strokes and mark the edge points that are their flanks. `scale` is the
/// factor measured on the noise of the image (M2), local (P7).
pub fn detect(
    image: &RgbaImage,
    a: &Analysis,
    config: &EdgeConfig,
    tables: &ScaleTables,
    scale: &LocalScale,
    edges: &mut EdgePoints,
) -> Ridges {
    let l = &a.smoothed[0];
    let (cands, responses) = candidates(image, a, config, scale);
    // |λ| of each kept point, for the significance of its chain.
    let mut lams: Vec<f64> = Vec::new();
    let sigma = f64::from(tables.steger_sigma);
    let near = Nearby::new(edges);
    let max_width = f64::from(tables.ridge_max_width) * a.sigma0;
    let mut out = Ridges::default();
    for (ids, closed) in link(&cands, l.width()) {
        if !ids.iter().any(|&p| cands[p as usize].z >= Z_HIGH) {
            continue;
        }
        // Width, center and contrast of each point; a point that is not a thin stroke cuts.
        let mut piece = out.len();
        let mut cut = false;
        let close = |out: &mut Ridges, lams: &mut Vec<f64>, piece: usize, closed: bool| {
            let len = out.len() - piece;
            if len >= MIN_CHAIN {
                let k = out.chains.len() as u32;
                out.chain[piece..].fill(k);
                out.chains.push((piece as u32, len as u32, closed));
            } else {
                for v in [&mut out.x, &mut out.y] {
                    v.truncate(piece);
                }
                for v in [
                    &mut out.nx,
                    &mut out.ny,
                    &mut out.width,
                    &mut out.contrast,
                    &mut out.strength,
                    &mut out.flank_gap,
                    &mut out.flank_ratio,
                ] {
                    v.truncate(piece);
                }
                out.chain.truncate(piece);
                lams.truncate(piece);
            }
        };
        for &p in &ids {
            let c = &cands[p as usize];
            let accepted = flanks(l, c).and_then(|(el, er, gl, gr)| {
                let (weak, strong) = if gl <= gr { (gl, gr) } else { (gr, gl) };
                let (_, dn) = tables.steger((er - el) / sigma, weak / strong);
                // The center moves towards the weaker flank.
                let shift = dn * sigma * if gl <= gr { -1.0 } else { 1.0 };
                let (x, y) = (c.x + shift * c.nx, c.y + shift * c.ny);
                let (width, contrast) = area_width(&a.oklab[0], x, y, c.nx, c.ny, c.lam < 0.0)?;
                // Between two colors of similar lightness, the lightness of their blend is not
                // between theirs: along such an edge runs a faint ridge of lightness that is not
                // a stroke. It lies on an edge much stronger than itself, whereas the flanks
                // of a stroke are found at least its half-width or the smoothing scale away.
                let wobble = near.around(x, y, WOBBLE_DISTANCE).any(|i| {
                    let d = edges.contrast[i];
                    let edge = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    contrast.abs() < WOBBLE_RATIO * f64::from(edge)
                });
                (width < max_width && contrast.abs() >= config.delta_e_min && !wobble).then_some((
                    x,
                    y,
                    width,
                    contrast,
                    er - el,
                    weak / strong,
                ))
            });
            if let Some((x, y, width, contrast, gap, ratio)) = accepted {
                out.x.push(x);
                out.y.push(y);
                out.nx.push(c.nx as f32);
                out.ny.push(c.ny as f32);
                out.width.push(width as f32);
                out.contrast.push(contrast as f32);
                out.strength.push(ridge_strength(sigma * sigma, c.lam, c.other) as f32);
                out.flank_gap.push(gap as f32);
                out.flank_ratio.push(ratio as f32);
                out.chain.push(0);
                lams.push(c.lam.abs());
            } else {
                close(&mut out, &mut lams, piece, false);
                piece = out.len();
                cut = true;
            }
        }
        close(&mut out, &mut lams, piece, closed && !cut);
    }
    out.significance = significance(&out, &lams, &responses);
    mark_flanks(&out, edges);
    out
}

/// −log₁₀ NFA of each chain of `ridges` (research 15 §2.1, after research 13 §4.5 on the line
/// response): `−log₁₀ N_chains − (L/2) log₁₀ H(μ)`, μ the 10th percentile of |λ| along the chain
/// (`lams`, one per point), H the share of the pixels at least as strong.
fn significance(ridges: &Ridges, lams: &[f64], responses: &Responses) -> Vec<f32> {
    use crate::num::math::ln;
    let log10 = |v: f64| ln(v) / core::f64::consts::LN_10;
    let n = ridges.chains.len().max(1) as f64;
    ridges
        .chains
        .iter()
        .map(|&(start, len, _)| {
            let mut v: Vec<f64> = lams[start as usize..(start + len) as usize].to_vec();
            v.sort_by(f64::total_cmp);
            let mu = v[(v.len() - 1) / 10];
            (-log10(n) - f64::from(len) / 2.0 * log10(responses.tail(mu))) as f32
        })
        .collect()
}

/// \[taste] A ridge whose lightness contrast is under this share of the Oklab contrast of an edge
/// within this distance (px) is the wobble of that edge, not a stroke.
const WOBBLE_RATIO: f64 = 0.5;
const WOBBLE_DISTANCE: f64 = 0.6;

/// Edge points by pixel, sorted for binary search.
struct Nearby<'a> {
    edges: &'a EdgePoints,
    by_pixel: Vec<(i64, i64, u32)>,
}

impl<'a> Nearby<'a> {
    fn new(edges: &'a EdgePoints) -> Self {
        let mut by_pixel: Vec<(i64, i64, u32)> = (0..edges.len())
            .map(|i| (edges.y[i].floor() as i64, edges.x[i].floor() as i64, i as u32))
            .collect();
        by_pixel.sort_unstable();
        Nearby { edges, by_pixel }
    }

    /// Indices of the edge points within `radius` of (x, y).
    fn around(&self, x: f64, y: f64, radius: f64) -> impl Iterator<Item = usize> + '_ {
        let reach = radius.ceil() as i64;
        let (cx, cy) = (x.floor() as i64, y.floor() as i64);
        (cy - reach..=cy + reach).flat_map(move |py| {
            let lo = self.by_pixel.partition_point(|e| (e.0, e.1) < (py, cx - reach));
            self.by_pixel[lo..]
                .iter()
                .take_while(move |e| e.0 == py && e.1 <= cx + reach)
                .map(|e| e.2 as usize)
                .filter(move |&i| {
                    let (dx, dy) = (self.edges.x[i] - x, self.edges.y[i] - y);
                    dx * dx + dy * dy <= radius * radius
                })
        })
    }
}

/// Flag the edge points lying on the flanks of the ridges.
fn mark_flanks(ridges: &Ridges, edges: &mut EdgePoints) {
    if ridges.is_empty() || edges.is_empty() {
        return;
    }
    let mut flanks = Vec::new();
    {
        let near = Nearby::new(edges);
        for r in 0..ridges.len() {
            let (x, y, half) = (ridges.x[r], ridges.y[r], 0.5 * f64::from(ridges.width[r]));
            let (nx, ny) = (f64::from(ridges.nx[r]), f64::from(ridges.ny[r]));
            for i in near.around(x, y, half + 1.5) {
                let (dx, dy) = (edges.x[i] - x, edges.y[i] - y);
                let across = (dx * nx + dy * ny).abs();
                let along = (-dx * ny + dy * nx).abs();
                if along <= 1.0 && (across - half).abs() <= 1.0 {
                    flanks.push(i);
                }
            }
        }
    }
    for i in flanks {
        edges.flags[i] |= FLAG_STROKE;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §5.7: with the exponent 4γ and γ = ¾, a Gaussian ridge of variance t₀ is selected at
    /// t = t₀ (its second derivative at scale t is ∝ (t₀ + t)^{−3/2}).
    #[test]
    fn the_normalized_strength_selects_the_ridge_scale() {
        let t0 = 2.5f64;
        let lpp = |t: f64| -1.0 / ((t0 + t) * (t0 + t).sqrt());
        let best = (1..200)
            .map(|k| f64::from(k) * 0.05)
            .max_by(|&a, &b| ridge_strength(a, lpp(a), 0.0).total_cmp(&ridge_strength(b, lpp(b), 0.0)))
            .expect("non-empty");
        assert!((best - t0).abs() < 0.051, "{best}");
    }
}
