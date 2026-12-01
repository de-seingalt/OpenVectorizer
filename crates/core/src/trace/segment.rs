//! Optimal segmentation of one span of a boundary (docs/ALGORITHME.md §10.1): dynamic
//! programming over candidate break points, each piece a line, a circular arc, a cubic Bézier or
//! a raster guide ("on guide", §10.2), under the single criterion of §3:
//!
//! `E = Σ_k [ J_eff,k + λ·c(m_k) + λ·π(m_k) ] + Σ_b [ λ_b + λ·δ_coin(b) ]`
//!
//! with the dead-zone loss `J_eff = (1/κ_c) Σ (|d| − τ)₊²/v` at the least-squares parameters.
//! Lines and arcs cost O(1) per span from block moments (R6, R11); the dead-zone cost is then
//! exact only where it can change the optimum, between the Jensen bounds of M6 (or, for
//! comparison, for the two best models of the inflated-variance sort of §10.1).

use super::attach::{Attached, GuideModel};
use super::criterion::{
    DOF_ARC, DOF_BEZIER, DOF_ELLIPSE, DOF_LINE, PRIOR_ARC, PRIOR_BEZIER, PRIOR_ELLIPSE, PRIOR_LINE,
    dead_zone, jensen_lower, kappa_finite,
};
use super::memo::{KIND_ARC, KIND_BEZIER, KIND_ELLIPSE, KIND_LINE, KIND_ROBUST, SpanCosts};
use super::moments::{CircleFit, EllipseFit, LineFit, Moments};
use crate::fit::{P, bezier, chord_params, generate, reparametrize};
use crate::num::sq;

/// Points between two regular break candidates (§10.1: one node every 16 points at most).
pub(crate) const NODE_STEP: usize = 8;
/// Longest span of a line, an arc or a guide (points, §10.1 W).
const MAX_SPAN: usize = 400;
/// Longest Bézier (node intervals and points): its cost is O(n).
const MAX_BEZIER_NODES: usize = 8;
const MAX_BEZIER_POINTS: usize = 96;
/// Fewest points of a free arc (a small rounding between two lines).
const MIN_ARC_POINTS: usize = 4;
/// A free arc must turn at least this much (radians, §6.4: conditioning).
const MIN_ARC_TURN: f64 = 0.436;
/// Points on each side for the data tangent at a node.
const TANGENT_REACH: usize = 3;
/// Fewest points of a free ellipse.
const MIN_ELLIPSE_POINTS: usize = 12;
/// A free ellipse only where the span turns this much (radians, §10.1: 120°).
const MIN_ELLIPSE_TURN: f64 = 2.094;
/// Smallest minor half-axis (px) of a free ellipse, smallest ratio of its axes (a flatter one
/// is a line with rounded ends, and the Sampson distance fails on it), and largest major half-axis
/// in span lengths.
const MIN_ELLIPSE_AXIS: f64 = 2.0;
const MIN_ELLIPSE_RATIO: f64 = 0.2;
const MAX_ELLIPSE_SIZE: f64 = 2.0;
/// A robust refit is tried when the dead zone hides more than this share of the least-squares
/// residual (the drift of §3.5).
const HIDDEN: f64 = 0.5;
/// Weight of a point left out of a robust refit (§3.5 η): keeps the solution unique.
const ETA: f64 = 1e-3;
/// Reweighting passes of a robust refit (§10.1: at most 3).
const ROBUST_PASSES: usize = 3;
/// Most bridged series on one piece (§10.1).
const MAX_SERIES: usize = 2;
/// Risk α of the Šidák-corrected deviation (§3.4).
const SIDAK_ALPHA: f64 = 1e-2;

/// A forced guide wins over every free model on its points.
const FORCED_BONUS: f64 = 10.0;

/// Settings of the criterion for one boundary.
#[allow(clippy::struct_excessive_bools)] // independent switches of the variants under measurement
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    pub lambda: f64,
    /// Extra description cost of a geometric primitive (line, arc, ellipse, guide) where the
    /// image is busy (§12.2 point 3, M10), in χ² units.
    pub busy: f64,
    pub tau: f64,
    /// Correlation of neighbouring points, from lag 0.
    pub rho: Vec<f64>,
    pub kappa: f64,
    pub finite_kappa: bool,
    pub jensen: bool,
    /// Lines and arcs turned off by the user, by key: (is a line, key).
    pub bans: Vec<(bool, P)>,
    /// Longest share of a piece that bridged details may cover (§3.5: β = 10 % × Scale); 0 = no
    /// bridging.
    pub beta: f64,
    /// Refit lines and arcs robustly when least squares drift onto a detail (§3.5).
    pub robust: bool,
    /// Stage H by parametrization (§10.5): ends pinned, junctions and corners moved.
    pub joint: bool,
    /// Free elliptic arcs in the segmentation (§10.1).
    pub ellipses: bool,
    /// Sampson distance to a free ellipse (M9) instead of Eberly's exact one.
    pub sampson: bool,
    /// Béziers refined by squared distance minimization before they are split (§10.4).
    pub sdm: bool,
}

