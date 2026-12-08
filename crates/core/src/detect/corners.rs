//! Corners (docs/ALGORITHME.md §6.2, §6.3): a corner is a pair of branches (segments) whose lines
//! meet beyond their ends. Its vertex is the covariance-weighted intersection of the branch
//! lines, fitted without the points mixed by the blur near the vertex; whether it is sharp or
//! rounded is the §3.4 test between two models of the *observed* locus (a sharp corner blurred
//! by s looks rounded: the table `corner_locus` of `calib`). Förstner's operator, computed
//! locally at pairs of chain ends that no branch pair explains, adds the small L corners whose
//! branches are too short to be segments.

use super::fit::{Composite, Moments, Pt};
use super::lines::{MIN_POINTS, Segment};
use super::{Ctx, lambda_mdl, log10};
use crate::analysis::Analysis;
use crate::calib::ScaleTables;
use crate::num::math::{atan2, sin_cos, tan};
use crate::num::special::{chi2_upper_quantile, erfc};
use crate::num::sq;

/// A corner.
#[derive(Debug, Clone, PartialEq)]
pub struct Corner {
    pub v: Pt,
    /// Covariance of the vertex (px²).
    pub cov: [[f64; 2]; 2],
    /// Unit directions of the branches away from the vertex.
    pub u1: Pt,
    pub u2: Pt,
    /// Wedge angle between the branches, in (0, π).
    pub angle: f64,
    /// True radius (0: sharp) and the observed fillet radius.
    pub radius: f64,
    pub observed: f64,
    /// `ΔJ_eff` of the sharp model over the rounded one (§6.3).
    pub delta_j: f64,
    pub lambda: f64,
    /// Branch segments (indices) and the corner's significance (that of its weaker branch).
    pub branches: (usize, usize),
    pub log_nfa: f64,
    /// Points of the corner's zone (between and near the branches).
    pub zone: Vec<u32>,
    /// Total scale s of the localisation at the corner.
    pub scale: f64,
}

impl Corner {
    pub fn rounded(&self) -> bool {
        self.radius > 0.0
    }

    /// Tangent points of the fillet (the vertex twice for a sharp corner).
    pub fn tangents(&self) -> (Pt, Pt) {
        let c = Composite { v: self.v, u1: self.u1, u2: self.u2 };
        let (t1, t2, _) = c.fillet(self.radius);
        (t1, t2)
    }
}

/// Intersection of the lines of two segments, with its covariance (§6.2):
/// `n_kᵀ` x = `n_kᵀ` `c_k` + `δ_k`, var `δ_k` = `var_off` + `s_k²` `var_φ` at the intersection.
fn intersect(lines: &[(Pt, Pt, f64, f64)]) -> Option<(Pt, [[f64; 2]; 2])> {
    // lines: (centroid, unit direction, var_phi, var_off). Weighted least squares on the offsets
    // at a first intersection, then once more at the result.
    let solve_at = |at: Option<Pt>| {
        let (mut a, mut b) = ([[0.0; 2]; 2], [0.0; 2]);
        for &(c, t, vp, vo) in lines {
            let n = (-t.1, t.0);
            let var = match at {
                Some(x) => {
                    let s = (x.0 - c.0) * t.0 + (x.1 - c.1) * t.1;
                    vo + s * s * vp
                }
                None => 1.0,
            };
            let w = 1.0 / var.max(1e-12);
            let rhs = n.0 * c.0 + n.1 * c.1;
            a[0][0] += w * n.0 * n.0;
            a[0][1] += w * n.0 * n.1;
            a[1][1] += w * n.1 * n.1;
            b[0] += w * n.0 * rhs;
            b[1] += w * n.1 * rhs;
        }
        a[1][0] = a[0][1];
        let det = a[0][0] * a[1][1] - a[0][1] * a[1][0];
        if det.abs() < 1e-12 * sq(a[0][0] + a[1][1]).max(1e-300) {
            return None;
        }
        let x = ((a[1][1] * b[0] - a[0][1] * b[1]) / det, (a[0][0] * b[1] - a[1][0] * b[0]) / det);
        let cov = [[a[1][1] / det, -a[0][1] / det], [-a[1][0] / det, a[0][0] / det]];
        Some((x, cov))
    };
    let (x0, _) = solve_at(None)?;
    solve_at(Some(x0))
}

