//! Stage C of the custom algorithm (docs/ALGORITHM.md §5): sub-pixel color edges.
//!
//! [`detect`] runs, in order: the whitened color tensor and its non-maximum suppression row by
//! row ([`tensor`]); thresholds from the noise model ([`thresholds`]); chaining and hysteresis
//! on the global list of points ([`chain`]); the analysis of each point — blur, final position
//! in the localization channels, variance ([`local`]); and thin strokes ([`steger`]).
//!
//! [`crate::vectorize`] runs it on the source image (Logo and Illustration presets, without the
//! thin strokes) and associates its points with the boundaries ([`crate::assoc`]). Measured by
//! `openvectorizer edges` and by the tests against synthetic ground truth.

pub mod busy;
pub mod chain;
pub mod local;
pub mod steger;
pub mod tensor;
pub mod thresholds;

#[cfg(any(test, feature = "synth"))]
pub mod eval;
#[cfg(test)]
mod tests;

use crate::RgbaImage;
use crate::analysis::{Analysis, Timings};
use crate::calib::Tables;
use crate::num::math::{exp, ln};
use chain::{PixelIndex, RawChain};
use local::{BOX_VAR, DIFF_VAR, Local, Scratch, Seed};
use thresholds::LocalScale;

/// Space in which the tensor is computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detection {
    /// Oklab derivatives whitened by the noise covariance propagated through the Jacobian
    /// (§5.2).
    Oklab,
    /// Variance-stabilized encoded channels (§18.2, M1).
    Stabilized,
}

/// Channels on which the final position is computed (§5.5, point 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocSpace {
    /// Gamma-encoded sRGB, where SVG renderers blend their anti-aliasing.
    Srgb,
    Oklab,
}

/// How the blur of an edge is estimated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlurMethod {
    /// Closed form on the responses at two scales (§5.5).
    TwoScale,
    /// Curvature of the logarithm of the response at one scale (§18.2, M4).
    LogParabola,
}

/// Method that gave the final position of a point. The discriminants index the tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Localizer {
    Devernay = 0,
    PartialArea = 1,
    ErfFit = 2,
}

pub const LOCALIZERS: [Localizer; 3] = [Localizer::Devernay, Localizer::PartialArea, Localizer::ErfFit];

/// Settings of the edge detection. The defaults are the decisions recorded in §18.2; the
/// other values exist to measure the alternatives and to calibrate.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // independent switches, one per alternative of §18.2
pub struct EdgeConfig {
    /// False-alarm probabilities per pixel of the high and low thresholds (§5.4).
    pub p_high: f64,
    pub p_low: f64,
    /// Perceptual floor on the Oklab contrast of an edge (§5.4).
    pub delta_e_min: f64,
    pub detection: Detection,
    pub loc_space: LocSpace,
    /// JPEG input: final position on Oklab lightness alone, where it carries enough signal
    /// (the chroma planes of a JPEG are subsampled and displaced, §5.5). Off: measured worse
    /// than the three channels, with or without subsampled chroma.
    pub jpeg_lightness: bool,
    pub blur: BlurMethod,
    /// Threshold λ+ with its exact law where a closed form exists (M3), instead of the bound
    /// by the trace.
    pub exact_tail: bool,
    /// Scale the thresholds by the factor measured on the image's own statistic (M2).
    pub calibrate_thresholds: bool,
    /// And locally by the factor measured on λ+ by tile (P7, §12.2).
    pub local_thresholds: bool,
    /// Manual factor on the calibrated thresholds (1 = none; docs/UI.md step 1).
    pub threshold_factor: f64,
    /// Parabola on the logarithm of the response instead of the response (M4).
    pub log_devernay: bool,
    /// Windows along the dominant axis without interpolation (R5), instead of along the normal.
    pub axis_profiles: bool,
    /// Skip flat tiles (R2).
    pub tile_skip: bool,
    /// Always use this localizer (calibration and comparisons).
    pub force_localizer: Option<Localizer>,
    /// Offer the blurred-step fit to the choice of the localizer (off in the Fast mode, §12.5).
    pub erf: bool,
    /// Detect thin strokes (§5.7).
    pub ridges: bool,
    pub tables: Tables,
}