/// A model of a piece.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Model {
    Line(LineFit),
    Arc(CircleFit),
    /// A free elliptic arc (§10.1).
    Ellipse(EllipseFit),
    Bezier,
    /// Index in the span's attached guides.
    Guide(usize),
}

/// A piece of the segmentation: points `from..=to` of the span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Piece {
    pub from: usize,
    pub to: usize,
    pub model: Model,
}

/// Counters of the dynamic programming.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Counters {
    pub spans: u64,
    pub exact: u64,
    /// Exact costs found in the memo of the session (R7).
    pub memo_hits: u64,
}

/// One span to segment: boundary points (smoothed) with their variance, fixed end tangents
/// (`t1` forward at the start, `t2` backward at the end, as in `fit`), status and guides.
#[derive(Debug)]
pub(crate) struct Span<'a> {
    pub pts: &'a [P],
    pub var: &'a [f64],
    pub t1: Option<P>,
    pub t2: Option<P>,
    /// A posterization edge: Béziers only (§9.3).
    pub poster: bool,
    pub guides: &'a [Attached],
    /// Extra candidate breaks (ends of straight parts).
    pub breaks: &'a [usize],
    pub models: &'a [GuideModel],
}

#[derive(Clone, Copy)]
struct Candidate {
    from: usize,
    model: Model,
    /// Lower bound and, when known, exact total cost.
    lower: f64,
    exact: Option<f64>,
    /// Cost before the dead-zone term (F[i] + penalties) and the inflation factor.
    base: f64,
    kappa: f64,
    /// The exact cost is that of least squares that drift: a robust refit is due if it wins.
    pending: bool,
}

