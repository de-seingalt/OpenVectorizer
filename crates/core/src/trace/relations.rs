//! Stage I of docs/ALGORITHM.md §11 (phase P6a): relations between the primitives of the whole
//! image, once every run is segmented (G) and before the drawing (H). Lines become parallel,
//! orthogonal or aligned on the axes, then collinear; arcs get equal radii or a common center.
//! Raster guides that several boundaries follow are one element, refitted on all their points.
//!
//! A relation that removes q degrees of freedom by putting an element in a class is accepted if
//! `ΔJ_eff + 2 ln(n_type + 1) < λ q` (§11.2), greedily from the cheapest. `ΔJ_eff` is the
//! least-squares increase of each element's residual under the class value, from its normal
//! matrix (exact for the angle of a line, `(λ₊ − λ₋) sin² δ`, and for its offset; second order
//! for circles), every point weighted by `1/(κ_c v)`. The dead zone is left out: that is the
//! prudent side (it would only make relations cheaper). Classes of one value are solved by
//! elimination (§11.3): a union-find gives one variable per class, its precision-weighted mean.

use super::attach::{GuideModel, Shape};
use super::criterion::{kappa_finite, lambda};
use super::segment::Model;
use super::{Item, RunPlan};
use crate::fit::P;
use crate::num::math::{atan2, ln, sin_cos};
use crate::num::sq;

/// \[budget] Window of the candidates of parallelism and orthogonality (radians, §11.1: 2–4°).
const ANGLE_WINDOW: f64 = 3.0 * std::f64::consts::PI / 180.0;
/// \[budget] Window of the candidates of collinearity (px across the line).
const OFFSET_WINDOW: f64 = 1.5;
/// \[budget] Relative window of the candidates of equal radii (§11.1: 3–5 %).
const RADIUS_WINDOW: f64 = 0.04;
/// \[budget] Window of the candidates of concentricity (px).
const CENTER_WINDOW: f64 = 2.0;
/// \[budget] Partners per element (§14.3).
const MAX_PARTNERS: usize = 16;
/// \[numeric] Fewest points of an element.
const MIN_POINTS: usize = 4;
/// \[probability] A point farther than this many standard deviations (beyond τ) from its piece's primitive is
/// left out of the element's statistics (a bridged detail).
const INLIER_Z: f64 = 4.0;
/// \[calibration] Error (px) common to all the points of a primitive: the systematic error of the localization
/// (§3.1), correlated along a boundary, which the number of points does not average out. It
/// bounds the precision of the parameters of the relations (calibration: targets I, P6a).
const SIGMA_COMMON: f64 = 0.08;

/// The normal matrix of a circle with the common error [`SIGMA_COMMON`] added to the variance of
/// each of its parameters: (H⁻¹ + σ² I)⁻¹.
fn capped(h: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let inverse = |m: [[f64; 3]; 3]| -> Option<[[f64; 3]; 3]> {
        let mut out = [[0.0; 3]; 3];
        for col in 0..3 {
            let mut e = [0.0; 3];
            e[col] = 1.0;
            let x = crate::detect::fit::solve(m, e)?;
            for row in 0..3 {
                out[row][col] = x[row];
            }
        }
        Some(out)
    };
    let Some(mut cov) = inverse(h) else { return h };
    for (i, row) in cov.iter_mut().enumerate() {
        row[i] += sq(SIGMA_COMMON);
    }
    inverse(cov).unwrap_or(h)
}

/// \[definition] Period of the orientations (parallel and orthogonal lines are one class).
const QUARTER: f64 = std::f64::consts::FRAC_PI_2;

/// What stage I accepted, for the report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RelationStats {
    /// Lines and arcs considered.
    pub lines: u64,
    pub arcs: u64,
    /// Accepted relations (one per element that joins a class): parallel or orthogonal, on an
    /// axis (horizontal, vertical, 45°), collinear, equal radius, concentric.
    pub parallel: u64,
    pub axis: u64,
    pub collinear: u64,
    pub radius: u64,
    pub concentric: u64,
}

/// Weighted sums of a circle's points, its normal matrix, center and radius.
type CircleSums = (Sums, [[f64; 3]; 3], P, f64);

/// Where an element's points are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Owner {
    /// A free piece: run, item, piece.
    Free(usize, usize, usize),
    /// A raster guide (index in the models), with all the pieces that follow it.
    Guide(usize),
}