impl Default for EdgeConfig {
    fn default() -> Self {
        EdgeConfig {
            p_high: 1e-5,
            p_low: 1e-2,
            delta_e_min: 0.02,
            detection: Detection::Stabilized,
            loc_space: LocSpace::Srgb,
            jpeg_lightness: false,
            blur: BlurMethod::TwoScale,
            exact_tail: true,
            calibrate_thresholds: true,
            local_thresholds: true,
            threshold_factor: 1.0,
            log_devernay: false,
            axis_profiles: true,
            tile_skip: true,
            force_localizer: None,
            erf: true,
            ridges: true,
            tables: Tables::calibrated(),
        }
    }
}

/// Edges blurrier than this many σ₀ are not edges of the full-resolution level: their blur can
/// no longer be measured there, and a ramp would otherwise pass for a strong, very soft edge.
pub const MAX_BLUR: f64 = 4.0;

/// The point has no usable profile: its position is the detection's.
pub const FLAG_NO_PROFILE: u8 = 1;
/// The chosen localizer failed; a simpler one answered.
pub const FLAG_FALLBACK: u8 = 2;
/// Another edge crosses the point's window (thin shape, junction).
pub const FLAG_CROWDED: u8 = 4;
/// The point is a flank of a thin stroke detected as a ridge (§5.7).
pub const FLAG_STROKE: u8 = 8;

/// Edge points, in chain order (structure of arrays, §5.6).
#[derive(Debug, Clone, Default)]
pub struct EdgePoints {
    /// Position in SVG coordinates.
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// Unit normal, towards the opaque side of an alpha edge, else towards the brighter side.
    pub nx: Vec<f32>,
    pub ny: Vec<f32>,
    /// Contrast across the edge in Oklab (brighter side minus darker side).
    pub contrast: Vec<[f32; 3]>,
    /// Step of opacity across the edge (opaque side minus transparent side; 0 on an opaque
    /// image). Next to transparency the color contrast only counts what is visible.
    pub alpha: Vec<f32>,
    /// E = √λ+, in units of noise.
    pub strength: Vec<f32>,
    /// Blur of the edge (px).
    pub sigma_b: Vec<f32>,
    /// Scale of the localization across the edge (px).
    pub sigma_loc: Vec<f32>,
    /// Variance of the position along the normal due to noise (px²).
    pub var_n: Vec<f32>,
    /// Systematic error of the localizer (px), to add in quadrature (§3.1).
    pub sigma_sys: Vec<f32>,
    /// Junction indicator λ−/λ+.
    pub rho: Vec<f32>,
    pub chain: Vec<u32>,
    /// Uncorrected estimate of `σ_b²` (px²; NaN if none): calibration and debugging.
    pub blur_raw: Vec<f32>,
    pub localizer: Vec<Localizer>,
    pub flags: Vec<u8>,
}

impl EdgePoints {
    pub fn len(&self) -> usize {
        self.x.len()
    }

    pub fn is_empty(&self) -> bool {
        self.x.is_empty()
    }

    /// Total variance of point `i` along its normal: v = `var_n` + `σ_sys²` (§3.1).
    pub fn variance(&self, i: usize) -> f64 {
        f64::from(self.var_n[i]) + f64::from(self.sigma_sys[i]) * f64::from(self.sigma_sys[i])
    }

    /// Bytes held per point.
    pub const BYTES_PER_POINT: usize = 16 + 8 + 12 + 4 * 7 + 4 + 4 + 2;
}

/// A chain: points `start..start + len`, walked with the brighter side on the same hand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chain {
    pub start: u32,
    pub len: u32,
    pub closed: bool,
    /// Mean spacing of its points (px).
    pub spacing: f32,
    /// Inflation factor of the errors of neighboring points, `κ_c` (§3.2).
    pub kappa_c: f32,
}

