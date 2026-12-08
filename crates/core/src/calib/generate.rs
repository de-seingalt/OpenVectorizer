//! Generator of the calibration tables (docs/ALGORITHME.md §13.1): runs the edge detection on
//! synthetic scenes with fixed seeds, distinct from those of the tests and measurements, and
//! measures what the tables hold. Each step uses the tables of the previous steps and identity
//! values for the rest, so no localiser is corrected by a table that was measured with it.

use super::{
    BLUR_GRID, BLUR_MAP_GRID, CORNER_PHI, CORNER_RHO, ETA_BINS, SLOPE_BINS, STEGER_DV, STEGER_R, STEGER_V0,
    ScaleTables, Tables,
};
use crate::RgbaImage;
use crate::edges::eval::{Content, Degradation, Truth, corner_radius, render, run, scene};
use crate::edges::{BlurMethod, EdgeConfig, Edges, LOCALIZERS, Localizer};
use crate::num::math::{exp, ln};
use crate::synth::{Blend, Geom, Scene};
use std::fmt::Write as _;

/// \[technique] First seed of the calibration scenes (the tests and measurements use small seeds).
pub const SEED: u64 = 10_000;

/// \[technique] Image sides used for σ₀ = 1 and for σ₀ = 0.7 (small images, §4.1).
const SIZES: [u32; 2] = [160, 112];

/// \[theory] Mean spacing of the points of a chain over all directions: the mean of 1/max(|cos|, |sin|).
const MEAN_SPACING: f64 = 1.12;

/// One measured point: signed error along its normal (px), and what the tables are indexed by.
struct Sample {
    error: f64,
    eta: f64,
    slope: f64,
    n_axis: f64,
    var_n: f64,
    blur_raw: f64,
    localizer: Localizer,
    /// Chain and rank in the chain, to follow neighbours.
    chain: u32,
    rank: u32,
}

/// The measured points of `edges` away from corners, with their signed errors.
fn samples(edges: &Edges, truth: &Truth, blur: f64) -> Vec<Sample> {
    let p = &edges.points;
    let mut out = Vec::new();
    for c in &edges.chains {
        for (rank, i) in c.range().enumerate() {
            let pt = (p.x[i], p.y[i]);
            let Some((d, q)) = truth.nearest(pt) else { continue };
            if d > 1.5 || truth.near_corner(pt, corner_radius(blur)) {
                continue;
            }
            let (nx, ny) = (f64::from(p.nx[i]), f64::from(p.ny[i]));
            let horizontal = nx.abs() >= ny.abs();
            let (along, n_axis, n_other) = if horizontal { (pt.0, nx, ny) } else { (pt.1, ny, nx) };
            out.push(Sample {
                error: (pt.0 - q.0) * nx + (pt.1 - q.1) * ny,
                eta: along - along.floor() - 0.5,
                slope: (n_other / n_axis).abs(),
                n_axis,
                var_n: f64::from(p.var_n[i]),
                blur_raw: f64::from(p.blur_raw[i]),
                localizer: p.localizer[i],
                chain: p.chain[i],
                rank: rank as u32,
            });
        }
    }
    out
}

/// Compresses an image as JPEG of quality 50 and decodes it: given by the caller, since the
/// engine has no codec.
pub type Jpeg<'a> = &'a dyn Fn(&RgbaImage) -> RgbaImage;

struct Bench<'a> {
    base: &'a EdgeConfig,
    size: u32,
    scenes: u32,
    jpeg: Option<Jpeg<'a>>,
}