/// Weighted sums of an element's points (weights `1/(κ_c v)`).
#[derive(Debug, Clone, Copy, Default)]
struct Sums {
    w: f64,
    x: f64,
    y: f64,
    xx: f64,
    xy: f64,
    yy: f64,
    /// Σ w v (for the typical variance).
    wv: f64,
    lo: P,
    hi: P,
    count: usize,
}

impl Sums {
    fn add(&mut self, p: P, w: f64, v: f64) {
        if self.count == 0 {
            self.lo = p;
            self.hi = p;
        }
        self.w += w;
        self.x += w * p.x;
        self.y += w * p.y;
        self.xx += w * p.x * p.x;
        self.xy += w * p.x * p.y;
        self.yy += w * p.y * p.y;
        self.wv += w * v;
        self.lo = P::new(self.lo.x.min(p.x), self.lo.y.min(p.y));
        self.hi = P::new(self.hi.x.max(p.x), self.hi.y.max(p.y));
        self.count += 1;
    }
}

/// A line element: centroid, direction angle in [0, π), precision of the angle and of the offset.
#[derive(Debug, Clone)]
struct LineElem {
    owner: Owner,
    c: P,
    theta: f64,
    angle_prec: f64,
    offset_prec: f64,
    lo: P,
    hi: P,
    var: f64,
}

/// A circle element: center, radius, normal matrix of (cx, cy, r).
#[derive(Debug, Clone)]
struct CircleElem {
    owner: Owner,
    c: P,
    r: f64,
    h: [[f64; 3]; 3],
    lo: P,
    hi: P,
    var: f64,
}

/// One-value classes over elements (union-find, §11.3): each class has a value `mean`
/// (fixed for an attractor), the precision-weighted sums and its cost ΔJ.
struct Classes {
    parent: Vec<usize>,
    members: Vec<Vec<usize>>,
    /// Each element's value, unwrapped about its class (periodic values).
    value: Vec<f64>,
    prec: Vec<f64>,
    fixed: Vec<Option<f64>>,
    lo: Vec<P>,
    hi: Vec<P>,
    /// Σ var of the members and their count (typical variance of the class).
    var: Vec<f64>,
    period: Option<f64>,
}

impl Classes {
    fn new(value: Vec<f64>, prec: Vec<f64>, boxes: &[(P, P, f64)], period: Option<f64>) -> Self {
        let n = value.len();
        Classes {
            parent: (0..n).collect(),
            members: (0..n).map(|i| vec![i]).collect(),
            value,
            prec,
            fixed: vec![None; n],
            lo: boxes.iter().map(|b| b.0).collect(),
            hi: boxes.iter().map(|b| b.1).collect(),
            var: boxes.iter().map(|b| b.2).collect(),
            period,
        }
    }

    /// Add an attractor of fixed value (an axis); returns its index.
    fn attractor(&mut self, value: f64) -> usize {
        let i = self.parent.len();
        self.parent.push(i);
        self.members.push(Vec::new());
        self.value.push(value);
        self.prec.push(0.0);
        self.fixed.push(Some(value));
        self.lo.push(P::new(f64::MAX, f64::MAX));
        self.hi.push(P::new(f64::MIN, f64::MIN));
        self.var.push(0.0);
        i
    }

    fn find(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }

    /// The value of class `a` (a root) and its cost ΔJ.
    fn state(&self, a: usize) -> (f64, f64) {
        let (mut sp, mut spx) = (0.0, 0.0);
        for &m in &self.members[a] {
            sp += self.prec[m];
            spx += self.prec[m] * self.value[m];
        }
        let mean = self.fixed[a].unwrap_or(if sp > 0.0 { spx / sp } else { self.value[a] });
        let cost = self.members[a].iter().map(|&m| self.prec[m] * sq(self.value[m] - mean)).sum();
        (mean, cost)
    }

    /// Shift that brings value `x` nearest to `to` (periodic values).
    fn unwrap(&self, x: f64, to: f64) -> f64 {
        match self.period {
            Some(t) => x + t * ((to - x) / t).round(),
            None => x,
        }
    }