impl Chain {
    pub fn range(&self) -> std::ops::Range<usize> {
        self.start as usize..(self.start + self.len) as usize
    }
}

/// What the detection measured about the image and itself.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct EdgeStats {
    /// Active channels C.
    pub channels: u32,
    /// The image was analyzed as a decoded JPEG (§4.1).
    pub jpeg: bool,
    /// Factor applied to the thresholds (M2), 1 if not measured.
    pub threshold_scale: f64,
    /// Tiles whose local factor exceeds it (P7).
    pub raised_tiles: u32,
    /// Thresholds on λ+ in units of `σ_g²`.
    pub t_low: f64,
    pub t_high: f64,
    /// Local maxima above the low threshold, before chaining.
    pub candidates: u32,
    /// Share of the pixels in skipped tiles.
    pub skipped: f64,
    /// Bytes of the transient records (candidates, links) at their peak, and of the result.
    pub transient_bytes: u64,
    pub result_bytes: u64,
}

/// Result of stage C.
#[derive(Debug, Clone, Default)]
pub struct Edges {
    pub points: EdgePoints,
    pub chains: Vec<Chain>,
    pub ridges: steger::Ridges,
    pub stats: EdgeStats,
    /// Local factor of the thresholds (P7), kept for inspection.
    pub local: LocalScale,
}

/// A candidate turned into a point, before the per-point analysis.
#[derive(Debug, Clone, Copy)]
struct Prov {
    seed: Seed,
    lam: f32,
    rho: f32,
    /// Derivative of the smoothed Oklab planes along the normal at the pixel.
    dn: [f32; 3],
    /// Derivative of the raw alpha along the normal at the pixel (0 without transparency).
    da: f32,
    /// Visible contrast of the edge if it is sharp.
    delta: f32,
}

/// Central differences of the smoothed plane `c` at pixel (x, y).
fn central(a: &Analysis, c: usize, x: u32, y: u32) -> (f32, f32) {
    let p = &a.smoothed[c];
    let (x, y) = (i64::from(x), i64::from(y));
    (
        0.5 * (p.get_mirrored(x + 1, y) - p.get_mirrored(x - 1, y)),
        0.5 * (p.get_mirrored(x, y + 1) - p.get_mirrored(x, y - 1)),
    )
}

/// Contrast in Oklab of a step whose smoothed derivative along the normal is `dn` at distance
/// `d` from the edge, for a total scale `s` of the profile.
fn contrast(dn: [f32; 3], d: f64, s: f64) -> [f32; 3] {
    let k = (2.0 * std::f64::consts::PI).sqrt() * s * exp((0.5 * d * d / (s * s)).min(1.0));
    dn.map(|v| (f64::from(v) * k) as f32)
}

/// Step of alpha whose raw central difference along the normal is `da` at distance `d` from the
/// edge, for a blur `sigma_b`: the same relation as [`contrast`], at the scale of the pixel and
/// of the difference.
fn alpha_contrast(da: f32, d: f64, sigma_b: f64) -> f32 {
    contrast([da, 0.0, 0.0], d, (DIFF_VAR + BOX_VAR + sigma_b * sigma_b).sqrt())[0]
}

/// Alpha derivative (per px) above which an edge is oriented by its opacity.
const ALPHA_EDGE: f32 = 0.02;

/// Contrast seen across an edge of Oklab contrast `lab` and opacity step `alpha`: a fully
/// transparent side counts as a full step.
fn visible(lab: [f32; 3], alpha: f32) -> f64 {
    (norm3(lab) * norm3(lab) + f64::from(alpha) * f64::from(alpha)).sqrt()
}

fn norm3(v: [f32; 3]) -> f64 {
    (f64::from(v[0]) * f64::from(v[0])
        + f64::from(v[1]) * f64::from(v[1])
        + f64::from(v[2]) * f64::from(v[2]))
    .sqrt()
}