impl Bench<'_> {
    fn config(&self, t: &ScaleTables, force: Option<Localizer>) -> EdgeConfig {
        EdgeConfig {
            tables: Tables { scales: [t.clone(), t.clone()] },
            force_localizer: force,
            ..self.base.clone()
        }
    }

    /// Edges and scene of calibration scene number `offset + k`.
    fn edges(
        &self,
        content: Content,
        d: Degradation,
        cfg: &EdgeConfig,
        offset: u64,
        k: u32,
    ) -> (Edges, Scene) {
        let seed = SEED + offset + u64::from(k);
        let sc = scene(seed, self.size, content, Blend::Srgb);
        (run(&render(&sc, d, seed), cfg), sc)
    }

    /// Samples over the scenes of `content` from number `offset`, blurred then compressed (three
    /// times as many scenes: only about half are recognised as JPEG).
    fn collect_jpeg(
        &self,
        jpeg: Jpeg,
        content: Content,
        blur: f64,
        cfg: &EdgeConfig,
        offset: u64,
    ) -> Vec<Sample> {
        let mut out = Vec::new();
        for k in 0..3 * self.scenes {
            let seed = SEED + offset + u64::from(k);
            let sc = scene(seed, self.size, content, Blend::Srgb);
            let edges = run(&jpeg(&render(&sc, blur_only(blur), seed)), cfg);
            // The table serves the images recognised as JPEG only.
            if edges.stats.jpeg {
                out.extend(samples(&edges, &Truth::of(&sc), blur));
            }
        }
        out
    }

    /// Samples over the scenes of `content` from number `offset`, with the given degradation.
    fn collect(&self, content: Content, d: Degradation, cfg: &EdgeConfig, offset: u64) -> Vec<Sample> {
        let mut out = Vec::new();
        for k in 0..self.scenes {
            let (edges, sc) = self.edges(content, d, cfg, offset, k);
            out.extend(samples(&edges, &Truth::of(&sc), d.blur));
        }
        out
    }

    /// Mean radial error (positive outside) of the points located by `l` on discs of radius `r`.
    fn radial_error(&self, cfg: &EdgeConfig, r: f64, blur: f64, l: Localizer) -> f64 {
        let (mut sum, mut n) = (0.0, 0.0);
        for k in 0..self.scenes {
            let (edges, sc) = self.edges(Content::Disc(r), blur_only(blur), cfg, 200, k);
            let Geom::Circle { center, .. } = sc.shapes[0].geom else { continue };
            let p = &edges.points;
            for i in 0..p.len() {
                let (dx, dy) = (p.x[i] - center.0, p.y[i] - center.1);
                let d = (dx * dx + dy * dy).sqrt();
                if p.localizer[i] == l && (d - r).abs() < 1.5 {
                    sum += d - r;
                    n += 1.0;
                }
            }
        }
        if n > 0.0 { sum / n } else { 0.0 }
    }
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (mut s, mut n) = (0.0, 0.0);
    for v in values {
        s += v;
        n += 1.0;
    }
    if n > 0.0 { s / n } else { 0.0 }
}

fn round(v: f64) -> f32 {
    ((v * 1e4).round() / 1e4) as f32
}

fn blur_only(blur: f64) -> Degradation {
    Degradation { blur, snr_db: None }
}