/// The line of `seg` refitted without its points within `reach` of `v` (§6.2), as (centroid,
/// direction, `var_φ`, `var_off`); the plain fit when too few points remain.
fn branch(ctx: &Ctx, seg: &Segment, v: Pt, reach: f64) -> (Pt, Pt, f64, f64) {
    let mut m = Moments::default();
    let mut count = 0;
    for i in seg.points() {
        let p = ctx.pos(i);
        if (p.0 - v.0) * (p.0 - v.0) + (p.1 - v.1) * (p.1 - v.1) > reach * reach {
            m.add(p.0, p.1, ctx.w[i]);
            count += 1;
        }
    }
    if count >= MIN_POINTS
        && let Some(l) = m.line()
    {
        let l = l.oriented(seg.line.t);
        return (l.c, l.t, seg.kappa / l.spread.max(1e-12), seg.kappa / l.w.max(1e-12));
    }
    let (vp, vo) = seg.variances();
    (seg.line.c, seg.line.t, vp, vo)
}

/// The weighted residual Σ min(w d², `cap`) of points around composite `c` at radius `r` (`cap`
/// infinite: least squares; finite: the truncated loss of §3.5).
fn composite_cost(pts: &[Pt], w: &[f64], c: &Composite, r: f64, cap: f64) -> f64 {
    pts.iter().zip(w).map(|(p, wi)| (wi * sq(c.distance(*p, r))).min(cap)).sum()
}

/// Best radius in [0, `r_max`] of the composite `c` for the points: a grid of 16 values, then
/// golden section (§6.3). Returns the radius and Σ w d².
pub fn best_radius(pts: &[Pt], w: &[f64], c: &Composite, r_max: f64, cap: f64) -> (f64, f64) {
    let grid: Vec<f64> = (0..16).map(|k| r_max * f64::from(k) * f64::from(k) / 225.0).collect();
    let costs: Vec<f64> = grid.iter().map(|&r| composite_cost(pts, w, c, r, cap)).collect();
    let k = (0..16).min_by(|&a, &b| costs[a].total_cmp(&costs[b]).then(a.cmp(&b))).unwrap_or(0);
    let (mut lo, mut hi) = (grid[k.saturating_sub(1)], grid[(k + 1).min(15)]);
    let g = 0.618_033_988_749_894_9;
    let (mut x1, mut x2) = (hi - g * (hi - lo), lo + g * (hi - lo));
    let (mut f1, mut f2) = (composite_cost(pts, w, c, x1, cap), composite_cost(pts, w, c, x2, cap));
    for _ in 0..40 {
        if f1 <= f2 {
            hi = x2;
            x2 = x1;
            f2 = f1;
            x1 = hi - g * (hi - lo);
            f1 = composite_cost(pts, w, c, x1, cap);
        } else {
            lo = x1;
            x1 = x2;
            f1 = f2;
            x2 = lo + g * (hi - lo);
            f2 = composite_cost(pts, w, c, x2, cap);
        }
    }
    let (r, f) = if f1 <= f2 { (x1, f1) } else { (x2, f2) };
    if costs[k] < f { (grid[k], costs[k]) } else { (r, f) }
}