/// Sub-pixel offset of the maximum of λ+ along the axis.
fn detection_offset(lam: [f32; 3], log: bool) -> f32 {
    let v = lam.map(|l| if log { ln(f64::from(l).max(1e-30)) } else { f64::from(l).sqrt() });
    let den = v[0] - 2.0 * v[1] + v[2];
    if den < 0.0 { (0.5 * (v[0] - v[2]) / den).clamp(-0.5, 0.5) as f32 } else { 0.0 }
}

/// Turn the candidates above `t_low` into oriented points; drop those far below the
/// perceptual floor (the floor itself is applied once the blur is known).
fn provisional(
    a: &Analysis,
    alpha: Option<&RgbaImage>,
    cands: &[tensor::Candidate],
    low0: f64,
    local: &LocalScale,
    config: &EdgeConfig,
) -> Vec<Prov> {
    let s0 = (a.sigma0 * a.sigma0 + DIFF_VAR + BOX_VAR).sqrt();
    let mut out = Vec::with_capacity(cands.len());
    for c in cands {
        let l = c.lam[1];
        if l < (low0 * local.at(c.x, c.y)) as f32 {
            continue;
        }
        let [g11, g22, g12] = c.g;
        // Eigenvector of λ+, from the better conditioned of its two expressions (§14.7).
        let (vx, vy) = if g11 >= g22 { (l - g22, g12) } else { (g12, l - g11) };
        let len = (vx * vx + vy * vy).sqrt();
        if len <= 0.0 || !len.is_finite() {
            continue;
        }
        let (mut nx, mut ny) = (vx / len, vy / len);
        let mut dn = [0.0f32; 3];
        for (ch, d) in dn.iter_mut().enumerate() {
            let (gx, gy) = central(a, ch, c.x, c.y);
            *d = gx * nx + gy * ny;
        }
        // With transparency: the colors count as far as the pixel is opaque (what lies under
        // a transparent pixel is arbitrary), and alpha has a derivative of its own.
        let mut da = 0.0f32;
        if let Some(image) = alpha {
            let at = |dx: i64, dy: i64| {
                let x = crate::raster::plane::mirror(i64::from(c.x) + dx, image.width()) as usize;
                let y = crate::raster::plane::mirror(i64::from(c.y) + dy, image.height()) as usize;
                f32::from(image.data()[(y * image.width() as usize + x) * 4 + 3]) / 255.0
            };
            let (gx, gy) = (0.5 * (at(1, 0) - at(-1, 0)), 0.5 * (at(0, 1) - at(0, -1)));
            da = gx * nx + gy * ny;
            let opacity = at(0, 0).max(at(1, 0)).max(at(-1, 0)).max(at(0, 1)).max(at(0, -1));
            dn = dn.map(|v| v * opacity);
        }
        // Orientation: towards the opaque side of an alpha edge, else the lighter side; on an
        // isoluminant edge, by the stronger of a, b.
        let total = norm3(dn) as f32;
        let lead = if da.abs() >= ALPHA_EDGE {
            da
        } else if dn[0].abs() >= 0.1 * total {
            dn[0]
        } else if dn[1].abs() >= dn[2].abs() {
            dn[1]
        } else {
            dn[2]
        };
        if lead < 0.0 {
            nx = -nx;
            ny = -ny;
            dn = dn.map(|v| -v);
            da = -da;
        }
        let eta = detection_offset(c.lam, config.log_devernay);
        let d = f64::from(eta) * f64::from(if c.horizontal { nx } else { ny }).abs();
        let delta = visible(contrast(dn, d, s0), alpha_contrast(da, d, 0.0));
        if delta < 0.25 * config.delta_e_min {
            continue;
        }
        out.push(Prov {
            seed: Seed { px: c.x, py: c.y, horizontal: c.horizontal, nx, ny, eta },
            lam: l,
            rho: ((g11 + g22 - l) / l).max(0.0),
            dn,
            da,
            delta: delta as f32,
        });
    }
    out
}