/// Tables for the detection scale `sigma0`.
fn scale_tables(
    sigma0: f64,
    base: &EdgeConfig,
    effort: u32,
    jpeg: Option<Jpeg>,
    log: &mut dyn FnMut(&str),
) -> ScaleTables {
    let bench = Bench { base, size: SIZES[usize::from(sigma0 < 0.85)], scenes: 4 * effort, jpeg };
    let mut t = ScaleTables::identity(sigma0);

    // Blur estimators: mean uncorrected estimate at each true blur.
    for (m, method) in [BlurMethod::TwoScale, BlurMethod::LogParabola].into_iter().enumerate() {
        let cfg = EdgeConfig { blur: method, ..bench.config(&t, Some(Localizer::Devernay)) };
        let mut map = [0.0f32; BLUR_MAP_GRID.len()];
        for (k, &b) in BLUR_MAP_GRID.iter().enumerate() {
            let s = bench.collect(Content::Shapes, blur_only(f64::from(b)), &cfg, 0);
            map[k] = round(mean(s.iter().map(|x| x.blur_raw).filter(|v| v.is_finite())));
            if k > 0 && map[k] <= map[k - 1] {
                map[k] = map[k - 1] + 1e-3;
            }
        }
        log(&format!("σ₀ {sigma0}: blur map {method:?} {map:?}"));
        t.blur_map[m] = map;
    }

    // Devernay: mean axis error by blur, slope and |η|.
    for (b, &blur) in BLUR_GRID.iter().enumerate() {
        let cfg = bench.config(&t, Some(Localizer::Devernay));
        let s = bench.collect(Content::Polygon, blur_only(f64::from(blur)), &cfg, 100);
        let mut acc = [[(0.0f64, 0.0f64); ETA_BINS]; SLOPE_BINS];
        for x in s.iter().filter(|x| x.localizer == Localizer::Devernay) {
            let si = ((x.slope * SLOPE_BINS as f64) as usize).min(SLOPE_BINS - 1);
            let ei = ((x.eta.abs() * 2.0 * ETA_BINS as f64) as usize).min(ETA_BINS - 1);
            // Axis displacement that explains the normal error, mirrored to η > 0.
            acc[si][ei].0 += x.error / x.n_axis * x.eta.signum();
            acc[si][ei].1 += 1.0;
        }
        for si in 0..SLOPE_BINS {
            for ei in 0..ETA_BINS {
                let (sum, n) = acc[si][ei];
                t.devernay_bias[b][si][ei] = if n >= 8.0 { round(sum / n) } else { 0.0 };
            }
        }
        log(&format!("σ₀ {sigma0}: Devernay bias at blur {blur}: {:?}", t.devernay_bias[b]));
    }

    // Residual curvature bias by localiser, on discs: radial error = −κ·(r₀ + r₁·σ_b²).
    for l in LOCALIZERS {
        let cfg = bench.config(&t, Some(l));
        let mut ata = [[0.0f64; 2]; 2];
        let mut atb = [0.0f64; 2];
        for &blur in &BLUR_GRID {
            let b = f64::from(blur);
            for r in [4.0, 6.0, 9.0, 14.0, 22.0, 35.0] {
                // The partial-area effect is not used on blurred edges; a disc must stay much
                // larger than its blur.
                if (l == Localizer::PartialArea && b >= 0.7) || b / r > 0.25 {
                    continue;
                }
                let row = [1.0 / r, b * b / r];
                let e = bench.radial_error(&cfg, r, b, l);
                for u in 0..2 {
                    atb[u] -= row[u] * e;
                    for v in 0..2 {
                        ata[u][v] += row[u] * row[v];
                    }
                }
            }
        }
        let det = ata[0][0] * ata[1][1] - ata[0][1] * ata[1][0];
        if det.abs() > 1e-12 {
            t.curvature[l as usize] = [
                round((atb[0] * ata[1][1] - atb[1] * ata[0][1]) / det),
                round((ata[0][0] * atb[1] - ata[1][0] * atb[0]) / det),
            ];
        }
        log(&format!("σ₀ {sigma0}: curvature residual {l:?} {:?}", t.curvature[l as usize]));
    }

    // Systematic error by localiser and blur, all corrections applied, without noise.
    for l in LOCALIZERS {
        let cfg = bench.config(&t, Some(l));
        for (b, &blur) in BLUR_GRID.iter().enumerate() {
            let s = bench.collect(Content::Shapes, blur_only(f64::from(blur)), &cfg, 300);
            let rms = mean(s.iter().filter(|x| x.localizer == l).map(|x| x.error * x.error)).sqrt();
            t.sigma_sys[l as usize][b] = round(rms.max(0.002));
        }
        log(&format!("σ₀ {sigma0}: σ_sys {l:?} {:?}", t.sigma_sys[l as usize]));
        // The same after JPEG compression; without a codec, the uncompressed values stand.
        t.sigma_sys_jpeg[l as usize] = t.sigma_sys[l as usize];
        if let Some(jpeg) = bench.jpeg {
            for (b, &blur) in BLUR_GRID.iter().enumerate() {
                let s = bench.collect_jpeg(jpeg, Content::Shapes, f64::from(blur), &cfg, 300);
                let rms = mean(s.iter().filter(|x| x.localizer == l).map(|x| x.error * x.error)).sqrt();
                let floor = f64::from(t.sigma_sys[l as usize][b])
                    .max(f64::from(t.sigma_sys_jpeg[l as usize][b.saturating_sub(1)]));
                t.sigma_sys_jpeg[l as usize][b] = round(rms.max(floor));
            }
            log(&format!("σ₀ {sigma0}: σ_sys {l:?} after JPEG {:?}", t.sigma_sys_jpeg[l as usize]));
        }
    }

    noise_tables(&bench, &mut t, sigma0, log);
    steger_tables(&bench, &mut t, sigma0, log);
    corner_tables(&bench, &mut t, sigma0, log);
    t
}