    /// The cost increase of merging roots `a` and `b`, the merged value and the merged box.
    fn merge_cost(&self, a: usize, b: usize) -> Option<(f64, f64)> {
        if self.fixed[a].is_some() && self.fixed[b].is_some() {
            return None;
        }
        let (ma, ca) = self.state(a);
        let (mb, cb) = self.state(b);
        let shift = self.unwrap(mb, ma) - mb;
        let (mut sp, mut spx) = (0.0, 0.0);
        for (&m, s) in
            self.members[a].iter().map(|m| (m, 0.0)).chain(self.members[b].iter().map(|m| (m, shift)))
        {
            sp += self.prec[m];
            spx += self.prec[m] * (self.value[m] + s);
        }
        let fixed = self.fixed[a].or(self.fixed[b].map(|f| f + shift));
        let mean = fixed.unwrap_or(if sp > 0.0 { spx / sp } else { ma });
        let cost: f64 = self.members[a].iter().map(|&m| self.prec[m] * sq(self.value[m] - mean)).sum::<f64>()
            + self.members[b].iter().map(|&m| self.prec[m] * sq(self.value[m] + shift - mean)).sum::<f64>();
        Some((cost - ca - cb, mean))
    }

    fn merge(&mut self, a: usize, b: usize) {
        let (ma, _) = self.state(a);
        let (mb, _) = self.state(b);
        let shift = self.unwrap(mb, ma) - mb;
        let moved = std::mem::take(&mut self.members[b]);
        for &m in &moved {
            self.value[m] += shift;
        }
        if let Some(f) = self.fixed[b] {
            self.fixed[a] = Some(f + shift);
        }
        self.members[a].extend(moved);
        self.parent[b] = a;
        self.lo[a] = P::new(self.lo[a].x.min(self.lo[b].x), self.lo[a].y.min(self.lo[b].y));
        self.hi[a] = P::new(self.hi[a].x.max(self.hi[b].x), self.hi[a].y.max(self.hi[b].y));
        self.var[a] += self.var[b];
    }

    /// λ of a relation between roots `a` and `b` (§11.2): L the diagonal of the box of all their
    /// elements, σ̄ the root of their mean variance.
    fn lambda(&self, a: usize, b: usize, g: f64) -> f64 {
        let lo = P::new(self.lo[a].x.min(self.lo[b].x), self.lo[a].y.min(self.lo[b].y));
        let hi = P::new(self.hi[a].x.max(self.hi[b].x), self.hi[a].y.max(self.hi[b].y));
        let count = (self.members[a].len() + self.members[b].len()).max(1) as f64;
        let var = (self.var[a] + self.var[b]) / count;
        lambda(g, (hi - lo).len(), var.max(1e-6).sqrt())
    }

    /// Greedy acceptance (§11.2) of the candidate pairs, cheapest first: a merge is kept if its
    /// cost increase plus `2 ln(n_type + 1)` stays under `λ q`. Returns the merges accepted with
    /// an attractor and the others.
    fn greedy(&mut self, mut pairs: Vec<Pair>, n_type: usize, q: f64, g: f64) -> (u64, u64) {
        pairs.sort_unstable_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        let choice = 2.0 * ln(n_type as f64 + 1.0);
        let (mut fixed, mut free) = (0, 0);
        for (_, i, j) in pairs {
            let (a, b) = (self.find(i as usize), self.find(j as usize));
            if a == b {
                continue;
            }
            let Some((increase, _)) = self.merge_cost(a, b) else { continue };
            if increase + choice < self.lambda(a, b, g) * q {
                let attracted = self.fixed[a].is_some() || self.fixed[b].is_some();
                if attracted {
                    fixed += 1;
                } else {
                    free += 1;
                }
                // Keep the attractor (or the larger class) as the root.
                if self.fixed[b].is_some()
                    || (self.fixed[a].is_none() && self.members[b].len() > self.members[a].len())
                {
                    self.merge(b, a);
                } else {
                    self.merge(a, b);
                }
            }
        }
        (fixed, free)
    }

    /// The class of element `i` and its value (in the unwrapped coordinate of the class, where
    /// the element's own value is `self.value[i]`), if the class has more than the element.
    fn solved(&mut self, i: usize) -> Option<(usize, f64)> {
        let a = self.find(i);
        if self.members[a].len() < 2 && self.fixed[a].is_none() {
            return None;
        }
        Some((a, self.state(a).0))
    }
}

/// A candidate merge: its cost and the two elements (stored on 32 bits: an image has far fewer
/// primitives, and the pairs of a large image take tens of MB).
type Pair = (f64, u32, u32);