/// Side of the JPEG macroblocks (16 px with subsampled chroma), and the contrast, relative to
/// the strongest edge of its macroblock, under which a point is taken for an echo of that edge.
const MACROBLOCK: u32 = 16;
const ECHO_RATIO: f32 = 0.25;
/// A point within this distance (px) of a line of the 8 px block grid that it runs along may be
/// a block boundary; such a chain is one if its contrast is under this many perceptual floors.
const BLOCK_DISTANCE: f64 = 0.75;
const BLOCK_CONTRAST: f64 = 3.0;

/// JPEG: drop the chains made mostly of compression artifacts (§5.4).
/// - Echoes: quantization rings inside the blocks crossed by a strong edge, in parallel ghost
///   edges whose amplitude is a fraction of that edge's contrast, often above the perceptual
///   floor.
/// - Block boundaries: on a gradient, each 8 px block gets its own approximation, and weak
///   straight edges appear on the block grid.
fn drop_jpeg_artifacts(
    raw: Vec<RawChain>,
    prov: &[Prov],
    config: &EdgeConfig,
    width: u32,
    height: u32,
) -> Vec<RawChain> {
    let (bw, bh) = (width.div_ceil(MACROBLOCK), height.div_ceil(MACROBLOCK));
    let block = |p: &Prov| ((p.seed.py / MACROBLOCK) * bw + p.seed.px / MACROBLOCK) as usize;
    let mut strongest = vec![0.0f32; (bw * bh) as usize];
    for c in &raw {
        for &i in &c.points {
            let p = &prov[i as usize];
            let slot = &mut strongest[block(p)];
            *slot = slot.max(p.delta);
        }
    }
    let on_grid = |p: &Prov| {
        // The edge crosses its dominant axis at this coordinate; a block boundary is at a
        // multiple of 8.
        let (x, y) = position(&p.seed, f64::from(p.seed.eta));
        let v = if p.seed.horizontal { x } else { y };
        let slanted = if p.seed.horizontal { p.seed.ny.abs() } else { p.seed.nx.abs() };
        slanted < 0.2 && (v - 8.0 * (v / 8.0).round()).abs() <= BLOCK_DISTANCE
    };
    raw.into_iter()
        .filter(|c| {
            let n = c.points.len();
            let count =
                |f: &dyn Fn(&Prov) -> bool| c.points.iter().filter(|&&i| f(&prov[i as usize])).count();
            let echoes = count(&|p| p.delta < ECHO_RATIO * strongest[block(p)]);
            let weak = count(&|p| f64::from(p.delta) < BLOCK_CONTRAST * config.delta_e_min);
            let blocks = count(&on_grid);
            2 * echoes <= n && !(5 * blocks >= 4 * n && 5 * weak >= 4 * n)
        })
        .collect()
}

fn position(seed: &Seed, offset: f64) -> (f64, f64) {
    let (x, y) = (f64::from(seed.px) + 0.5, f64::from(seed.py) + 0.5);
    if seed.horizontal { (x + offset, y) } else { (x, y + offset) }
}

/// Signed curvature at each point of a chain from its neighbors three points away, positive
/// when the center of curvature is on the side of the normal.
fn curvatures(pos: &[(f64, f64)], normal: &[(f32, f32)], closed: bool, out: &mut Vec<f64>) {
    const SPAN: i64 = 3;
    const MAX: f64 = 0.3;
    let n = pos.len() as i64;
    out.clear();
    for i in 0..n {
        let (ia, ic) = if closed && n > 2 * SPAN {
            ((i - SPAN).rem_euclid(n), (i + SPAN).rem_euclid(n))
        } else {
            (i - SPAN, i + SPAN)
        };
        if ia < 0 || ic >= n {
            out.push(0.0);
            continue;
        }
        let (a, b, c) = (pos[ia as usize], pos[i as usize], pos[ic as usize]);
        let (ux, uy, vx, vy) = (b.0 - a.0, b.1 - a.1, c.0 - b.0, c.1 - b.1);
        let (wx, wy) = (c.0 - a.0, c.1 - a.1);
        let den = ((ux * ux + uy * uy) * (vx * vx + vy * vy) * (wx * wx + wy * wy)).sqrt();
        if den <= 0.0 {
            out.push(0.0);
            continue;
        }
        // Circle through the three points: κ = 2·cross/(|u||v||w|); the center is on the side of
        // the left normal (−w_y, w_x) of the chord when the cross product is positive.
        let kappa = 2.0 * (ux * vy - uy * vx) / den;
        let nrm = normal[i as usize];
        let side = -wy * f64::from(nrm.0) + wx * f64::from(nrm.1);
        out.push((if side >= 0.0 { kappa } else { -kappa }).clamp(-MAX, MAX));
    }
}