/// The observed locus of corners (§6.3): a triangle whose vertex of wedge angle φ is rounded by
/// r = ρ·s, blurred, run through the edge detection with the tables measured so far; the fillet
/// radius fitted to the points near the vertex (vertex and branches from the truth), in units of
/// the measured total scale s = √(`σ_loc²` + `σ_b²`), averaged over blurs 0, 1 and 2 and over three
/// orientations (median). Made increasing in ρ.
fn corner_tables(bench: &Bench, t: &mut ScaleTables, sigma0: f64, log: &mut dyn FnMut(&str)) {
    use crate::detect::corners::best_radius;
    use crate::detect::fit::Composite;
    use crate::num::math::{sin_cos, tan};
    let cfg = bench.config(t, None);
    let size = f64::from(bench.size);
    let corner = |phi: f64, r: f64, blur: f64, k: u32| -> Option<(f64, f64, f64)> {
        let seed = SEED + 500 + u64::from(k);
        let mut rng = crate::num::rng::Pcg32::new(seed, 7);
        let theta = rng.range(0.0, 2.0 * std::f64::consts::PI);
        let v = (0.5 * size + rng.range(-0.5, 0.5), 0.5 * size + rng.range(-0.5, 0.5));
        let (s1, c1) = sin_cos(theta);
        let (s2, c2) = sin_cos(theta + phi);
        let l = 0.42 * size;
        let vertices = vec![v, (v.0 + l * c1, v.1 + l * s1), (v.0 + l * c2, v.1 + l * s2)];
        let mut sc = Scene::new(bench.size, bench.size, [0.9, 0.85, 0.8]);
        sc.shapes.push(crate::synth::Shape::solid(
            Geom::Rounded { vertices, radii: vec![r, 0.0, 0.0] },
            [0.15, 0.2, 0.35],
        ));
        let edges = run(&render(&sc, blur_only(blur), seed), &cfg);
        let c = Composite { v, u1: (c1, s1), u2: (c2, s2) };
        let reach = r / tan(0.5 * phi) + 4.0 + 2.0 * (2.0 * sigma0 + blur);
        let p = &edges.points;
        let (mut pts, mut w, mut scales) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..p.len() {
            let d = ((p.x[i] - v.0) * (p.x[i] - v.0) + (p.y[i] - v.1) * (p.y[i] - v.1)).sqrt();
            if d <= reach {
                pts.push((p.x[i], p.y[i]));
                w.push(1.0 / p.variance(i).max(1e-8));
                let (a, b) = (f64::from(p.sigma_loc[i]), f64::from(p.sigma_b[i]));
                scales.push((a * a + b * b).sqrt());
            }
        }
        if pts.len() < 6 {
            return None;
        }
        scales.sort_by(f64::total_cmp);
        let s = scales[scales.len() / 2];
        let (obs, _) = best_radius(&pts, &w, &c, tan(0.5 * phi) * 0.8 * l, f64::INFINITY);
        let rms = (pts.iter().map(|p| c.distance(*p, obs) * c.distance(*p, obs)).sum::<f64>()
            / pts.len() as f64)
            .sqrt();
        Some((obs, s, rms / s))
    };
    for (a, &phi_deg) in CORNER_PHI.iter().enumerate() {
        let phi = f64::from(phi_deg).to_radians();
        for (b, &rho) in CORNER_RHO.iter().enumerate() {
            let mut values = Vec::new();
            let mut spread = Vec::new();
            for blur in [0.0, 1.0, 2.0] {
                let s_exp = (sigma0 * sigma0 + blur * blur).sqrt();
                for k in 0..3 {
                    if let Some((obs, s, rms)) = corner(phi, f64::from(rho) * s_exp, blur, k + 10 * b as u32)
                    {
                        values.push(obs / s);
                        spread.push(rms);
                    }
                }
            }
            if b == 0 && !spread.is_empty() {
                spread.sort_by(f64::total_cmp);
                t.corner_sigma[a] = round(spread[spread.len() / 2]);
            }
            // Median: a few fits on the far, almost straight branches of obtuse corners go astray.
            values.sort_by(f64::total_cmp);
            let m = if values.is_empty() { f64::from(rho) } else { values[values.len() / 2] };
            t.corner_locus[a][b] = round(m);
            if b > 0 && t.corner_locus[a][b] <= t.corner_locus[a][b - 1] {
                t.corner_locus[a][b] = t.corner_locus[a][b - 1] + 1e-3;
            }
        }
        log(&format!(
            "σ₀ {sigma0}: corner locus at {phi_deg}° {:?}, model error {}",
            t.corner_locus[a], t.corner_sigma[a]
        ));
    }
}