/// Points of the zone of a corner: every edge point within `reach` of the vertex `v` (the
/// fillet or the blurred tip between the branches, and the branches near the vertex), whatever
/// its chain: on a compressed or noisy image the fillet is often a chain of its own.
/// Only the points inside the wedge (to 1.5 px): the locus of a corner, sharp or rounded, lies
/// between its branches, while compression echoes and other edges beyond the vertex do not.
fn zone_points(ctx: &Ctx, v: Pt, reach: f64, u1: Pt, u2: Pt) -> Vec<u32> {
    let inward = |u: Pt, o: Pt| {
        let d = o.0 * u.0 + o.1 * u.1;
        let n = (o.0 - d * u.0, o.1 - d * u.1);
        let l = (n.0 * n.0 + n.1 * n.1).sqrt().max(1e-12);
        (n.0 / l, n.1 / l)
    };
    let (n1, n2) = (inward(u1, u2), inward(u2, u1));
    ctx.points_near(v, reach)
        .into_iter()
        .filter(|&i| {
            let q = ctx.pos(i as usize);
            let d = (q.0 - v.0, q.1 - v.1);
            d.0 * n1.0 + d.1 * n1.1 >= -1.5 && d.0 * n2.0 + d.1 * n2.1 >= -1.5
        })
        .collect()
}

/// Whether two segments share a chain.
fn same_chain(ctx: &Ctx, s1: &Segment, s2: &Segment) -> bool {
    let p = &ctx.edges.points;
    s1.support.iter().any(|a| s2.support.iter().any(|b| p.chain[a.0 as usize] == p.chain[b.0 as usize]))
}