impl Span<'_> {
    /// Data tangent at point k, forward.
    fn tangent(&self, k: usize) -> P {
        let n = self.pts.len();
        if k == 0
            && let Some(t) = self.t1
        {
            return t;
        }
        if k == n - 1
            && let Some(t) = self.t2
        {
            return -t;
        }
        let (a, b) = (k.saturating_sub(TANGENT_REACH), (k + TANGENT_REACH).min(n - 1));
        (self.pts[b] - self.pts[a]).normalized_or_x()
    }

    /// Signed distance of point k to a line, an arc or a guide (0 for a Bézier).
    pub fn distance(&self, model: &Model, k: usize) -> f64 {
        let p = self.pts[k];
        match model {
            Model::Line(l) => (p - l.centroid).dot(P::new(-l.dir.y, l.dir.x)),
            Model::Arc(c) => (p - c.center).len() - c.r,
            Model::Ellipse(e) => e.distance(p),
            Model::Guide(g) => self.models[self.guides[*g].model].distance(p),
            Model::Bezier => 0.0,
        }
    }

    /// Exact dead-zone cost Σ (|d| − τ)₊²/v of a line or an arc over `i..=j`.
    pub fn dead_zone(&self, model: &Model, i: usize, j: usize, tau: f64) -> f64 {
        (i..=j).map(|k| dead_zone(self.distance(model, k), tau, self.var[k])).sum()
    }

    /// A line or an arc over `i..=j` fitted with weights `w` (same kind as `model`).
    fn refit(&self, model: &Model, i: usize, j: usize, w: &dyn Fn(usize) -> f64) -> Option<Model> {
        let mut m = Moments::new(self.pts[i]);
        for (k, &p) in self.pts.iter().enumerate().take(j + 1).skip(i) {
            m.add(p, w(k));
        }
        match model {
            Model::Line(_) => m.line().map(Model::Line),
            Model::Arc(_) => m.pratt().map(Model::Arc),
            _ => None,
        }
    }

    /// Σ min(d²/v, z²): the truncated loss without the dead zone, which fixes the parameters of a
    /// robust refit (§3.5: the dead zone evaluates a model, it does not fix its parameters).
    fn truncated(&self, model: &Model, i: usize, j: usize, z2: f64) -> f64 {
        (i..=j).map(|k| (sq(self.distance(model, k)) / self.var[k]).min(z2)).sum()
    }

    /// The robust refit of a line or an arc over `i..=j` (§3.5, §10.1): reweighted least squares
    /// under the truncated loss, from the least-squares fit and from the fits of each half (a piece
    /// that ends on a detail: least squares tilt onto it, where the dead zone would hide it). The
    /// best of them under the truncated loss, if it is better than least squares.
    fn robust(&self, model: &Model, i: usize, j: usize, z2: f64) -> Option<Model> {
        let mid = usize::midpoint(i, j);
        let unit = |k: usize| 1.0 / self.var[k];
        let starts = [Some(*model), self.refit(model, i, mid, &unit), self.refit(model, mid, j, &unit)];
        let ols = self.truncated(model, i, j, z2);
        let mut best: Option<(f64, Model)> = None;
        for start in starts.into_iter().flatten() {
            let mut m = start;
            for _ in 0..ROBUST_PASSES {
                let w = |k: usize| {
                    let v = self.var[k];
                    if sq(self.distance(&m, k)) / v <= z2 { 1.0 / v } else { ETA / v }
                };
                match self.refit(&m, i, j, &w) {
                    Some(next) => m = next,
                    None => break,
                }
            }
            let t = self.truncated(&m, i, j, z2);
            if t < ols && best.is_none_or(|(b, _)| t < b) {
                best = Some((t, m));
            }
        }
        best.map(|(_, m)| m)
    }

    /// Exact cost (without the penalties) of a model over `i..=j` (§3.5, §10.1): the dead-zone
    /// loss over `κ` at least-squares parameters, with at most [`MAX_SERIES`] small details bridged
    /// (each series costs two breaks `λ_b`). Where least squares fail and the dead zone hides most
    /// of it (a line that ends on a detail tilts onto it), the line or arc must be refitted
    /// robustly and costed at those parameters: done if `robust`, else only flagged (the dynamic
    /// programming does it if the piece wins). Returns the cost, the model (its parameters may
    /// change) and the flag.
    #[allow(clippy::too_many_arguments)]
    pub fn exact(
        &self,
        model: &Model,
        i: usize,
        j: usize,
        s: &Settings,
        kappa: f64,
        lambda_b: f64,
        robust: bool,
    ) -> (f64, Model, bool) {
        let n = j - i + 1;
        let z = crate::detect::z_sidak(n as f64 / kappa, SIDAK_ALPHA);
        let z2 = z * z;
        let (cost, fails, hidden) = self.evaluate(model, i, j, s, (kappa, lambda_b, z2));
        let drift =
            s.robust && matches!(model, Model::Line(_) | Model::Arc(_)) && s.tau > 0.0 && fails && hidden;
        if !drift {
            return (cost, *model, false);
        }
        if !robust {
            return (cost, *model, true);
        }
        match self.robust(model, i, j, z2) {
            Some(m) => (self.evaluate(&m, i, j, s, (kappa, lambda_b, z2)).0, m, false),
            None => (cost, *model, false),
        }
    }

    /// The cost of [`Span::exact`] at the model's parameters, whether least squares fail (a point
    /// beyond `z` standard deviations) and whether the dead zone hides most of their residual.
    fn evaluate(
        &self,
        model: &Model,
        i: usize,
        j: usize,
        s: &Settings,
        (kappa, lambda_b, z2): (f64, f64, f64),
    ) -> (f64, bool, bool) {
        let tau = s.tau;
        let (mut full, mut bridged, mut ols, mut fails) = (0.0, 0.0, 0.0, false);
        // Series of points beyond the tolerance: (first, last, area, length).
        let mut series: Vec<(usize, usize, f64, f64)> = Vec::new();
        for k in i..=j {
            let (d, v) = (self.distance(model, k), self.var[k]);
            let dz = dead_zone(d, tau, v);
            full += dz;
            bridged += dz.min(z2);
            ols += sq(d) / v;
            fails |= sq(d) > z2 * v;
            if dz > z2 && s.beta > 0.0 {
                let step = if k > i { (self.pts[k] - self.pts[k - 1]).len() } else { 0.0 };
                match series.last_mut() {
                    Some(last) if last.1 + 1 == k => {
                        last.1 = k;
                        last.2 += d.abs() * step;
                        last.3 += step;
                    }
                    _ => series.push((k, k, 0.0, 0.0)),
                }
            }
        }
        let mut cost = full / kappa;
        if !series.is_empty() && series.len() <= MAX_SERIES {
            let length: f64 = (i + 1..=j).map(|k| (self.pts[k] - self.pts[k - 1]).len()).sum();
            let covered: f64 = series.iter().map(|x| x.3).sum();
            let small = series.iter().all(|x| x.2 <= sq(2.0 * tau));
            if small && covered <= s.beta * length {
                cost = cost.min(bridged / kappa + 2.0 * lambda_b * series.len() as f64);
            }
        }
        (cost, fails, full < HIDDEN * ols)
    }

    /// Area (px²) that the pieces leave on the wrong side within the perception scale: the
    /// tolerated deviations beyond twice the points' own standard deviation, for the colour
    /// budget of §3.5.
    pub fn tolerated_area(&self, pieces: &[Piece], tau: f64) -> f64 {
        let mut area = 0.0;
        for p in pieces {
            for k in p.from..=p.to {
                let d = self.distance(&p.model, k).abs();
                if d <= tau {
                    area += (d - 2.0 * self.var[k].sqrt()).max(0.0);
                }
            }
        }
        area
    }

    /// Bézier over `i..=j` with the data tangents at its ends (linear Schneider fit, one Newton
    /// reparametrization): (Σ w d², Σ dead zone).
    fn bezier(&self, i: usize, j: usize, tau: f64) -> (f64, f64) {
        let pts = &self.pts[i..=j];
        if pts.len() <= 2 {
            return (0.0, 0.0);
        }
        let (t1, t2) = (self.tangent(i), -self.tangent(j));
        let u = chord_params(pts);
        let b = generate(pts, &u, t1, t2);
        let u = reparametrize(pts, &u, &b);
        let (mut ols, mut dz) = (0.0, 0.0);
        for (k, (&p, &t)) in pts.iter().zip(&u).enumerate() {
            let d = (bezier(&b, t) - p).len();
            let v = self.var[i + k];
            ols += d * d / v;
            dz += dead_zone(d, tau, v);
        }
        (ols, dz)
    }

    /// Whether a line or an arc over `i..=j` passes by an edit that turned off a line (or an arc)
    /// there (§7.3: the edit's key on the drawing of the guide, or near its key).
    fn banned(&self, model: &Model, i: usize, j: usize, bans: &[(bool, P)]) -> bool {
        let Some((line, key)) = key_of(model, self.pts[i], self.pts[j], self.pts[usize::midpoint(i, j)])
        else {
            return false;
        };
        let near = |b: P| match model {
            Model::Line(l) => {
                let proj = |p: P| l.centroid + l.dir * (p - l.centroid).dot(l.dir);
                crate::fit::dist_to_segment(b, proj(self.pts[i]), proj(self.pts[j]))
                    <= crate::guide::PATH_REACH
            }
            Model::Arc(c) => {
                ((b - c.center).len() - c.r).abs() <= crate::guide::PATH_REACH
                    && (i..=j).any(|k| (self.pts[k] - b).len() <= 1.0 + crate::guide::PATH_REACH)
            }
            _ => false,
        };
        bans.iter().any(|&(l, b)| l == line && ((b - key).len() <= crate::guide::GUIDE_REACH || near(b)))
    }

    /// Unit tangent of a model at point k, in the direction of travel `travel`.
    fn model_tangent(&self, model: &Model, k: usize, travel: P) -> Option<P> {
        let t = match model {
            Model::Line(l) => l.dir,
            Model::Arc(c) => {
                let u = (self.pts[k] - c.center).normalized_or_x();
                P::new(-u.y, u.x)
            }
            Model::Ellipse(e) => {
                let p = self.pts[k];
                let (_, _, n) = crate::detect::fit::ellipse_foot(&e.ellipse, (p.x, p.y));
                P::new(-n.1, n.0)
            }
            Model::Guide(g) => self.models[self.guides[*g].model].tangent(self.pts[k]),
            Model::Bezier => return None,
        };
        Some(if t.dot(travel) < 0.0 { -t } else { t })
    }
}