/// Covariance of the errors of the points located by `l` with their neighbours k points apart
/// on the same chain, for k = 0..=LAGS.
fn covariances(samples: &[Sample], l: Localizer) -> [f64; LAGS + 1] {
    let own: Vec<&Sample> = samples.iter().filter(|x| x.localizer == l).collect();
    let mut cov = [(0.0f64, 0.0f64); LAGS + 1];
    for (i, a) in own.iter().enumerate() {
        for b in own[i..].iter().take(LAGS + 1) {
            if b.chain != a.chain || (b.rank - a.rank) as usize > LAGS {
                break;
            }
            let k = (b.rank - a.rank) as usize;
            cov[k].0 += a.error * b.error;
            cov[k].1 += 1.0;
        }
    }
    cov.map(|(sum, n)| sum / n.max(1.0))
}

/// \[budget] Lags of the measured correlation of the localisation errors.
const LAGS: usize = 12;

/// Measured variance over predicted variance, and correlation length along chains, on noisy
/// straight edges. The covariances of the same scenes without noise (the systematic errors,
/// periodic along an oblique edge) are subtracted.
fn noise_tables(bench: &Bench, t: &mut ScaleTables, sigma0: f64, log: &mut dyn FnMut(&str)) {
    for l in LOCALIZERS {
        let cfg = bench.config(t, Some(l));
        let noisy = bench.collect(Content::Polygon, Degradation { blur: 0.0, snr_db: Some(25.0) }, &cfg, 400);
        let clean = bench.collect(Content::Polygon, Degradation::NONE, &cfg, 400);
        let (cn, cc) = (covariances(&noisy, l), covariances(&clean, l));
        let cov: [f64; LAGS + 1] = std::array::from_fn(|k| cn[k] - cc[k]);
        let predicted = mean(noisy.iter().filter(|x| x.localizer == l).map(|x| x.var_n));
        if predicted > 0.0 && cov[0] > 0.0 {
            t.variance_ratio[l as usize] = round((cov[0] / predicted).clamp(0.25, 4.0));
        }
        let rho: f64 = (1..=LAGS).map(|k| cov[k] / cov[0].max(1e-12)).sum();
        t.corr_length[l as usize] = round((1.0 + 2.0 * rho).clamp(1.0, 12.0) * MEAN_SPACING);
        log(&format!(
            "σ₀ {sigma0}: noise {l:?}: variance ratio {} (measured σ {:.4}, predicted {:.4}), correlation length {}",
            t.variance_ratio[l as usize],
            cov[0].max(0.0).sqrt(),
            predicted.sqrt(),
            t.corr_length[l as usize]
        ));
    }
}

/// Smoothed profile of an asymmetric bar of half-width `w` (σ = 1): 0 on the left, 1 on the
/// bar, `a` on the right. Returns the distance between the flanks (extrema of the first
/// derivative), the ratio of their gradients (weaker over stronger) and the position of the
/// ridge.
fn bar_profile(w: f64, a: f64) -> Option<(f64, f64, f64)> {
    let pdf = |x: f64| exp(-0.5 * x * x);
    // r′(x) = φ(x + w) − (1 − a)·φ(x − w); r″(x) = −(x + w)φ(x + w) + (1 − a)(x − w)φ(x − w).
    let d1 = |x: f64| pdf(x + w) - (1.0 - a) * pdf(x - w);
    let d2 = |x: f64| -(x + w) * pdf(x + w) + (1.0 - a) * (x - w) * pdf(x - w);
    let line = if a > 0.0 { -ln(1.0 - a) / (2.0 * w) } else { 0.0 };
    let refine = |mut lo: f64, mut hi: f64| -> f64 {
        for _ in 0..60 {
            let mid = f64::midpoint(lo, hi);
            if d2(lo) * d2(mid) <= 0.0 { hi = mid } else { lo = mid }
        }
        f64::midpoint(lo, hi)
    };
    // The flanks are the zeros of r″ nearest to the ridge on each side.
    let step = 0.02;
    let search = |dir: f64| -> Option<f64> {
        let mut x = line;
        while (x - line).abs() < 8.0 {
            let (a, b) = if dir < 0.0 { (x - step, x) } else { (x, x + step) };
            if d2(a) * d2(b) <= 0.0 {
                return Some(refine(a, b));
            }
            x += dir * step;
        }
        None
    };
    // A ridge outside its own bar is an edge, not a stroke.
    if line.abs() > w {
        return None;
    }
    let (el, er) = (search(-1.0)?, search(1.0)?);
    let (gl, gr) = (d1(el).abs(), d1(er).abs());
    let ratio = gr.min(gl) / gr.max(gl);
    ratio.is_finite().then_some((er - el, ratio, line))
}