/// Detect the edges of `image`, analyzed as `analysis`. `clock` is only read (ms).
#[allow(clippy::too_many_lines)]
pub fn detect(
    image: &RgbaImage,
    analysis: &Analysis,
    config: &EdgeConfig,
    clock: &mut dyn FnMut() -> f64,
) -> (Edges, Timings) {
    let mut timings = Vec::new();
    let mut last = clock();
    let mut lap = |name: &'static str, timings: &mut Timings, clock: &mut dyn FnMut() -> f64| {
        let now = clock();
        timings.push((name, now - last));
        last = now;
    };
    let tables = config.tables.for_sigma0(analysis.sigma0);
    let layout = tensor::Layout::of(image, analysis.info.transparent && analysis.noise.alpha.is_some());
    let channels = layout.channels();
    let (low0, high0) = thresholds::thresholds(channels, config.exact_tail, config.p_low, config.p_high);

    // Tensor and suppression, row by row.
    let mut found = tensor::candidates(image, analysis, config, low0 as f32);
    let scale = if config.calibrate_thresholds {
        thresholds::threshold_scale(&found.histogram, channels)
    } else {
        1.0
    } * config.threshold_factor;
    let factor = if config.local_thresholds && analysis.info.jpeg {
        let samples = std::mem::take(&mut found.local);
        LocalScale::new(
            scale,
            samples.tiles_w,
            samples.tiles_h,
            &samples.quantiles,
            channels,
            config.exact_tail,
        )
    } else {
        LocalScale::uniform(scale)
    };
    let (t_low, t_high) = (low0 * scale, high0 * scale);
    lap("tensor", &mut timings, clock);

    // Chaining and hysteresis on the global list (sorted by row then column).
    let prov = provisional(analysis, layout.alpha.then_some(image), &found.candidates, low0, &factor, config);
    let candidates = found.candidates.len();
    let skipped = found.skipped;
    drop(found);
    let pixel: Vec<(u32, u32)> = prov.iter().map(|p| (p.seed.px, p.seed.py)).collect();
    let pos: Vec<(f64, f64)> = prov.iter().map(|p| position(&p.seed, f64::from(p.seed.eta))).collect();
    let normal: Vec<(f32, f32)> = prov.iter().map(|p| (p.seed.nx, p.seed.ny)).collect();
    let index = PixelIndex::new(image.height(), pixel.iter().copied());
    let links = chain::link(&index, &pixel, &pos, &normal);
    let high = |p: &Prov| high0 * factor.at(p.seed.px, p.seed.py);
    let mut raw =
        chain::chains(&links, |_| true, |p| f64::from(prov[p as usize].lam) >= high(&prov[p as usize]), 2);
    if analysis.info.jpeg {
        raw = drop_jpeg_artifacts(raw, &prov, config, image.width(), image.height());
    }
    // Transient memory: the stabilized planes of the detection (M1), the candidates, the points
    // before the analysis with their links.
    let detection_planes = match config.detection {
        Detection::Oklab => 0,
        Detection::Stabilized => {
            (if layout.gray { 1 } else { 3 }) * image.width() as usize * image.height() as usize * 4
        }
    };
    let transient_bytes = (detection_planes
        + candidates * size_of::<tensor::Candidate>()
        + prov.len() * (size_of::<Prov>() + 8 + 16 + 8 + 8)) as u64;
    drop((links, pos, normal));
    // The index of the surviving points only, for the "other edge" tests.
    let mut alive = vec![false; prov.len()];
    for c in &raw {
        for &p in &c.points {
            alive[p as usize] = true;
        }
    }
    let index =
        PixelIndex::new(image.height(), pixel.iter().zip(&alive).filter(|(_, a)| **a).map(|(p, _)| *p));
    lap("chain", &mut timings, clock);

    // Per-point analysis, chain by chain.
    let local = Local::new(image, analysis, config, tables, &index);
    let mut scratch = Scratch::default();
    let mut points = EdgePoints::default();
    let mut chains = Vec::new();
    let (mut seeds, mut measures, mut blurs, mut kappas) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut raws = Vec::new();
    let mut cpos: Vec<(f64, f64)> = Vec::new();
    let mut cnorm: Vec<(f32, f32)> = Vec::new();
    let s0 = analysis.sigma0;
    for RawChain { points: ids, closed } in &raw {
        seeds.clear();
        seeds.extend(ids.iter().map(|&p| prov[p as usize].seed));
        measures.clear();
        measures.extend(seeds.iter().map(|s| local.measure(s, &mut scratch)));
        blurs.clear();
        blurs.resize(seeds.len(), 0.0f32);
        raws.clear();
        raws.resize(seeds.len(), f32::NAN);
        local.blur(&seeds, &measures, *closed, &mut blurs, &mut raws);
        let located: Vec<local::Located> = seeds
            .iter()
            .zip(&measures)
            .zip(&blurs)
            .map(|((s, m), &b)| local.locate(s, m, f64::from(b), &mut scratch))
            .collect();
        cpos.clear();
        cpos.extend(seeds.iter().zip(&located).map(|(s, l)| position(s, l.offset)));
        cnorm.clear();
        cnorm.extend(seeds.iter().map(|s| (s.nx, s.ny)));
        curvatures(&cpos, &cnorm, *closed, &mut kappas);
        // Emit the points that pass the perceptual floor; a failing point cuts the chain.
        let mut piece_start = points.len();
        let close_piece = |points: &EdgePoints, chains: &mut Vec<Chain>, start: usize, closed: bool| {
            let len = points.len() - start;
            if len >= 2 {
                chains.push(Chain {
                    start: start as u32,
                    len: len as u32,
                    closed,
                    spacing: 0.0,
                    kappa_c: 0.0,
                });
            }
            len >= 2
        };
        let mut cut = false;
        for (j, &id) in ids.iter().enumerate() {
            let (p, m, l, b) = (&prov[id as usize], &measures[j], &located[j], f64::from(blurs[j]));
            let n_axis = f64::from(if p.seed.horizontal { p.seed.nx } else { p.seed.ny }).abs();
            let s = (s0 * s0 + DIFF_VAR + BOX_VAR + b * b).sqrt();
            let delta = contrast(p.dn, l.offset * n_axis, s);
            let opacity = alpha_contrast(p.da, l.offset * n_axis, b);
            // The perceptual floor; and an "edge" blurrier than the level can measure is a
            // gradient, left to the coarser levels (§5.1).
            if visible(delta, opacity) < config.delta_e_min || b > MAX_BLUR * s0 || m.ramp {
                // Unwind a piece that is too short to be a chain.
                if !close_piece(&points, &mut chains, piece_start, false) {
                    truncate(&mut points, piece_start);
                }
                piece_start = points.len();
                cut = true;
                continue;
            }
            // Known curvature bias (§5.5): smoothing along the edge and optical blur pull the
            // point towards the center of curvature; the residual is tabulated.
            let model = match l.localizer {
                // The maximum of the axis derivative is also pushed outwards, by κ·s²·tan²φ:
                // along the axis, the normal of a curved edge turns towards the axis (R5).
                Localizer::Devernay if config.axis_profiles && m.ok => {
                    let tan2 = (1.0 - n_axis * n_axis) / (n_axis * n_axis).max(0.25);
                    f64::midpoint(s0 * s0, b * b) - (s0 * s0 + b * b + BOX_VAR) * tan2
                }
                Localizer::Devernay => f64::midpoint(s0 * s0, b * b),
                Localizer::PartialArea | Localizer::ErfFit => 0.5 * b * b,
            };
            let res = tables.curvature[l.localizer as usize];
            let pull = kappas[j] * (model + f64::from(res[0]) + f64::from(res[1]) * b * b);
            let (x, y) = cpos[j];
            points.x.push(x - pull * f64::from(p.seed.nx));
            points.y.push(y - pull * f64::from(p.seed.ny));
            points.nx.push(p.seed.nx);
            points.ny.push(p.seed.ny);
            points.contrast.push(delta);
            points.alpha.push(opacity);
            points.strength.push(p.lam.sqrt());
            points.sigma_b.push(blurs[j]);
            points.sigma_loc.push(l.sigma_loc);
            // The noise measured on the image is `scale` times the model's (M2), locally.
            points.var_n.push(l.var_n * factor.at(p.seed.px, p.seed.py) as f32);
            points.sigma_sys.push(tables.sigma_sys(l.localizer as usize, b, analysis.info.jpeg) as f32);
            points.rho.push(p.rho);
            points.chain.push(0);
            points.blur_raw.push(raws[j]);
            points.localizer.push(l.localizer);
            points.flags.push(
                (if m.ok { 0 } else { FLAG_NO_PROFILE })
                    | (if l.fallback { FLAG_FALLBACK } else { 0 })
                    | (if m.crowded { FLAG_CROWDED } else { 0 }),
            );
        }
        if !close_piece(&points, &mut chains, piece_start, *closed && !cut) {
            truncate(&mut points, piece_start);
        }
    }
    // Chain attributes.
    for (k, c) in chains.iter_mut().enumerate() {
        let r = c.range();
        points.chain[r.clone()].fill(k as u32);
        let mut length = 0.0;
        for i in r.start + 1..r.end {
            length += ((points.x[i] - points.x[i - 1]) * (points.x[i] - points.x[i - 1])
                + (points.y[i] - points.y[i - 1]) * (points.y[i] - points.y[i - 1]))
                .sqrt();
        }
        c.spacing = (length / f64::from(c.len - 1)) as f32;
        // κ_c = ℓ/Δs with the correlation length of the chain's most frequent localizer.
        let mut counts = [0u32; 3];
        for l in &points.localizer[r] {
            counts[*l as usize] += 1;
        }
        let main = (0..3).max_by_key(|&l| (counts[l], std::cmp::Reverse(l))).unwrap_or(0);
        c.kappa_c = (tables.corr_length[main] / c.spacing.max(0.25)).max(1.0);
    }
    lap("points", &mut timings, clock);

    let ridges = if config.ridges {
        steger::detect(image, analysis, config, tables, &factor, &mut points)
    } else {
        steger::Ridges::default()
    };
    lap("ridges", &mut timings, clock);

    let stats = EdgeStats {
        channels,
        jpeg: analysis.info.jpeg,
        threshold_scale: scale,
        raised_tiles: factor.raised() as u32,
        t_low,
        t_high,
        candidates: candidates as u32,
        skipped,
        transient_bytes,
        result_bytes: (points.len() * EdgePoints::BYTES_PER_POINT
            + chains.len() * size_of::<Chain>()
            + ridges.len() * steger::Ridges::BYTES_PER_POINT) as u64,
    };
    (Edges { points, chains, ridges, stats, local: factor }, timings)
}

/// Drop the points from index `len` on.
fn truncate(p: &mut EdgePoints, len: usize) {
    p.x.truncate(len);
    p.y.truncate(len);
    p.nx.truncate(len);
    p.ny.truncate(len);
    p.contrast.truncate(len);
    p.alpha.truncate(len);
    p.strength.truncate(len);
    p.sigma_b.truncate(len);
    p.sigma_loc.truncate(len);
    p.var_n.truncate(len);
    p.sigma_sys.truncate(len);
    p.rho.truncate(len);
    p.chain.truncate(len);
    p.blur_raw.truncate(len);
    p.localizer.truncate(len);
    p.flags.truncate(len);
}
