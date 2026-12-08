//! Stage D of the custom algorithm (docs/ALGORITHM.md §6): primitive detectors on the chains of
//! stage C, gathered in the guide arena of stage E (§7).
//!
//! [`detect`] runs, in order: straight segments grown along the chains, validated a contrario
//! and fused when they are fragments of one edge ([`lines`]); corners from pairs of branches,
//! sharp or rounded by blur-aware models of the observed locus, and Förstner corners at chain
//! ends ([`corners`]); arcs, circles and ellipses on what remains, grouped across gaps
//! ([`arcs`]); blobs on the pyramid of L ([`blobs`]). Topological junctions come later, from the
//! label map of the posterization ([`arena::Arena::add_junctions`]).
//!
//! Every model choice is the test of §3.4 (`ΔJ_eff` against λ·Δk, λ the geometric MDL penalty);
//! every guide is kept only if it is meaningful (NFA ≤ 1, §3.6). In P4 all guides are shown as
//! candidates; the tracing does not read them yet.

pub mod arcs;
pub mod arena;
pub mod blobs;
pub mod corners;
pub mod fit;
pub mod lines;

#[cfg(any(test, feature = "synth"))]
pub mod eval;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

use crate::RgbaImage;
use crate::analysis::{Analysis, Timings};
use crate::calib::Tables;
use crate::edges::Edges;
use crate::num::math::ln;
use crate::num::special::normal_quantile;
use crate::raster::plane::mirror;
pub use arena::{Arena, Geometry, Kind, RasterGuide};
use fit::Pt;

/// Cell of the grid of edge points (px).
const GRID: u32 = 8;

/// Settings of stage D. The defaults are the values of the design document.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectConfig {
    /// Family-wise false-alarm rate of the maximum-deviation test, α of `z_S` (§3.4).
    pub alpha: f64,
    /// Orientation tolerance of the a contrario tests (radians): 22.5°, p = 1/8.
    pub angle_tolerance: f64,
    /// log₁₀ ε: a guide is kept when log₁₀ NFA ≤ this (§3.6).
    pub log_epsilon: f64,
    /// Partners per element and total pairwise tests (§14.3).
    pub max_partners: usize,
    pub max_tests: u64,
    /// Look for segments, corners, arcs, circles and ellipses (off: only the blobs, if asked).
    pub shapes: bool,
    /// With the shapes, look for corners (sharp and rounded, Förstner).
    pub corners: bool,
    /// Look for blobs on the pyramid (§6.5), up to this radius (px).
    pub blobs: bool,
    pub max_blob_radius: f64,
    /// Perceptual floor (Oklab) of the blobs, as for the edges.
    pub delta_e_min: f64,
    pub tables: Tables,
}

impl Default for DetectConfig {
    fn default() -> Self {
        DetectConfig {
            alpha: 1e-2,
            angle_tolerance: std::f64::consts::PI / 8.0,
            log_epsilon: 0.0,
            max_partners: 16,
            max_tests: 1_000_000,
            shapes: true,
            corners: true,
            blobs: true,
            max_blob_radius: 8.0,
            delta_e_min: 0.02,
            tables: Tables::calibrated(),
        }
    }
}

/// Counts of stage D.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DetectStats {
    /// Segments grown, and fusions made.
    pub grown: u32,
    pub fused: u32,
    pub segments: u32,
    pub corners: u32,
    pub rounded: u32,
    pub arcs: u32,
    pub grouped: u32,
    pub blobs: u32,
    pub junctions: u32,
    /// Pairwise tests made (fusion, corners, grouping) and whether the cap was hit.
    pub pair_tests: u64,
    pub capped: bool,
}

/// Result of stage D.
#[derive(Debug, Clone, Default)]
pub struct Detections {
    pub arena: Arena,
    pub stats: DetectStats,
}

/// `z_S` = z_{1−α/(2 `n_eff)}`: the Šidák-corrected deviation of §3.4, from a table built once
/// (R11): exact for `n_eff` ≤ 1024, then at powers of two (it changes by 0.1 per doubling).
pub fn z_sidak(n_eff: f64, alpha: f64) -> f64 {
    static TABLE: OnceLock<(Vec<f64>, Vec<f64>)> = OnceLock::new();
    const ALPHA: f64 = 1e-2;
    if alpha.to_bits() != ALPHA.to_bits() {
        return normal_quantile(1.0 - alpha / (2.0 * n_eff.max(1.0)));
    }
    let (small, large) = TABLE.get_or_init(|| {
        let small =
            (0..=1024u32).map(|n| normal_quantile(1.0 - ALPHA / (2.0 * f64::from(n.max(1))))).collect();
        let large = (10..=30).map(|k| normal_quantile(1.0 - ALPHA / (2.0 * f64::from(1u32 << k)))).collect();
        (small, large)
    });
    let n = n_eff.max(1.0).ceil();
    if n <= 1024.0 {
        return small[n as usize];
    }
    let mut k = 10usize;
    while k < 30 && f64::from(1u32 << k) < n {
        k += 1;
    }
    large[k - 10]
}