/// Candidate pairs among sorted values: each element with its next partners within `window`
/// (at most [`MAX_PARTNERS`]), with the cost of merging the two alone. `period` wraps the values.
fn pairs_1d(value: &[f64], prec: &[f64], window: &dyn Fn(usize) -> f64, period: Option<f64>) -> Vec<Pair> {
    let n = value.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| value[a].total_cmp(&value[b]).then(a.cmp(&b)));
    // Two passes, counting then storing: the pairs of a large image take tens of MB, kept at
    // their exact size.
    let visit = |emit: &mut dyn FnMut(f64, usize, usize)| {
        for (k, &i) in order.iter().enumerate() {
            for step in 1..=MAX_PARTNERS.min(n.saturating_sub(1)) {
                let (j, wrap) = match period {
                    Some(t) => {
                        let pos = k + step;
                        (order[pos % n], if pos >= n { t } else { 0.0 })
                    }
                    None if k + step < n => (order[k + step], 0.0),
                    None => break,
                };
                if j == i {
                    break;
                }
                let d = value[j] + wrap - value[i];
                if d > window(i).max(window(j)) {
                    break;
                }
                let p = prec[i] * prec[j] / (prec[i] + prec[j]).max(1e-300);
                emit(p * d * d, i.min(j), i.max(j));
            }
        }
    };
    let mut count = 0;
    visit(&mut |_, _, _| count += 1);
    let mut out = Vec::with_capacity(count);
    visit(&mut |cost, i, j| out.push((cost, i as u32, j as u32)));
    out.sort_unstable_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    out.dedup_by(|x, y| x.1 == y.1 && x.2 == y.2);
    out
}

/// Mark piece `k` of a span as fixed by a relation.
fn mark(span: &mut super::SpanPlan, k: usize) {
    span.regular.resize(span.pieces.len(), false);
    span.regular[k] = true;
}

/// The points of a piece, their variances and the piece's `κ_c`.
fn piece_points(plan: &RunPlan, item: usize, from: usize, to: usize) -> (&[P], &[f64], f64) {
    let Item::Span(span) = &plan.items[item] else { unreachable!("pieces belong to spans") };
    let n = to - from + 1;
    let s = &plan.settings;
    let kappa = kappa_finite(&s.rho, n);
    (&span.pts[from..=to], &span.var[from..=to], kappa)
}