/// Corners from pairs of segments (end of one, start of the next in walk order).
#[allow(clippy::too_many_lines)] // candidate pairs, then each corner: vertex, zone, decision
pub(crate) fn corners(ctx: &mut Ctx, segs: &[Segment], tables: &ScaleTables) -> Vec<Corner> {
    /// \[technique] Grid cell (px) and reach (cells) of the search of the branches of a corner.
    const CELL: f64 = 16.0;
    const SEARCH: i64 = 3;
    let gw = (f64::from(ctx.width) / CELL).ceil() as i64 + 1;
    let gh = (f64::from(ctx.height) / CELL).ceil() as i64 + 1;
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); (gw * gh) as usize];
    for (j, s) in segs.iter().enumerate() {
        let (x, y) = (
            ((s.a.0 / CELL).floor() as i64).clamp(0, gw - 1),
            ((s.a.1 / CELL).floor() as i64).clamp(0, gh - 1),
        );
        grid[(x + gw * y) as usize].push(j as u32);
    }
    let min_turn = 5f64.to_radians();
    let mut pairs: Vec<(f64, usize, usize, Pt)> = Vec::new();
    for (i, s1) in segs.iter().enumerate() {
        let last = s1.support[0].0 as usize;
        let (cx, cy) = ((s1.b.0 / CELL).floor() as i64, (s1.b.1 / CELL).floor() as i64);
        let mut found: Vec<(f64, usize, Pt)> = Vec::new();
        for y in cy - SEARCH..=cy + SEARCH {
            for x in cx - SEARCH..=cx + SEARCH {
                if x < 0 || y < 0 || x >= gw || y >= gh {
                    continue;
                }
                for &j in &grid[(x + gw * y) as usize] {
                    let j = j as usize;
                    if j == i {
                        continue;
                    }
                    let s2 = &segs[j];
                    let (t1, t2) = (s1.line.t, s2.line.t);
                    let turn = atan2(t1.0 * t2.1 - t1.1 * t2.0, t1.0 * t2.0 + t1.1 * t2.1);
                    if turn.abs() < min_turn {
                        continue;
                    }
                    let Some((v, _)) = intersect(&[(s1.line.c, t1, 1.0, 1.0), (s2.line.c, t2, 1.0, 1.0)])
                    else {
                        continue;
                    };
                    let e1 = (v.0 - s1.b.0) * t1.0 + (v.1 - s1.b.1) * t1.1;
                    let e2 = (s2.a.0 - v.0) * t2.0 + (s2.a.1 - v.1) * t2.1;
                    if e1 < -2.0 || e2 < -2.0 {
                        continue;
                    }
                    let d1 = ((v.0 - s1.b.0) * (v.0 - s1.b.0) + (v.1 - s1.b.1) * (v.1 - s1.b.1)).sqrt();
                    let d2 = ((v.0 - s2.a.0) * (v.0 - s2.a.0) + (v.1 - s2.a.1) * (v.1 - s2.a.1)).sqrt();
                    // Same chain, consecutive: a fillet may lie between (up to half the shorter
                    // branch); else only the blur zone of a sharp corner.
                    let first = s2.support[0].0 as usize;
                    let consecutive = same_chain(ctx, s1, s2);
                    let sharp_reach = 4.0 + 3.0 * ctx.blur_reach(last).max(ctx.blur_reach(first));
                    let reach =
                        if consecutive { sharp_reach.max(s1.length().min(s2.length())) } else { sharp_reach };
                    if d1 > reach || d2 > reach {
                        continue;
                    }
                    found.push((d1 + d2, j, v));
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        found.truncate(ctx.config.max_partners);
        pairs.extend(found.into_iter().map(|(c, j, v)| (c, i, j, v)));
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut end_used = vec![false; segs.len()];
    let mut start_used = vec![false; segs.len()];
    let mut out = Vec::new();
    for (_, i, j, v0) in pairs {
        if end_used[i] || start_used[j] || !ctx.may_test() {
            continue;
        }
        let (s1, s2) = (&segs[i], &segs[j]);
        let last = s1.support[0].0 as usize;
        let reach_ex = ctx.blur_reach(last).max(ctx.blur_reach(s2.support[0].0 as usize));
        let b1 = branch(ctx, s1, v0, reach_ex);
        let b2 = branch(ctx, s2, v0, reach_ex);
        let Some((v, cov)) = intersect(&[b1, b2]) else { continue };
        let u1 = (-b1.1.0, -b1.1.1);
        let u2 = b2.1;
        let composite = Composite { v, u1, u2 };
        let angle = composite.angle();
        let d1 = (sq(v.0 - s1.b.0) + sq(v.1 - s1.b.1)).sqrt();
        let d2 = (sq(v.0 - s2.a.0) + sq(v.1 - s2.a.1)).sqrt();
        let zone_reach = d1.max(d2) + 3.0 + reach_ex;
        let zone = zone_points(ctx, v, zone_reach, u1, u2);
        let kappa = s1.kappa.max(s2.kappa);
        let scale = {
            let mut s: Vec<f64> = zone.iter().map(|&k| ctx.scale(k as usize)).collect();
            if s.is_empty() {
                s.push(ctx.scale(last));
            }
            s.sort_by(f64::total_cmp);
            s[s.len() / 2]
        };
        // Largest radius whose tangent points stay on both branches.
        let far =
            (sq(v.0 - s1.a.0) + sq(v.1 - s1.a.1)).sqrt().min((sq(v.0 - s2.b.0) + sq(v.1 - s2.b.1)).sqrt());
        let r_max = tan(0.5 * angle) * far;
        let sharp_obs = (scale * tables.corner_observed(angle, 0.0)).min(r_max);
        let sigma = f64::midpoint(s1.sigma, s2.sigma);
        let lambda = lambda_mdl(far * 2.0, sigma);
        let zone_pts: Vec<Pt> = zone.iter().map(|&k| ctx.pos(k as usize)).collect();
        // The locus model has its own error (calibrated), added to the points' variance.
        let model_var = sq(tables.corner_model_sigma(angle) * scale);
        let zone_w: Vec<f64> = zone.iter().map(|&k| 1.0 / (1.0 / ctx.w[k as usize] + model_var)).collect();
        let (observed, delta_j) = if zone.len() >= 3 && r_max > 0.0 {
            let cap = f64::INFINITY;
            let j_sharp = composite_cost(&zone_pts, &zone_w, &composite, sharp_obs, cap) / kappa;
            let (r, j_round) = best_radius(&zone_pts, &zone_w, &composite, r_max, cap);
            (r, j_sharp - j_round / kappa)
        } else {
            (sharp_obs, 0.0)
        };
        let rounded = delta_j > lambda;
        // A pair far apart on one chain is a corner only if the composite explains the points in
        // between (else it is a long curve between two straight parts).
        if d1.max(d2) > 4.0 + 3.0 * reach_ex {
            let r_use = if rounded { observed } else { sharp_obs };
            let z2 = ctx.z2(zone.len().max(1), kappa);
            if zone_pts.iter().zip(&zone_w).any(|(p, wi)| wi * sq(composite.distance(*p, r_use)) > z2) {
                continue;
            }
        }
        let radius = if rounded { scale * tables.corner_true(angle, observed / scale) } else { 0.0 };
        end_used[i] = true;
        start_used[j] = true;
        // The points the corner explains: those on its observed locus.
        let r_use = if rounded { observed } else { sharp_obs };
        let zone: Vec<u32> =
            zone.into_iter().filter(|&k| composite.distance(ctx.pos(k as usize), r_use) <= 1.5).collect();
        for &k in &zone {
            ctx.used[k as usize] = true;
            ctx.zone[k as usize] = true;
        }
        out.push(Corner {
            v,
            cov,
            u1,
            u2,
            angle,
            radius,
            observed,
            delta_j,
            lambda,
            branches: (i, j),
            log_nfa: s1.log_nfa.max(s2.log_nfa),
            zone,
            scale,
        });
    }
    out
}

/// A corner found by Förstner's operator (§6.2) where no branch pair explains a pair of chain
/// ends: position x̂ = M⁻¹ Σ w g gᵀ x, covariance σ̂² M⁻¹.
#[derive(Debug, Clone, PartialEq)]
pub struct ForstnerCorner {
    pub v: Pt,
    pub cov: [[f64; 2]; 2],
    /// Roundness q = 4 det M / (tr M)².
    pub q: f64,
    pub log_nfa: f64,
}

/// Grid of points by cell (Förstner candidates).
type Grid = std::collections::BTreeMap<(i64, i64), Vec<usize>>;
/// \[technique] Grid cell (px) of the merging of duplicate corners.
const GRID_CELL: f64 = 16.0;

/// log₁₀ of the upper tail of `χ²_k` at x (Wilson–Hilferty, asymptotic beyond 8 σ).
fn log10_chi2_tail(k: f64, x: f64) -> f64 {
    let a = 2.0 / (9.0 * k);
    let z = (crate::num::math::cbrt(x / k) - (1.0 - a)) / a.sqrt();
    if z < 8.0 {
        log10(0.5 * erfc(z * std::f64::consts::FRAC_1_SQRT_2).max(1e-300))
    } else {
        // Mills ratio: Φ̄(z) ≈ φ(z)/z.
        (-0.5 * z * z - crate::num::math::ln(z * (2.0 * std::f64::consts::PI).sqrt()))
            / std::f64::consts::LN_10
    }
}

/// Förstner corners at pairs of chain ends close to each other and away from the corners found.
#[allow(clippy::too_many_lines)] // candidates, then the operator, test and position at each
pub(crate) fn forstner(ctx: &mut Ctx, analysis: &Analysis, found: &[Corner]) -> Vec<ForstnerCorner> {
    let edges = ctx.edges;
    if analysis.smoothed[0].width() == 0 {
        return Vec::new();
    }
    // Ends of open chains not inside a segment.
    let mut ends: Vec<usize> = Vec::new();
    for c in &edges.chains {
        // Short chains are mostly noise; a corner's sides are not.
        if c.closed || c.len < 8 {
            continue;
        }
        let r = c.range();
        ends.push(r.start);
        ends.push(r.end - 1);
    }
    // Grids (16 px) of the ends, of the corners found and of the candidates: no pair loop.
    let key = |p: Pt| ((p.0 / GRID_CELL).floor() as i64, (p.1 / GRID_CELL).floor() as i64);
    let near = |grid: &Grid, p: Pt| -> Vec<usize> {
        let (cx, cy) = key(p);
        let mut out = Vec::new();
        for y in cy - 1..=cy + 1 {
            for x in cx - 1..=cx + 1 {
                if let Some(v) = grid.get(&(x, y)) {
                    out.extend_from_slice(v);
                }
            }
        }
        out.sort_unstable();
        out
    };
    // Chains that carry a validated primitive (one side of the corner must: the other is the
    // short branch).
    let carries: Vec<bool> = edges.chains.iter().map(|c| c.range().any(|q| ctx.used[q])).collect();
    let mut end_grid = Grid::new();
    for (k, &i) in ends.iter().enumerate() {
        end_grid.entry(key(ctx.pos(i))).or_default().push(k);
    }
    let mut corner_grid = Grid::new();
    for (k, c) in found.iter().enumerate() {
        corner_grid.entry(key(c.v)).or_default().push(k);
    }
    let mut cand_grid = Grid::new();
    let mut cands: Vec<Pt> = Vec::new();
    for (a, &i) in ends.iter().enumerate() {
        for b in near(&end_grid, ctx.pos(i)) {
            let j = ends[b];
            let (ci, cj) = (edges.points.chain[i], edges.points.chain[j]);
            if b <= a || ci == cj || (!carries[ci as usize] && !carries[cj as usize]) {
                continue;
            }
            let (p, q) = (ctx.pos(i), ctx.pos(j));
            let reach = (2.0 + ctx.blur_reach(i).max(ctx.blur_reach(j))).min(GRID_CELL);
            let d2 = (p.0 - q.0) * (p.0 - q.0) + (p.1 - q.1) * (p.1 - q.1);
            if d2 > reach * reach {
                continue;
            }
            let m = (f64::midpoint(p.0, q.0), f64::midpoint(p.1, q.1));
            let explained = near(&corner_grid, m)
                .iter()
                .any(|&c| sq(found[c].v.0 - m.0) + sq(found[c].v.1 - m.1) < 4.0 * reach * reach);
            if !explained
                && !near(&cand_grid, m)
                    .iter()
                    .any(|&c| sq(cands[c].0 - m.0) + sq(cands[c].1 - m.1) < reach * reach)
            {
                cand_grid.entry(key(m)).or_default().push(cands.len());
                cands.push(m);
            }
        }
        if cands.len() as u64 >= ctx.config.max_tests / 1000 {
            break;
        }
    }
    let s0 = analysis.sigma0;
    let taps = crate::raster::gauss::smoothing_taps(s0);
    // Variance of a central difference of the smoothed plane for unit white noise.
    let r = taps.len() as i64 - 1;
    let tap = |j: i64| if j.abs() <= r { taps[j.unsigned_abs() as usize] } else { 0.0 };
    let gain2 = (-r - 1..=r + 1).map(|j| sq(0.5 * (tap(j - 1) - tap(j + 1)))).sum::<f64>()
        * (-r..=r).map(|j| tap(j) * tap(j)).sum::<f64>();
    let scale = edges.stats.threshold_scale.max(1.0);
    let sw = 1.5 * s0;
    let radius = (3.0 * sw).ceil() as i64;
    let count = cands.len().max(1) as f64;
    let mut out = Vec::new();
    for m in cands {
        let (px, py) = (m.0.floor() as i64, m.1.floor() as i64);
        // Noise of the Oklab channels at the local colour.
        let (w, h) = (analysis.oklab[0].width(), analysis.oklab[0].height());
        let rgb = {
            let x = crate::raster::plane::mirror(px, w);
            let y = crate::raster::plane::mirror(py, h);
            let lab = [0, 1, 2].map(|c| f64::from(analysis.oklab[c].get(x, y)));
            oklab_to_linear(lab)
        };
        let cov = analysis.noise.oklab_covariance(rgb, m.0, m.1);
        let sg: [f64; 3] = std::array::from_fn(|c| (cov[c][c] * gain2 * scale).max(1e-12).sqrt());
        let (mut mm, mut b) = ([[0.0f64; 2]; 2], [0.0f64; 2]);
        let (mut sumw, mut sumw2) = (0.0, 0.0);
        let mut samples = Vec::new();
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let (x, y) = (px + dx, py + dy);
                let c = (x as f64 + 0.5, y as f64 + 0.5);
                let d2 = sq(c.0 - m.0) + sq(c.1 - m.1);
                let wt = crate::num::math::exp(-0.5 * d2 / (sw * sw));
                sumw += wt;
                sumw2 += wt * wt;
                for (ch, &s) in sg.iter().enumerate() {
                    let pl = &analysis.smoothed[ch];
                    let gx = 0.5 * f64::from(pl.get_mirrored(x + 1, y) - pl.get_mirrored(x - 1, y)) / s;
                    let gy = 0.5 * f64::from(pl.get_mirrored(x, y + 1) - pl.get_mirrored(x, y - 1)) / s;
                    mm[0][0] += wt * gx * gx;
                    mm[0][1] += wt * gx * gy;
                    mm[1][1] += wt * gy * gy;
                    let proj = gx * c.0 + gy * c.1;
                    b[0] += wt * gx * proj;
                    b[1] += wt * gy * proj;
                    samples.push((wt, gx, gy, c));
                }
            }
        }
        mm[1][0] = mm[0][1];
        let tr = mm[0][0] + mm[1][1];
        let det = mm[0][0] * mm[1][1] - mm[0][1] * mm[1][0];
        if tr <= 0.0 || det <= 0.0 {
            continue;
        }
        // Satterthwaite: tr M ≈ (n_px/n_w) χ²_{2C n_w}, n_w = A/(2π σ₀²), A = (Σw)²/Σw².
        let n_w = (sumw * sumw / sumw2) / (2.0 * std::f64::consts::PI * s0 * s0);
        let dof = 6.0 * n_w;
        let stat = tr * n_w / sumw;
        let log_p = log10_chi2_tail(dof, stat);
        let log_nfa = log10(count) + log_p;
        let q = 4.0 * det / (tr * tr);
        if log_nfa > ctx.config.log_epsilon || q <= 0.5 || stat < chi2_upper_quantile(dof, 1e-5) {
            continue;
        }
        let v = ((mm[1][1] * b[0] - mm[0][1] * b[1]) / det, (mm[0][0] * b[1] - mm[1][0] * b[0]) / det);
        if sq(v.0 - m.0) + sq(v.1 - m.1) > (radius * radius) as f64 {
            continue;
        }
        let res: f64 =
            samples.iter().map(|&(wt, gx, gy, c)| wt * sq(gx * (c.0 - v.0) + gy * (c.1 - v.1))).sum();
        let s2 = res / sumw;
        let inv = [[mm[1][1] / det, -mm[0][1] / det], [-mm[1][0] / det, mm[0][0] / det]];
        out.push(ForstnerCorner { v, cov: inv.map(|row| row.map(|x| x * s2)), q, log_nfa });
    }
    out
}

/// Linear sRGB of an Oklab colour (inverse of `raster::oklab`), for the noise model.
fn oklab_to_linear(lab: [f64; 3]) -> [f64; 3] {
    let [l, a, b] = lab;
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        (4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3).clamp(0.0, 1.0),
        (-1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3).clamp(0.0, 1.0),
        (-0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701 * s3).clamp(0.0, 1.0),
    ]
}

/// Direction (radians) of a unit vector.
pub fn direction(u: Pt) -> f64 {
    atan2(u.1, u.0)
}

/// Unit vector of direction `a`.
pub fn unit(a: f64) -> Pt {
    let (s, c) = sin_cos(a);
    (c, s)
}