/// Geometric MDL penalty λ = 2 ln(L/σ̄) for a primitive of extent `length` whose points have a
/// typical standard deviation `sigma` (§3.3), never below the AIC value 2.
pub fn lambda_mdl(length: f64, sigma: f64) -> f64 {
    (2.0 * ln((length / sigma.max(1e-6)).max(1.0))).max(2.0)
}

/// log₁₀ through the deterministic `ln`.
pub fn log10(x: f64) -> f64 {
    ln(x) / std::f64::consts::LN_10
}

/// What the detectors read about each edge point.
#[derive(Debug)]
pub(crate) struct Ctx<'a> {
    pub edges: &'a Edges,
    pub width: u32,
    pub height: u32,
    /// Weight 1/v of each point (§3.1).
    pub w: Vec<f64>,
    /// Gradient of the source lightly smoothed (σ = 0.6) on the 2×2 mask at each point,
    /// projected on the point's contrast (§6.1): the orientations of the a contrario tests.
    pub grad: Vec<(f32, f32)>,
    /// cos of the orientation tolerance.
    pub cos_tol: f64,
    /// p of the a contrario tests: the tolerance over 2π.
    pub p_align: f64,
    /// log₁₀ of the image side N = √(W·H): the number of tests is a power of it.
    pub log_n: f64,
    pub config: &'a DetectConfig,
    /// Points already explained by a primitive (segments, fillets).
    pub used: Vec<bool>,
    /// Points in the zone of a corner.
    pub zone: Vec<bool>,
    /// Edge points by grid cell of `GRID` px (CSR: `cell_start`, `cell_points`).
    pub cell_start: Vec<u32>,
    pub cell_points: Vec<u32>,
    pub pair_tests: u64,
}