/// Key of a line or an arc in the editor (middle of the piece on the model).
pub(crate) fn key_of(model: &Model, a: P, b: P, mid: P) -> Option<(bool, P)> {
    match model {
        Model::Line(l) => {
            let proj = |p: P| l.centroid + l.dir * (p - l.centroid).dot(l.dir);
            Some((true, (proj(a) + proj(b)) * 0.5))
        }
        Model::Arc(c) => Some((false, c.center + (mid - c.center).normalized_or_x() * c.r)),
        _ => None,
    }
}

/// A cost from the memo, or computed and kept.
fn recall(
    memo: &mut SpanCosts,
    key: (u32, u32, u8),
    counters: &mut Counters,
    compute: impl FnOnce() -> super::memo::Entry,
) -> super::memo::Entry {
    if let Some(e) = memo.entries.get(&key) {
        counters.memo_hits += 1;
        return *e;
    }
    counters.exact += 1;
    let e = compute();
    memo.entries.insert(key, e);
    e
}

/// Kind of a line, an arc or an ellipse in the memo.
fn kind(model: &Model) -> u8 {
    match model {
        Model::Line(_) => KIND_LINE,
        Model::Arc(_) => KIND_ARC,
        Model::Ellipse(_) => KIND_ELLIPSE,
        _ => KIND_BEZIER,
    }
}