/// Steger's width and position correction from the analytic profile, the effective scale of
/// the operator, and the width under which a stroke is better described as a ridge.
fn steger_tables(bench: &Bench, t: &mut ScaleTables, sigma0: f64, log: &mut dyn FnMut(&str)) {
    // Forward map on a fine grid of (half-width, asymmetry), inverted by nearest neighbour.
    let mut forward = Vec::new();
    for wi in 1..=400 {
        let w = f64::from(wi) * 0.01;
        for ai in 0..96 {
            if let Some((v, ratio, line)) = bar_profile(w, f64::from(ai) * 0.01) {
                forward.push((v, ratio, 2.0 * w, line.abs()));
            }
        }
    }
    for (vi, row) in t.steger_width.iter_mut().enumerate() {
        for (ri, cell) in row.iter_mut().enumerate() {
            let v = f64::from(STEGER_V0) + f64::from(STEGER_DV) * vi as f64;
            let ratio = (ri as f64 + 0.5) / STEGER_R as f64;
            let cost = |f: &(f64, f64, f64, f64)| (f.0 - v) * (f.0 - v) + 4.0 * (f.1 - ratio) * (f.1 - ratio);
            let best = forward
                .iter()
                .min_by(|a, b| cost(a).total_cmp(&cost(b)))
                .copied()
                .unwrap_or((v, 1.0, v, 0.0));
            *cell = [round(best.2), round(best.3)];
        }
    }
    // Effective scale: the one for which the corrected widths of rendered strokes are right.
    t.ridge_max_width = 99.0;
    let mut observed: Vec<(f64, f64, f64)> = Vec::new(); // (true width, flank gap, ratio)
    let cfg = bench.config(t, None);
    for w in [1.0, 1.5, 2.0, 2.5, 3.0] {
        for k in 0..bench.scenes {
            let (edges, _) = bench.edges(Content::Strokes(w), Degradation::NONE, &cfg, 500, k);
            let r = &edges.ridges;
            observed
                .extend((0..r.len()).map(|i| (w, f64::from(r.flank_gap[i]), f64::from(r.flank_ratio[i]))));
        }
    }
    let cost = |sigma: f64| -> f64 {
        mean(observed.iter().map(|&(w, gap, ratio)| {
            let e = t.steger(gap / sigma, ratio).0 * sigma - w;
            e * e
        }))
    };
    let base = (sigma0 * sigma0 + 1.0 / 12.0).sqrt();
    let best = (0..80)
        .map(|k| base + 0.01 * f64::from(k))
        .min_by(|&a, &b| cost(a).total_cmp(&cost(b)))
        .unwrap_or(base);
    let width_rms = cost(best).sqrt();
    t.steger_sigma = round(best);
    log(&format!(
        "σ₀ {sigma0}: Steger effective σ {} (width RMS {width_rms:.3} px on {} points)",
        t.steger_sigma,
        observed.len()
    ));
    // Ridge or pair of edges: the width at which the two edges become better localised than
    // the flanks implied by the ridge (centre ± half-width).
    let cfg = bench.config(t, None);
    let mut crossing = None;
    let mut previous: Option<(f64, f64)> = None;
    for w in [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0] {
        let (mut ridge, mut nr, mut edge, mut ne) = (0.0, 0.0, 0.0, 0.0);
        for k in 0..bench.scenes {
            let (edges, sc) = bench.edges(Content::Strokes(w), Degradation::NONE, &cfg, 600, k);
            let truth = Truth::of(&sc);
            let (re, rn) = ridge_flank_error(&edges, &sc);
            ridge += re;
            nr += rn;
            let p = &edges.points;
            for i in 0..p.len() {
                let pt = (p.x[i], p.y[i]);
                let d = truth.distance(pt);
                if d <= 1.5 && !truth.near_corner(pt, 4.0) {
                    edge += d * d;
                    ne += 1.0;
                }
            }
        }
        // Missing detections count as an error of one pixel.
        let ridge_rms = if nr > 0.0 { (ridge / nr).sqrt() } else { 1.0 };
        let edge_rms = if ne > 0.0 { (edge / ne).sqrt() } else { 1.0 };
        log(&format!("σ₀ {sigma0}: stroke {w} px: ridge flanks {ridge_rms:.3} px, edges {edge_rms:.3} px"));
        let diff = ridge_rms - edge_rms;
        if crossing.is_none() && diff > 0.0 {
            crossing = Some(match previous {
                Some((pw, pd)) if pd < 0.0 => pw + (w - pw) * pd / (pd - diff),
                _ => w,
            });
        }
        previous = Some((w, diff));
    }
    t.ridge_max_width = round((crossing.unwrap_or(4.0) / sigma0).clamp(1.5, 6.0));
    log(&format!("σ₀ {sigma0}: a stroke is a ridge under {} σ₀", t.ridge_max_width));
}