impl Ctx<'_> {
    pub fn pos(&self, i: usize) -> Pt {
        (self.edges.points.x[i], self.edges.points.y[i])
    }

    pub fn normal(&self, i: usize) -> Pt {
        (f64::from(self.edges.points.nx[i]), f64::from(self.edges.points.ny[i]))
    }

    /// `κ_c` of the chain of point `i`.
    pub fn kappa(&self, i: usize) -> f64 {
        f64::from(self.edges.chains[self.edges.points.chain[i] as usize].kappa_c).max(1.0)
    }

    /// √(`σ_loc²` + `σ_b²)`: the total scale of the point's localization.
    pub fn scale(&self, i: usize) -> f64 {
        let p = &self.edges.points;
        let (l, b) = (f64::from(p.sigma_loc[i]), f64::from(p.sigma_b[i]));
        (l * l + b * b).sqrt()
    }

    /// `2σ_loc` + `σ_b`: the reach of the mixing of a corner's zones by blur and smoothing (§6.2).
    pub fn blur_reach(&self, i: usize) -> f64 {
        let p = &self.edges.points;
        2.0 * f64::from(p.sigma_loc[i]) + f64::from(p.sigma_b[i])
    }

    /// Whether the orientation at point `i` is within the tolerance of the unit normal `n`.
    pub fn aligned(&self, i: usize, n: Pt) -> bool {
        let (gx, gy) = (f64::from(self.grad[i].0), f64::from(self.grad[i].1));
        let g = (gx * gx + gy * gy).sqrt();
        g > 0.0 && gx * n.0 + gy * n.1 >= g * self.cos_tol
    }

    /// Whether a pairwise test may still be made (§14.3).
    pub fn may_test(&mut self) -> bool {
        if self.pair_tests >= self.config.max_tests {
            return false;
        }
        self.pair_tests += 1;
        true
    }

    /// Median of √v over points.
    pub fn sigma_of(&self, points: impl Iterator<Item = usize>) -> f64 {
        let mut v: Vec<f64> = points.map(|i| (1.0 / self.w[i]).sqrt()).collect();
        if v.is_empty() {
            return 0.01;
        }
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    }

    /// Build the grid of the edge points.
    pub fn index_points(&mut self) {
        let gw = self.width.div_ceil(GRID) as usize;
        let gh = self.height.div_ceil(GRID) as usize;
        let p = &self.edges.points;
        let cell = |i: usize| {
            let x = ((p.x[i] / f64::from(GRID)).floor().max(0.0) as usize).min(gw - 1);
            let y = ((p.y[i] / f64::from(GRID)).floor().max(0.0) as usize).min(gh - 1);
            y * gw + x
        };
        let mut start = vec![0u32; gw * gh + 1];
        for i in 0..p.len() {
            start[cell(i) + 1] += 1;
        }
        for k in 0..gw * gh {
            start[k + 1] += start[k];
        }
        let mut fill = start.clone();
        let mut points = vec![0u32; p.len()];
        for i in 0..p.len() {
            let c = cell(i);
            points[fill[c] as usize] = i as u32;
            fill[c] += 1;
        }
        self.cell_start = start;
        self.cell_points = points;
    }

    /// Edge points within `reach` of `v`, in index order.
    pub fn points_near(&self, v: Pt, reach: f64) -> Vec<u32> {
        let gw = i64::from(self.width.div_ceil(GRID));
        let gh = i64::from(self.height.div_ceil(GRID));
        let g = f64::from(GRID);
        let (x0, x1) = (((v.0 - reach) / g).floor() as i64, ((v.0 + reach) / g).floor() as i64);
        let (y0, y1) = (((v.1 - reach) / g).floor() as i64, ((v.1 + reach) / g).floor() as i64);
        let mut out = Vec::new();
        for y in y0.max(0)..=y1.min(gh - 1) {
            for x in x0.max(0)..=x1.min(gw - 1) {
                let c = (y * gw + x) as usize;
                for &i in &self.cell_points[self.cell_start[c] as usize..self.cell_start[c + 1] as usize] {
                    let q = self.pos(i as usize);
                    if (q.0 - v.0) * (q.0 - v.0) + (q.1 - v.1) * (q.1 - v.1) <= reach * reach {
                        out.push(i);
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// `z_S²` for `n` points of chain κ `kappa`.
    pub fn z2(&self, n: usize, kappa: f64) -> f64 {
        let z = z_sidak(n as f64 / kappa, self.config.alpha);
        z * z
    }
}

/// The 2×2-mask gradients of §6.1 at every edge point: the source planes (Oklab, and alpha when
/// the point is an opacity edge) smoothed at σ = 0.6 locally, differenced over the 2×2 block
/// whose center is nearest to the point, projected on the point's contrast.
fn mask_gradients(image: &RgbaImage, analysis: &Analysis, edges: &Edges) -> Vec<(f32, f32)> {
    // σ = 0.6, truncated at 2 px (the next tap is 4·10⁻⁶ of the center).
    let kernel = crate::raster::gauss::Kernel::new(0.6);
    let taps: Vec<f64> = kernel.g.iter().take(3).map(|&v| f64::from(v)).collect();
    let r = taps.len() - 1;
    let (w, h) = (image.width(), image.height());
    let p = &edges.points;
    let mut out = Vec::with_capacity(p.len());
    let mut rows = vec![[0.0f64; 2]; 2 * r + 2];
    for i in 0..p.len() {
        let (bx, by) = (p.x[i].round() as i64 - 1, p.y[i].round() as i64 - 1);
        let c = p.contrast[i];
        let mut weights = [f64::from(c[0]), f64::from(c[1]), f64::from(c[2]), 0.0];
        let cn = (weights[0] * weights[0] + weights[1] * weights[1] + weights[2] * weights[2]).sqrt();
        if f64::from(p.alpha[i]).abs() > cn {
            weights = [0.0, 0.0, 0.0, 1.0];
        } else if cn > 0.0 {
            for v in &mut weights[..3] {
                *v /= cn;
            }
        } else {
            weights = [1.0, 0.0, 0.0, 0.0];
        }
        let (mut gx, mut gy) = (0.0f64, 0.0f64);
        for (ch, &u) in weights.iter().enumerate() {
            if u == 0.0 {
                continue;
            }
            let value = |x: i64, y: i64| {
                let (x, y) = if x >= 0 && y >= 0 && x < i64::from(w) && y < i64::from(h) {
                    (x as usize, y as usize)
                } else {
                    (mirror(x, w) as usize, mirror(y, h) as usize)
                };
                if ch == 3 {
                    f64::from(image.data()[(y * w as usize + x) * 4 + 3]) / 255.0
                } else {
                    f64::from(analysis.oklab[ch].data()[y * w as usize + x])
                }
            };
            // Horizontal pass at the block's two columns, for every row in reach.
            for (k, row) in rows.iter_mut().enumerate() {
                let y = by - r as i64 + k as i64;
                for (col, slot) in row.iter_mut().enumerate() {
                    let x = bx + col as i64;
                    let mut s = taps[0] * value(x, y);
                    for (j, &t) in taps.iter().enumerate().skip(1) {
                        s += t * (value(x - j as i64, y) + value(x + j as i64, y));
                    }
                    *slot = s;
                }
            }
            let mut s = [[0.0f64; 2]; 2];
            for (dy, srow) in s.iter_mut().enumerate() {
                for (dx, sv) in srow.iter_mut().enumerate() {
                    let center = r + dy;
                    let mut v = taps[0] * rows[center][dx];
                    for (j, &t) in taps.iter().enumerate().skip(1) {
                        v += t * (rows[center - j][dx] + rows[center + j][dx]);
                    }
                    *sv = v;
                }
            }
            gx += u * 0.5 * ((s[0][1] + s[1][1]) - (s[0][0] + s[1][0]));
            gy += u * 0.5 * ((s[1][0] + s[1][1]) - (s[0][0] + s[0][1]));
        }
        out.push((gx as f32, gy as f32));
    }
    out
}

/// Run stage D on the edges of `image`. `analysis` must still hold its smoothed planes (the
/// Förstner operator reads them); the blobs build the pyramid levels of L they need.
/// `clock` is only read (ms).
pub fn detect(
    image: &RgbaImage,
    analysis: &Analysis,
    edges: &Edges,
    config: &DetectConfig,
    clock: &mut dyn FnMut() -> f64,
) -> (Detections, Timings) {
    let mut timings = Vec::new();
    let mut last = clock();
    let mut lap = |name: &'static str, timings: &mut Timings, clock: &mut dyn FnMut() -> f64| {
        let now = clock();
        timings.push((name, now - last));
        last = now;
    };
    let p = &edges.points;
    let w: Vec<f64> = (0..p.len()).map(|i| 1.0 / p.variance(i).max(1e-8)).collect();
    let mut ctx = Ctx {
        edges,
        width: image.width(),
        height: image.height(),
        w,
        grad: Vec::new(),
        cos_tol: crate::num::math::cos(config.angle_tolerance),
        p_align: config.angle_tolerance / std::f64::consts::PI,
        log_n: 0.5 * log10((f64::from(image.width()) * f64::from(image.height())).max(1.0)),
        config,
        used: vec![false; p.len()],
        zone: vec![false; p.len()],
        cell_start: Vec::new(),
        cell_points: Vec::new(),
        pair_tests: 0,
    };
    ctx.index_points();
    ctx.grad = mask_gradients(image, analysis, edges);
    lap("orientations", &mut timings, clock);
    let mut stats = DetectStats::default();
    let (mut segments, mut corners, mut forstner, mut conics, mut absorbed) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    if config.shapes {
        // Whole conics first: their points are not cut into chords by the segments.
        let claim = 0.0;
        let mut found = arcs::find(&mut ctx, claim);
        lap("conics", &mut timings, clock);
        let grown;
        let fused;
        (segments, grown, fused) = lines::segments(&mut ctx);
        stats.grown = grown;
        stats.fused = fused;
        lap("segments", &mut timings, clock);
        let tables = config.tables.for_sigma0(analysis.sigma0);
        if config.corners {
            corners = corners::corners(&mut ctx, &segments, tables);
            forstner = corners::forstner(&mut ctx, analysis, &corners);
        }
        lap("corners", &mut timings, clock);
        arcs::forget_explained(&ctx, &mut found, claim);
        found.extend(arcs::find(&mut ctx, 0.0));
        let grouped;
        (conics, grouped) = arcs::arcs(&mut ctx, found);
        absorbed = arcs::absorbed(&ctx, &segments, &mut conics);
        stats.grouped = grouped;
        lap("arcs", &mut timings, clock);
    }
    let blobs = if config.blobs { blobs::blobs(image, analysis, &ctx) } else { Vec::new() };
    lap("blobs", &mut timings, clock);
    let mut arena = Arena::default();
    arena.build(&ctx, &segments, &corners, &forstner, &conics, &blobs, &absorbed);
    lap("arena", &mut timings, clock);
    stats.segments = arena.count(Kind::Segment);
    stats.corners = arena.count(Kind::Corner);
    stats.rounded = arena.rounded();
    stats.arcs = arena.count(Kind::Arc) + arena.count(Kind::Circle) + arena.count(Kind::Ellipse);
    stats.blobs = arena.count(Kind::Blob);
    stats.pair_tests = ctx.pair_tests;
    stats.capped = ctx.pair_tests >= config.max_tests;
    (Detections { arena, stats }, timings)
}