/// Stage I on the planned runs: the lines and arcs of `plans` (and the raster guides in `models`)
/// regularized in place. `g` is the Geometry setting.
#[allow(clippy::too_many_lines)] // gather the elements, solve the classes, apply
pub(crate) fn regularize(plans: &mut [Option<RunPlan>], models: &mut [GuideModel], g: f64) -> RelationStats {
    let mut stats = RelationStats::default();
    if g <= 0.0 {
        return stats;
    }
    // 1. Elements: free lines and arcs, and the guides (all their pieces together).
    let mut line_sums: std::collections::BTreeMap<Owner, (Sums, P, P)> = std::collections::BTreeMap::new();
    let mut circle_sums: std::collections::BTreeMap<Owner, CircleSums> = std::collections::BTreeMap::new();
    for (run, plan) in plans.iter().enumerate() {
        let Some(plan) = plan else { continue };
        for (item, it) in plan.items.iter().enumerate() {
            let Item::Span(span) = it else { continue };
            if span.poster {
                continue;
            }
            for (k, piece) in span.pieces.iter().enumerate() {
                let (owner, shape) = match piece.model {
                    Model::Line(l) => (Owner::Free(run, item, k), Shape::Line { c: l.centroid, t: l.dir }),
                    Model::Arc(c) => (Owner::Free(run, item, k), Shape::Circle { c: c.center, r: c.r }),
                    Model::Guide(a) => {
                        let m = span.attached[a].model;
                        (Owner::Guide(m), models[m].shape)
                    }
                    _ => continue,
                };
                if piece.to + 1 - piece.from < MIN_POINTS {
                    continue;
                }
                let (pts, var, kappa) = piece_points(plan, item, piece.from, piece.to);
                let tau = plan.settings.tau;
                for (&p, &v) in pts.iter().zip(var) {
                    let d = match shape {
                        Shape::Line { c, t } => (p - c).dot(P::new(-t.y, t.x)),
                        Shape::Circle { c, r } => (p - c).len() - r,
                        Shape::Ellipse(_) => continue,
                    };
                    if (d.abs() - tau).max(0.0) > INLIER_Z * v.sqrt() {
                        continue;
                    }
                    let w = 1.0 / (kappa * v);
                    match shape {
                        Shape::Line { c, t } => {
                            line_sums.entry(owner).or_insert((Sums::default(), c, t)).0.add(p, w, v);
                        }
                        Shape::Circle { c, r } => {
                            let e =
                                circle_sums.entry(owner).or_insert((Sums::default(), [[0.0; 3]; 3], c, r));
                            e.0.add(p, w, v);
                            let u = (p - c).normalized_or_x();
                            let jac = [-u.x, -u.y, -1.0];
                            for a in 0..3 {
                                for b in 0..3 {
                                    e.1[a][b] += w * jac[a] * jac[b];
                                }
                            }
                        }
                        Shape::Ellipse(_) => {}
                    }
                }
            }
        }
    }
    let mut lines: Vec<LineElem> = Vec::new();
    for (owner, (s, c0, t0)) in line_sums {
        if s.count < MIN_POINTS || s.w <= 0.0 {
            continue;
        }
        // About the current line (a robust fit is not least squares): the inliers' centroid
        // projected on it, and the scatter along it.
        let m = P::new(s.x / s.w, s.y / s.w);
        let c = c0 + t0 * (m - c0).dot(t0);
        let (sxx, sxy, syy) = (s.xx - s.w * m.x * m.x, s.xy - s.w * m.x * m.y, s.yy - s.w * m.y * m.y);
        let along = t0.x * t0.x * sxx + 2.0 * t0.x * t0.y * sxy + t0.y * t0.y * syy;
        let theta = atan2(t0.y, t0.x).rem_euclid(std::f64::consts::PI);
        lines.push(LineElem {
            owner,
            c,
            theta,
            // An error common to all the points (§3.1 σ_sys, but correlated along the boundary)
            // bounds what many points can tell: the angle to (2√3 σ / L)², the offset to σ².
            angle_prec: 1.0
                / (1.0 / along.max(1e-300) + 12.0 * sq(SIGMA_COMMON) / sq((s.hi - s.lo).len().max(1.0))),
            offset_prec: 1.0 / (1.0 / s.w + sq(SIGMA_COMMON)),
            lo: s.lo,
            hi: s.hi,
            var: s.wv / s.w,
        });
    }
    let mut circles: Vec<CircleElem> = Vec::new();
    for (owner, (s, h, c, r)) in circle_sums {
        if s.count < MIN_POINTS || s.w <= 0.0 {
            continue;
        }
        circles.push(CircleElem { owner, c, r, h: capped(h), lo: s.lo, hi: s.hi, var: s.wv / s.w });
    }
    stats.lines = lines.len() as u64;
    stats.arcs = circles.len() as u64;

    // 2. Orientations (mod π/2: parallel and orthogonal lines share a class), with the axes.
    let new_theta = orientations(&lines, g, &mut stats);
    // 3. Collinearity among lines of one direction.
    let new_offset = offsets(&lines, &new_theta, g, &mut stats);
    // 4. Circles: common centers, then equal radii.
    let new_circles = circles_solved(&circles, g, &mut stats);

    // 5. Apply.
    for (i, e) in lines.iter().enumerate() {
        let Some(theta) = new_theta[i] else { continue };
        let (s, co) = sin_cos(theta);
        let dir = P::new(co, s);
        let n = P::new(-dir.y, dir.x);
        let c = match new_offset[i] {
            Some(rho) => e.c + n * (rho - n.dot(e.c)),
            None => e.c,
        };
        match e.owner {
            Owner::Free(run, item, k) => {
                if let Some(Item::Span(span)) = plans[run].as_mut().map(|p| &mut p.items[item])
                    && let Model::Line(l) = &mut span.pieces[k].model
                {
                    let d = if dir.dot(l.dir) < 0.0 { -dir } else { dir };
                    l.dir = d;
                    l.centroid = c;
                    mark(span, k);
                }
            }
            Owner::Guide(m) => {
                if let Shape::Line { t, .. } = models[m].shape {
                    let d = if dir.dot(t) < 0.0 { -dir } else { dir };
                    models[m].shape = Shape::Line { c, t: d };
                }
            }
        }
    }
    for (e, solved) in circles.iter().zip(new_circles) {
        let Some((c, r)) = solved else { continue };
        match e.owner {
            Owner::Free(run, item, k) => {
                if let Some(Item::Span(span)) = plans[run].as_mut().map(|p| &mut p.items[item])
                    && let Model::Arc(a) = &mut span.pieces[k].model
                {
                    a.center = c;
                    a.r = r;
                    mark(span, k);
                }
            }
            Owner::Guide(m) => models[m].shape = Shape::Circle { c, r },
        }
    }
    stats
}