/// Smallest jump of the turn (radians over [`TANGENT_REACH`] points) that makes a node.
const CURVATURE_JUMP: f64 = 0.04;

/// The candidate break points of a span: its ends, every [`NODE_STEP`] points, where the
/// curvature jumps (a line meeting an arc, a corner), and the ends of the guides offered on it.
fn nodes(span: &Span) -> Vec<usize> {
    let n = span.pts.len();
    let step = if n < 3 * NODE_STEP { (NODE_STEP / 2).max(2) } else { NODE_STEP };
    let mut out: Vec<usize> = (0..n).step_by(step).collect();
    out.push(n - 1);
    let r = TANGENT_REACH;
    if n > 4 * r {
        let pts = span.pts;
        let turn: Vec<f64> = (0..n)
            .map(|k| {
                if k < r || k + r >= n {
                    return 0.0;
                }
                let (a, b) =
                    ((pts[k] - pts[k - r]).normalized_or_x(), (pts[k + r] - pts[k]).normalized_or_x());
                a.x * b.y - a.y * b.x
            })
            .collect();
        let jump: Vec<f64> = (0..n)
            .map(|k| if k < 2 * r || k + 2 * r >= n { 0.0 } else { (turn[k + r] - turn[k - r]).abs() })
            .collect();
        for k in 2 * r..n - 2 * r {
            // A local maximum; on a plateau, its first point.
            let local = (k - r..k).all(|q| jump[q] < jump[k]) && (k + 1..=k + r).all(|q| jump[q] <= jump[k]);
            if jump[k] >= CURVATURE_JUMP && local {
                out.push(k);
            }
        }
    }
    for g in span.guides {
        out.push(g.from);
        out.push(g.to);
    }
    out.extend(span.breaks.iter().copied().filter(|&k| k < n));
    out.sort_unstable();
    out.dedup();
    // A node right next to another one only adds a 1-point piece.
    let mut kept: Vec<usize> = Vec::with_capacity(out.len());
    for k in out {
        if kept.last().is_some_and(|&l| k - l < 2) && k != n - 1 {
            continue;
        }
        if k == n - 1 && kept.last().is_some_and(|&l| k - l < 2 && l != 0) {
            kept.pop();
        }
        kept.push(k);
    }
    kept
}