/// Sum of squared errors of the flanks implied by the ridge points (centre ± half-width) and
/// their number, away from the stroke ends.
fn ridge_flank_error(edges: &Edges, scene: &Scene) -> (f64, f64) {
    let r = &edges.ridges;
    let (mut sum, mut n) = (0.0, 0.0);
    for i in 0..r.len() {
        let p = (r.x[i], r.y[i]);
        for shape in &scene.shapes {
            let Geom::Stroke { from, to, width } = shape.geom else { continue };
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let len = (dx * dx + dy * dy).sqrt();
            let along = ((p.0 - from.0) * dx + (p.1 - from.1) * dy) / len;
            let across = ((p.0 - from.0) * -dy + (p.1 - from.1) * dx) / len;
            if along < 3.0 || along > len - 3.0 || across.abs() > 1.5 {
                continue;
            }
            let half = 0.5 * (f64::from(r.width[i]) - width);
            // The two flanks are at the centre error ± half the width error.
            sum += (across + half) * (across + half) + (across - half) * (across - half);
            n += 2.0;
        }
    }
    (sum, n)
}

/// Measure all the tables for the settings `base`. `effort` multiplies the number of scenes
/// (the committed tables use [`EFFORT`]). `jpeg` compresses an image at quality 50, for the
/// systematic error on JPEG input. `log` receives one line per measurement.
pub fn calibrate(base: &EdgeConfig, effort: u32, jpeg: Option<Jpeg>, log: &mut dyn FnMut(&str)) -> Tables {
    Tables {
        scales: [scale_tables(1.0, base, effort, jpeg, log), scale_tables(0.7, base, effort, jpeg, log)],
    }
}

/// \[budget] Effort of the committed tables.
pub const EFFORT: u32 = 4;

/// The Rust source of `calib/tables.rs` for `tables`.
pub fn to_rust(tables: &Tables) -> String {
    let mut s = String::from(
        "//! Calibration tables, generated by `openvectorizer calibrate --write` (fixed seeds).\n\
         //! Do not edit: run the tool again whenever a localiser changes (docs/ALGORITHME.md §14.1).\n\n\
         // Measured values: some look like known constants, none is one.\n\
         #![allow(clippy::approx_constant, clippy::unreadable_literal, clippy::excessive_precision)]\n\n\
         use super::{ScaleTables, Tables};\n\n\
         #[rustfmt::skip]\n\
         pub(super) const CALIBRATED: Tables = Tables {\n    scales: [\n",
    );
    for t in &tables.scales {
        let _ = write!(
            s,
            "        ScaleTables {{\n            devernay_bias: {:?},\n            blur_map: {:?},\n            \
             sigma_sys: {:?},\n            sigma_sys_jpeg: {:?},\n            curvature: {:?},\n            corr_length: {:?},\n            \
             variance_ratio: {:?},\n            steger_sigma: {:?},\n            steger_width: {:?},\n            \
             ridge_max_width: {:?},\n            corner_locus: {:?},\n            corner_sigma: {:?},\n        }},\n",
            t.devernay_bias,
            t.blur_map,
            t.sigma_sys,
            t.sigma_sys_jpeg,
            t.curvature,
            t.corr_length,
            t.variance_ratio,
            t.steger_sigma,
            t.steger_width,
            t.ridge_max_width,
            t.corner_locus,
            t.corner_sigma
        );
    }
    s.push_str("    ],\n};\n");
    s
}