/// The direction angle of every line in a class of orientations (§11.1: parallel, orthogonal,
/// axes), `None` for a line left alone. Lines of one class and one direction get the same bits.
fn orientations(lines: &[LineElem], g: f64, stats: &mut RelationStats) -> Vec<Option<f64>> {
    let value: Vec<f64> = lines.iter().map(|e| e.theta.rem_euclid(QUARTER)).collect();
    let prec: Vec<f64> = lines.iter().map(|e| e.angle_prec).collect();
    let boxes: Vec<(P, P, f64)> = lines.iter().map(|e| (e.lo, e.hi, e.var)).collect();
    let mut classes = Classes::new(value.clone(), prec.clone(), &boxes, Some(QUARTER));
    let n = lines.len();
    // Candidates: neighbors in orientation, and the axes (0 = horizontal and vertical, π/4).
    let mut pairs = pairs_1d(&value, &prec, &|_| ANGLE_WINDOW, Some(QUARTER));
    let axes = [classes.attractor(0.0), classes.attractor(QUARTER / 2.0)];
    let to_axis = |v: f64, at: f64| (v - at + QUARTER / 2.0).rem_euclid(QUARTER) - QUARTER / 2.0;
    // Reserved at their exact number: the pairs of a large image take tens of MB.
    let near = value
        .iter()
        .map(|&v| [0.0, QUARTER / 2.0].iter().filter(|&&at| to_axis(v, at).abs() <= ANGLE_WINDOW).count());
    pairs.reserve_exact(near.sum());
    for (i, &v) in value.iter().enumerate() {
        for (&a, at) in axes.iter().zip([0.0, QUARTER / 2.0]) {
            let d = to_axis(v, at);
            if d.abs() <= ANGLE_WINDOW {
                pairs.push((prec[i] * d * d, i as u32, a as u32));
            }
        }
    }
    let (on_axis, parallel) = classes.greedy(pairs, n, 1.0, g);
    stats.axis += on_axis;
    stats.parallel += parallel;
    (0..n)
        .map(|i| {
            let (_, mean) = classes.solved(i)?;
            // The class value plus the quarter turns between this line's direction and its value.
            let k = ((lines[i].theta - classes.value[i]) / QUARTER).round().rem_euclid(2.0);
            Some(mean + k * QUARTER)
        })
        .collect()
}

/// The offset (along the normal of the new direction) of every line in a class of collinear
/// lines, `None` for a line left alone.
fn offsets(lines: &[LineElem], theta: &[Option<f64>], g: f64, stats: &mut RelationStats) -> Vec<Option<f64>> {
    let n = lines.len();
    let mut out = vec![None; n];
    // Groups of exactly one direction (mod π).
    let mut groups: std::collections::BTreeMap<u64, Vec<usize>> = std::collections::BTreeMap::new();
    for (i, t) in theta.iter().enumerate() {
        if let Some(t) = t {
            groups.entry(t.rem_euclid(std::f64::consts::PI).to_bits()).or_default().push(i);
        }
    }
    for (bits, members) in groups {
        if members.len() < 2 {
            continue;
        }
        let t = f64::from_bits(bits);
        let (s, c) = sin_cos(t);
        let normal = P::new(-s, c);
        let value: Vec<f64> = members.iter().map(|&i| normal.dot(lines[i].c)).collect();
        let prec: Vec<f64> = members.iter().map(|&i| lines[i].offset_prec).collect();
        let boxes: Vec<(P, P, f64)> =
            members.iter().map(|&i| (lines[i].lo, lines[i].hi, lines[i].var)).collect();
        let mut classes = Classes::new(value.clone(), prec.clone(), &boxes, None);
        let pairs = pairs_1d(&value, &prec, &|_| OFFSET_WINDOW, None);
        let (_, merged) = classes.greedy(pairs, n, 1.0, g);
        stats.collinear += merged;
        for (k, &i) in members.iter().enumerate() {
            out[i] = classes.solved(k).map(|x| x.1);
        }
    }
    out
}