/// Segment `span`: the pieces of least total cost.
#[allow(clippy::too_many_lines)]
pub(crate) fn segment(
    span: &Span,
    s: &Settings,
    counters: &mut Counters,
    memo: &mut SpanCosts,
) -> Vec<Piece> {
    let n = span.pts.len();
    if n <= 2 {
        return vec![Piece { from: 0, to: n.saturating_sub(1), model: Model::Bezier }];
    }
    let nodes = nodes(span);
    let m = nodes.len();
    let lambda = s.lambda;
    let lambda_b = super::criterion::break_cost(m.saturating_sub(2));
    let weights: Vec<f64> = span.var.iter().map(|v| 1.0 / v).collect();
    let mean_var = span.var.iter().sum::<f64>() / n as f64;
    // A turn under 3 standard deviations of the data tangent is smooth (§10.3).
    let reach = TANGENT_REACH as f64;
    let turn_limit = (3.0 * (s.kappa * mean_var / (2.0 * reach * reach)).sqrt()).max(0.05);
    let cos_limit = crate::num::math::cos(turn_limit);
    let tangents: Vec<P> = (0..n).map(|k| span.tangent(k)).collect();
    // Path length from the start, for the turn of an arc, and turn of the path from the start.
    let mut along = vec![0.0; n];
    let mut turning = vec![0.0; n];
    for k in 1..n {
        along[k] = along[k - 1] + (span.pts[k] - span.pts[k - 1]).len();
        if k + 1 < n {
            let (a, b) = (span.pts[k] - span.pts[k - 1], span.pts[k + 1] - span.pts[k]);
            turning[k + 1] = turning[k] + crate::num::math::atan2(a.x * b.y - a.y * b.x, a.dot(b));
        }
    }
    // Block moments between consecutive nodes (R6).
    let blocks: Vec<Moments> = nodes
        .windows(2)
        .map(|w| {
            let mut b = Moments::new(span.pts[w[0]]);
            for k in w[0]..w[1] {
                b.add(span.pts[k], weights[k]);
            }
            b
        })
        .collect();
    let mut best = vec![f64::INFINITY; m];
    let mut back: Vec<Option<(usize, Model)>> = vec![None; m];
    best[0] = 0.0;
    let mut cands: Vec<Candidate> = Vec::new();
    for jn in 1..m {
        let j = nodes[jn];
        cands.clear();
        let mut acc = Moments::new(span.pts[j]);
        acc.add(span.pts[j], weights[j]);
        for i_n in (0..jn).rev() {
            let i = nodes[i_n];
            acc.merge(&blocks[i_n]);
            let count = j - i + 1;
            if count > MAX_SPAN {
                break;
            }
            if !best[i_n].is_finite() {
                continue;
            }
            counters.spans += 1;
            let kappa = if s.finite_kappa { kappa_finite(&s.rho, count) } else { s.kappa };
            let base = best[i_n] + if i_n > 0 { lambda_b } else { 0.0 };
            let travel = (span.pts[j] - span.pts[i]).normalized_or_x();
            // Half a corner at each end whose tangent differs from the data's (§3.3 δ_coin).
            let corners = |model: &Model| {
                let mut c = 0.0;
                for (k, t) in [(i, tangents[i]), (j, tangents[j])] {
                    if let Some(mt) = span.model_tangent(model, k, travel)
                        && mt.dot(t) < cos_limit
                    {
                        c += 0.5;
                    }
                }
                c * lambda
            };
            let banned = |model: &Model| !s.bans.is_empty() && span.banned(model, i, j, &s.bans);
            let w = acc.weight();
            if !span.poster {
                if let Some(line) = acc.line() {
                    let model = Model::Line(line);
                    if !banned(&model) {
                        let base = base + lambda * (DOF_LINE + PRIOR_LINE) + corners(&model) + s.busy;
                        cands.push(Candidate {
                            from: i_n,
                            model,
                            lower: base + jensen_lower(line.cost, w, s.tau) / kappa,
                            exact: (s.tau == 0.0).then_some(base + line.cost / kappa),
                            base,
                            kappa,
                            pending: false,
                        });
                    }
                }
                // An ellipse cannot beat a circle that already fits within its extra penalty.
                let mut circle_fits = false;
                if count >= MIN_ARC_POINTS
                    && let Some(circle) = acc.pratt()
                    && (along[j] - along[i]) / circle.r >= MIN_ARC_TURN
                {
                    let model = Model::Arc(circle);
                    if !banned(&model) {
                        circle_fits = circle.cost / kappa
                            < lambda * (DOF_ELLIPSE + PRIOR_ELLIPSE - DOF_ARC - PRIOR_ARC);
                        let base = base + lambda * (DOF_ARC + PRIOR_ARC) + corners(&model) + s.busy;
                        cands.push(Candidate {
                            from: i_n,
                            model,
                            lower: base + jensen_lower(circle.cost, w, s.tau) / kappa,
                            exact: (s.tau == 0.0).then_some(base + circle.cost / kappa),
                            base,
                            kappa,
                            pending: false,
                        });
                    }
                }
                // A free ellipse where the span turns enough to fix one (§10.1: 120°).
                if s.ellipses
                    && !circle_fits
                    && count >= MIN_ELLIPSE_POINTS
                    && (turning[j] - turning[i]).abs() >= MIN_ELLIPSE_TURN
                    && let Some(fit) = acc.ellipse()
                    && fit.ellipse.b > MIN_ELLIPSE_AXIS
                    && fit.ellipse.b >= MIN_ELLIPSE_RATIO * fit.ellipse.a
                    && fit.ellipse.a < MAX_ELLIPSE_SIZE * (along[j] - along[i])
                {
                    let model = Model::Ellipse(EllipseFit { sampson: s.sampson, ..fit });
                    let base = base + lambda * (DOF_ELLIPSE + PRIOR_ELLIPSE) + corners(&model) + s.busy;
                    cands.push(Candidate {
                        from: i_n,
                        model,
                        lower: base + jensen_lower(fit.cost, w, s.tau) / kappa,
                        exact: None,
                        base,
                        kappa,
                        pending: false,
                    });
                }
                for (g, a) in span.guides.iter().enumerate() {
                    if a.from <= i && j <= a.to {
                        let model = Model::Guide(g);
                        let mut cost = base + a.cost(i, j, kappa, lambda) + corners(&model) + s.busy;
                        if a.forced {
                            cost -= FORCED_BONUS * count as f64;
                        }
                        cands.push(Candidate {
                            from: i_n,
                            model,
                            lower: cost,
                            exact: Some(cost),
                            base,
                            kappa,
                            pending: false,
                        });
                    }
                }
            }
            if jn - i_n <= MAX_BEZIER_NODES && count <= MAX_BEZIER_POINTS {
                let key = (i_n as u32, jn as u32, KIND_BEZIER);
                let dz = if let Some(e) = memo.entries.get(&key) {
                    counters.memo_hits += 1;
                    e.0
                } else {
                    counters.exact += 1;
                    let dz = span.bezier(i, j, s.tau).1;
                    memo.entries.insert(key, (dz, Model::Bezier, false));
                    dz
                };
                let cost = base + lambda * (DOF_BEZIER + PRIOR_BEZIER) + dz / kappa;
                cands.push(Candidate {
                    from: i_n,
                    model: Model::Bezier,
                    lower: cost,
                    exact: Some(cost),
                    base,
                    kappa,
                    pending: false,
                });
            }
        }
        // Choose: the exact optimum between the Jensen bounds, or the two best of the sort.
        let mut chosen: Option<(f64, usize)> = None;
        let consider = |cost: f64, k: usize, chosen: &mut Option<(f64, usize)>| {
            if chosen.is_none_or(|(b, _)| cost < b) {
                *chosen = Some((cost, k));
            }
        };
        if s.jensen {
            let mut order: Vec<usize> = (0..cands.len()).collect();
            order.sort_by(|&a, &b| cands[a].lower.total_cmp(&cands[b].lower).then(a.cmp(&b)));
            loop {
                chosen = None;
                for &k in &order {
                    let c = cands[k];
                    if chosen.is_some_and(|(b, _)| c.lower >= b) {
                        break;
                    }
                    let cost = if let Some(x) = c.exact {
                        x
                    } else {
                        let key = (c.from as u32, jn as u32, kind(&c.model));
                        let (cost, _, pending) = recall(memo, key, counters, || {
                            span.exact(&c.model, nodes[c.from], j, s, c.kappa, lambda_b, false)
                        });
                        cands[k].pending = pending;
                        c.base + cost
                    };
                    cands[k].exact = Some(cost);
                    consider(cost, k, &mut chosen);
                }
                // The winner's least squares drift: refit it robustly, and choose again.
                let Some((_, k)) = chosen.filter(|&(_, k)| cands[k].pending) else { break };
                let c = cands[k];
                let key = (c.from as u32, jn as u32, kind(&c.model) | KIND_ROBUST);
                let (cost, model, _) = recall(memo, key, counters, || {
                    span.exact(&c.model, nodes[c.from], j, s, c.kappa, lambda_b, true)
                });
                cands[k] = Candidate {
                    model,
                    exact: Some(c.base + cost),
                    lower: c.lower.min(c.base + cost),
                    pending: false,
                    ..c
                };
                order.sort_by(|&a, &b| cands[a].lower.total_cmp(&cands[b].lower).then(a.cmp(&b)));
            }
        } else {
            // §10.1: sort by a cost with the variance inflated by (τ/3)², exact cost for the two
            // best models of each span.
            let inflate = mean_var / (mean_var + sq(s.tau / 3.0));
            let mut k = 0;
            while k < cands.len() {
                let from = cands[k].from;
                let mut end = k;
                while end < cands.len() && cands[end].from == from {
                    end += 1;
                }
                let approx = |c: &Candidate| match c.model {
                    Model::Line(l) => c.base + l.cost * inflate / c.kappa,
                    Model::Arc(a) => c.base + a.cost * inflate / c.kappa,
                    _ => c.exact.unwrap_or(f64::INFINITY),
                };
                let mut group: Vec<usize> = (k..end).collect();
                group.sort_by(|&a, &b| approx(&cands[a]).total_cmp(&approx(&cands[b])).then(a.cmp(&b)));
                for &g in group.iter().take(2) {
                    let c = cands[g];
                    let cost = c.exact.unwrap_or_else(|| {
                        counters.exact += 1;
                        let (cost, model, _) =
                            span.exact(&c.model, nodes[c.from], j, s, c.kappa, lambda_b, true);
                        cands[g].model = model;
                        c.base + cost
                    });
                    consider(cost, g, &mut chosen);
                }
                k = end;
            }
        }
        if let Some((cost, k)) = chosen {
            best[jn] = cost;
            back[jn] = Some((cands[k].from, cands[k].model));
        }
    }
    // Back-pointers.
    let mut pieces = Vec::new();
    let mut jn = m - 1;
    while jn > 0 {
        let Some((i_n, model)) = back[jn] else {
            // Unreachable end (should not happen: Béziers reach every node).
            return vec![Piece { from: 0, to: n - 1, model: Model::Bezier }];
        };
        pieces.push(Piece { from: nodes[i_n], to: nodes[jn], model });
        jn = i_n;
    }
    pieces.reverse();
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::math::sin_cos;
    use crate::trace::criterion::{SMOOTHING_RHO, kappa_asymptotic};

    fn settings(lambda: f64, tau: f64, jensen: bool) -> Settings {
        Settings {
            lambda,
            busy: 0.0,
            tau,
            rho: SMOOTHING_RHO.to_vec(),
            kappa: kappa_asymptotic(&SMOOTHING_RHO),
            finite_kappa: true,
            jensen,
            bans: Vec::new(),
            beta: 0.0,
            robust: true,
            joint: true,
            ellipses: true,
            sampson: true,
            sdm: true,
        }
    }

    fn run(pts: &[P], s: &Settings) -> (Vec<Piece>, Counters) {
        let var = vec![0.02 * 0.02; pts.len()];
        let span =
            Span { pts, var: &var, t1: None, t2: None, poster: false, guides: &[], models: &[], breaks: &[] };
        let mut c = Counters::default();
        (segment(&span, s, &mut c, &mut SpanCosts::default()), c)
    }

    #[test]
    fn line_then_arc_then_line() {
        // A stadium side: straight 60 px, half circle of radius 20, straight 60 px.
        let mut pts = Vec::new();
        for i in 0..60 {
            pts.push(P::new(f64::from(i), 0.0));
        }
        for i in 0..63 {
            let a = -std::f64::consts::FRAC_PI_2 + f64::from(i) / 62.0 * std::f64::consts::PI;
            let (s, c) = sin_cos(a);
            pts.push(P::new(60.0 + 20.0 * c, 20.0 + 20.0 * s));
        }
        for i in 1..60 {
            pts.push(P::new(60.0 - f64::from(i), 40.0));
        }
        for jensen in [true, false] {
            let (pieces, counters) = run(&pts, &settings(10.0, 0.0, jensen));
            let kinds: Vec<&str> = pieces
                .iter()
                .map(|p| match p.model {
                    Model::Line(_) => "line",
                    Model::Arc(_) => "arc",
                    Model::Ellipse(_) => "ellipse",
                    Model::Bezier => "bezier",
                    Model::Guide(_) => "guide",
                })
                .collect();
            assert_eq!(kinds, ["line", "arc", "line"], "jensen {jensen}: {pieces:?}");
            if let Model::Arc(c) = pieces[1].model {
                assert!((c.r - 20.0).abs() < 0.05 && (c.center - P::new(60.0, 20.0)).len() < 0.05, "{c:?}");
            }
            assert!(counters.exact > 0);
        }
    }

    #[test]
    fn a_notch_under_the_perception_scale_is_one_line() {
        // A 200 px side with a 0.4 px deep, 8 px wide notch, τ = 0.8 px.
        let pts: Vec<P> = (0..200)
            .map(|i| {
                let x = f64::from(i);
                P::new(x, if (96.0..104.0).contains(&x) { 0.4 } else { 0.0 })
            })
            .collect();
        let (pieces, _) = run(&pts, &settings(12.0, 0.8, true));
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert!(matches!(pieces[0].model, Model::Line(_)));
        // Without the dead zone, the notch is kept.
        let (pieces, _) = run(&pts, &settings(12.0, 0.0, true));
        assert!(pieces.len() > 1, "{pieces:?}");
    }
}