/// Center and radius of every circle in a class of concentric circles or of equal radii, `None`
/// for a circle left alone.
/// Stage I on whole circles (isolated shapes drawn as one circle): `(center, radius, points,
/// variances)` of each; the center and radius of those that join a class of concentric circles
/// or of equal radii.
pub(crate) fn whole_circles(
    circles: &[(P, f64, &[P], &[f64])],
    g: f64,
    stats: &mut RelationStats,
) -> Vec<Option<(P, f64)>> {
    if g <= 0.0 {
        return vec![None; circles.len()];
    }
    let kappa = super::criterion::kappa_asymptotic(&super::criterion::SMOOTHING_RHO);
    let elems: Vec<CircleElem> = circles
        .iter()
        .enumerate()
        .map(|(i, &(c, r, pts, var))| {
            let mut s = Sums::default();
            let mut h = [[0.0; 3]; 3];
            for (&p, &v) in pts.iter().zip(var) {
                let w = 1.0 / (kappa * v);
                s.add(p, w, v);
                let u = (p - c).normalized_or_x();
                let jac = [-u.x, -u.y, -1.0];
                for a in 0..3 {
                    for b in 0..3 {
                        h[a][b] += w * jac[a] * jac[b];
                    }
                }
            }
            let var = if s.w > 0.0 { s.wv / s.w } else { 0.01 };
            CircleElem { owner: Owner::Guide(i), c, r, h: capped(h), lo: s.lo, hi: s.hi, var }
        })
        .collect();
    stats.arcs += elems.len() as u64;
    circles_solved(&elems, g, stats)
}

#[allow(clippy::too_many_lines)] // concentric classes, then radius classes
fn circles_solved(circles: &[CircleElem], g: f64, stats: &mut RelationStats) -> Vec<Option<(P, f64)>> {
    let n = circles.len();
    // Schur complements: precision of the center with the radius free, of the radius with the
    // center free.
    let schur_c = |h: &[[f64; 3]; 3]| {
        let k = if h[2][2] > 0.0 { 1.0 / h[2][2] } else { 0.0 };
        [
            [h[0][0] - h[0][2] * h[2][0] * k, h[0][1] - h[0][2] * h[2][1] * k],
            [h[1][0] - h[1][2] * h[2][0] * k, h[1][1] - h[1][2] * h[2][1] * k],
        ]
    };
    let inv2 = |m: [[f64; 2]; 2]| {
        let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
        (det.abs() > 1e-300).then(|| [[m[1][1] / det, -m[0][1] / det], [-m[1][0] / det, m[0][0] / det]])
    };
    let schur_r = |h: &[[f64; 3]; 3]| {
        let cc = [[h[0][0], h[0][1]], [h[1][0], h[1][1]]];
        match inv2(cc) {
            Some(i) => {
                let b = [h[0][2], h[1][2]];
                let ib = [i[0][0] * b[0] + i[0][1] * b[1], i[1][0] * b[0] + i[1][1] * b[1]];
                (h[2][2] - b[0] * ib[0] - b[1] * ib[1]).max(0.0)
            }
            None => 0.0,
        }
    };
    let mut center: Vec<Option<P>> = vec![None; n];
    // Concentric: greedy on 2-D centers, q = 2.
    {
        let s: Vec<[[f64; 2]; 2]> = circles.iter().map(|e| schur_c(&e.h)).collect();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|&a, &b| circles[a].c.x.total_cmp(&circles[b].c.x).then(a.cmp(&b)));
        let mut pairs = Vec::new();
        for (k, &i) in order.iter().enumerate() {
            let mut found = 0;
            for &j in &order[k + 1..] {
                if circles[j].c.x - circles[i].c.x > CENTER_WINDOW || found >= MAX_PARTNERS {
                    break;
                }
                let d = circles[j].c - circles[i].c;
                if d.len() <= CENTER_WINDOW {
                    found += 1;
                    pairs.push((d.len(), i.min(j), i.max(j)));
                }
            }
        }
        pairs.sort_unstable_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
        let mut parent: Vec<usize> = (0..n).collect();
        let mut members: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
        let find = |parent: &mut Vec<usize>, mut i: usize| {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        };
        // Mean center and cost of a set of circles.
        let solve = |set: &[usize]| -> Option<(P, f64)> {
            let (mut a, mut b) = ([[0.0; 2]; 2], [0.0; 2]);
            for &m in set {
                let (sm, c) = (s[m], circles[m].c);
                for r in 0..2 {
                    for q in 0..2 {
                        a[r][q] += sm[r][q];
                    }
                }
                b[0] += sm[0][0] * c.x + sm[0][1] * c.y;
                b[1] += sm[1][0] * c.x + sm[1][1] * c.y;
            }
            let i = inv2(a)?;
            let mean = P::new(i[0][0] * b[0] + i[0][1] * b[1], i[1][0] * b[0] + i[1][1] * b[1]);
            let cost = set
                .iter()
                .map(|&m| {
                    let d = circles[m].c - mean;
                    let sm = s[m];
                    d.x * (sm[0][0] * d.x + sm[0][1] * d.y) + d.y * (sm[1][0] * d.x + sm[1][1] * d.y)
                })
                .sum();
            Some((mean, cost))
        };
        let choice = 2.0 * ln(n as f64 + 1.0);
        for (_, i, j) in pairs {
            let (a, b) = (find(&mut parent, i), find(&mut parent, j));
            if a == b {
                continue;
            }
            let cost = |set: &[usize]| if set.len() < 2 { Some(0.0) } else { solve(set).map(|x| x.1) };
            let mut both = members[a].clone();
            both.extend_from_slice(&members[b]);
            let (Some(ca), Some(cb), Some(cab)) = (cost(&members[a]), cost(&members[b]), cost(&both)) else {
                continue;
            };
            let all: Vec<&CircleElem> = both.iter().map(|&m| &circles[m]).collect();
            let lo =
                all.iter().fold(P::new(f64::MAX, f64::MAX), |l, e| P::new(l.x.min(e.lo.x), l.y.min(e.lo.y)));
            let hi =
                all.iter().fold(P::new(f64::MIN, f64::MIN), |h, e| P::new(h.x.max(e.hi.x), h.y.max(e.hi.y)));
            let var = all.iter().map(|e| e.var).sum::<f64>() / all.len() as f64;
            let lam = lambda(g, (hi - lo).len(), var.max(1e-6).sqrt());
            if cab - ca - cb + choice < lam * 2.0 {
                stats.concentric += 1;
                parent[b] = a;
                members[a] = both;
                members[b].clear();
            }
        }
        for (i, slot) in center.iter_mut().enumerate() {
            let a = find(&mut parent, i);
            if members[a].len() >= 2 {
                *slot = solve(&members[a]).map(|x| x.0);
            }
        }
    }
    // The radius of each circle once its center is settled: r = r̂ − H_rr⁻¹ H_rc δc.
    let follow = |i: usize, c: P| {
        let e = &circles[i];
        let d = c - e.c;
        let k = if e.h[2][2] > 0.0 { 1.0 / e.h[2][2] } else { 0.0 };
        e.r - k * (e.h[2][0] * d.x + e.h[2][1] * d.y)
    };
    let radius: Vec<f64> = (0..n).map(|i| center[i].map_or(circles[i].r, |c| follow(i, c))).collect();
    // Equal radii: a radius class per relative window (log of the radius), q = 1. The precision of
    // the radius is conditional on the center: fixed for a concentric circle, free otherwise.
    let value: Vec<f64> = radius.iter().map(|r| ln(r.max(1e-9))).collect();
    let prec: Vec<f64> = (0..n)
        .map(|i| {
            let h = &circles[i].h;
            (if center[i].is_some() { h[2][2] } else { schur_r(h) }) * sq(radius[i])
        })
        .collect();
    let boxes: Vec<(P, P, f64)> = circles.iter().map(|e| (e.lo, e.hi, e.var)).collect();
    let mut classes = Classes::new(value.clone(), prec.clone(), &boxes, None);
    let pairs = pairs_1d(&value, &prec, &|_| RADIUS_WINDOW, None);
    let (_, merged) = classes.greedy(pairs, n, 1.0, g);
    stats.radius += merged;
    (0..n)
        .map(|i| {
            let e = &circles[i];
            let r_new = classes.solved(i).map(|x| crate::num::math::exp(x.1));
            match (center[i], r_new) {
                (None, None) => None,
                (Some(c), Some(r)) => Some((c, r)),
                (Some(c), None) => Some((c, radius[i])),
                (None, Some(r)) => {
                    // The center follows the radius: δc = −H_cc⁻¹ H_cr δr.
                    let dr = r - e.r;
                    let cc = [[e.h[0][0], e.h[0][1]], [e.h[1][0], e.h[1][1]]];
                    let shift = inv2(cc).map_or(P::default(), |i| {
                        P::new(
                            -(i[0][0] * e.h[0][2] + i[0][1] * e.h[1][2]) * dr,
                            -(i[1][0] * e.h[0][2] + i[1][1] * e.h[1][2]) * dr,
                        )
                    });
                    Some((e.c + shift, r))
                }
            }
        })
        .collect()
}
