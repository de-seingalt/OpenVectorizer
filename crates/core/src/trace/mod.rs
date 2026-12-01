//! Stages G and H of docs/ALGORITHME.md (phases P5a, P5b): the optimal segmentation of each
//! boundary under the single criterion of §3, then its drawing. Selected by
//! `Experimental::tracer` (the default for Logo and Illustration; the legacy fitter `fit` stays
//! measurable until its removal, §16).
//!
//! [`plan_span`] segments one span between the fixed anchors of a run (corners, ends, changes of
//! status). Once every run is planned, the junctions and corners move to where their primitives
//! meet ([`meet`], §10.5) and [`RunPlan::emit`] draws each run: lines, circular and elliptic arcs
//! (cubics), arcs of raster guides, and Béziers (Schneider's fit, tangent to the neighbouring
//! primitives), the primitives that end beside a fixed point refitted through it.

pub(crate) mod attach;
pub(crate) mod criterion;
pub mod memo;
pub(crate) mod moments;
pub(crate) mod pin;
pub mod relations;
pub(crate) mod segment;

use attach::{Attached, GuideModel, Shape};
use segment::{Model, Piece, Span};

use crate::fit::{P, Seg, Segmented, SegmentedReport, end_tangent, fit_cubic_with, intersect};
use crate::guide::{GuideKind, Guides};
use crate::num::sq;

/// Gate (px) beyond the perception scale and 3σ of a point within which a guide is offered.
const GUIDE_GATE: f64 = 0.5;
/// Two lines meeting at a corner break meet at their intersection if it is this close (px) to
/// the boundary point.
const MAX_APEX_SHIFT: f64 = 3.0;
/// Two primitives whose projections of a break point are this close (px) meet halfway; farther
/// apart, a straight join links them.
const MAX_JOIN_GAP: f64 = 0.2;
/// A primitive refitted through a fixed end may move this much (px) at most, or by the perception
/// scale.
const PIN_SHIFT: f64 = 0.2;
/// The same at a fixed end of the span, for an arc.
const MAX_CURVE_END_GAP: f64 = 0.02;

/// The raster guides that may be offered on a span (bounding boxes overlap).
fn attachments(models: &[GuideModel], pts: &[P], var: &[f64], matched: &[u32], tau: f64) -> Vec<Attached> {
    let (mut lo, mut hi) = (P::new(f64::MAX, f64::MAX), P::new(f64::MIN, f64::MIN));
    for p in pts {
        lo = P::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = P::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    let margin = GUIDE_GATE + tau + 2.0;
    let mut out = Vec::new();
    for (k, m) in models.iter().enumerate() {
        if m.hi.x + margin < lo.x
            || m.lo.x - margin > hi.x
            || m.hi.y + margin < lo.y
            || m.lo.y - margin > hi.y
        {
            continue;
        }
        out.extend(attach::attach(m, k, pts, var, matched, tau, GUIDE_GATE));
    }
    out
}

/// One span segmented (stage G), to be drawn once the ends of its run are settled (stage H).
#[derive(Debug, Clone)]
pub(crate) struct SpanPlan {
    pub pts: Vec<P>,
    var: Vec<f64>,
    t1: Option<P>,
    t2: Option<P>,
    poster: bool,
    attached: Vec<Attached>,
    pieces: Vec<Piece>,
    /// Pieces whose primitive stage I fixed (a relation): not refitted through their ends.
    regular: Vec<bool>,
}

/// A run segmented: its spans between the fixed anchors, and the fillet arcs drawn between two
/// anchors.
#[derive(Debug, Clone)]
pub(crate) enum Item {
    Span(SpanPlan),
    /// A cubic (two control points and its end).
    Arc(P, P, P),
}

#[derive(Debug, Clone)]
pub(crate) struct RunPlan {
    pub start: P,
    pub items: Vec<Item>,
    pub settings: segment::Settings,
    pub tolerance: f64,
    /// An open run: its first and last points are junctions shared with other runs.
    pub open: bool,
    /// Whether the anchor at the end of item k is a sharp corner (the last one: the start of a
    /// closed run).
    pub sharp: Vec<bool>,
}

/// The settings of a run with the lines and arcs the user turned off (with the edits of the
/// legacy tracer, §7.3).
pub(crate) fn run_settings(seg: &Segmented, guides: &Guides) -> segment::Settings {
    let mut settings = seg.settings.clone();
    for e in &guides.disabled {
        let key = P::new(f64::from(e.x), f64::from(e.y));
        if crate::guide::compatible(e.kind, GuideKind::Line) {
            settings.bans.push((true, key));
        }
        if crate::guide::compatible(e.kind, GuideKind::Arc) {
            settings.bans.push((false, key));
        }
    }
    settings
}

/// Segment one span: `pts` with their variances `var` and matched edge points, end tangents
/// `(t1, t2)` (forward at the start, backward at the end), `poster` for a posterization edge.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_span(
    pts: Vec<P>,
    var: Vec<f64>,
    matched: &[u32],
    (t1, t2): (Option<P>, Option<P>),
    poster: bool,
    seg: &Segmented,
    settings: &segment::Settings,
    report: &mut SegmentedReport,
    memo: Option<&mut memo::Memo>,
) -> SpanPlan {
    let attached = if poster || seg.models.is_empty() {
        Vec::new()
    } else {
        attachments(seg.models, &pts, &var, matched, settings.tau)
    };
    let breaks = if poster { Vec::new() } else { crate::fit::straight_ends(&pts) };
    let span =
        Span { pts: &pts, var: &var, t1, t2, poster, guides: &attached, models: seg.models, breaks: &breaks };
    let pieces = match memo {
        Some(memo) => {
            let key = span_key(&span, settings);
            let mut costs = memo.take(key);
            let pieces = segment::segment(&span, settings, &mut report.counters, &mut costs);
            memo.put(key, costs);
            pieces
        }
        None => segment::segment(&span, settings, &mut report.counters, &mut memo::SpanCosts::default()),
    };
    report.tolerated += span.tolerated_area(&pieces, settings.tau);
    SpanPlan { pts, var, t1, t2, poster, attached, pieces, regular: Vec::new() }
}

/// What the exact costs of a span depend on (R7): its points, variances, end tangents and status,
/// the guides offered on it (they make nodes), and the settings other than λ.
fn span_key(span: &Span, s: &segment::Settings) -> (u64, u32) {
    let mut h = memo::Fnv::new();
    for (p, v) in span.pts.iter().zip(span.var) {
        h.f64(p.x);
        h.f64(p.y);
        h.f64(*v);
    }
    for t in [span.t1, span.t2] {
        let t = t.unwrap_or(P::new(f64::NAN, f64::NAN));
        h.f64(t.x);
        h.f64(t.y);
    }
    for g in span.guides {
        h.word(g.model as u64);
        h.word(g.from as u64);
        h.word(g.to as u64);
    }
    h.word(u64::from(span.poster));
    for v in [s.tau, s.beta, s.kappa] {
        h.f64(v);
    }
    for r in &s.rho {
        h.f64(*r);
    }
    h.word(
        u64::from(s.finite_kappa)
            | u64::from(s.robust) << 1
            | u64::from(s.ellipses) << 2
            | u64::from(s.sampson) << 3,
    );
    (h.finish(), span.pts.len() as u32)
}

impl SpanPlan {
    fn span<'a>(&'a self, models: &'a [GuideModel]) -> Span<'a> {
        Span {
            pts: &self.pts,
            var: &self.var,
            t1: self.t1,
            t2: self.t2,
            poster: self.poster,
            guides: &self.attached,
            models,
            breaks: &[],
        }
    }

    /// The primitive of the first (`last = false`) or last piece, if it is one.
    pub fn end_prim(&self, models: &[GuideModel], last: bool) -> Option<Prim> {
        let piece = if last { self.pieces.last()? } else { self.pieces.first()? };
        Prim::of(&self.span(models), &piece.model)
    }
}

impl RunPlan {
    /// Draw the run (stage H): `ends` moves its end junctions, `corners` the anchors between two
    /// spans (by item index of the span that ends there).
    pub fn emit(
        &self,
        models: &[GuideModel],
        ends: (Option<P>, Option<P>),
        corners: &[(usize, P)],
        guides: &mut Guides,
        report: &mut SegmentedReport,
    ) -> crate::fit::Curve {
        let mut segs = Vec::new();
        let last = self.items.len().saturating_sub(1);
        let wrap = if self.open { None } else { corners.iter().find(|c| c.0 == last).map(|c| c.1) };
        let ends = (ends.0.or(wrap), ends.1.or(wrap));
        let spans_at_ends = matches!(self.items.first(), Some(Item::Span(_)))
            && matches!(self.items.last(), Some(Item::Span(_)));
        let ends = if spans_at_ends { ends } else { (None, None) };
        let start = ends.0.unwrap_or(self.start);
        for (k, item) in self.items.iter().enumerate() {
            match item {
                Item::Arc(c1, c2, e) => {
                    if let Some(log) = report.log.as_mut() {
                        let from = segs.last().map_or(start, |s: &Seg| s.end());
                        let b = [from, *c1, *c2, *e];
                        log.push((
                            1,
                            (0..=8).map(|t| crate::fit::bezier(&b, f64::from(t) / 8.0)).collect(),
                            [f64::NAN; 3],
                        ));
                    }
                    segs.push(Seg::Cubic(*c1, *c2, *e));
                }
                Item::Span(plan) => {
                    let mut plan = std::borrow::Cow::Borrowed(plan);
                    let m = plan.pts.len();
                    let moved_start = if k == 0 {
                        Some(start).filter(|p| *p != plan.pts[0])
                    } else {
                        corners.iter().find(|c| c.0 + 1 == k).map(|c| c.1)
                    };
                    let moved_end =
                        if k == last { ends.1 } else { corners.iter().find(|c| c.0 == k).map(|c| c.1) };
                    if let Some(p) = moved_start {
                        plan.to_mut().pts[0] = p;
                    }
                    if let Some(p) = moved_end {
                        plan.to_mut().pts[m - 1] = p;
                    }
                    let span = plan.span(models);
                    let mut pieces = plan.pieces.clone();
                    if self.settings.joint {
                        pin_ends(&span, &mut pieces, &plan.regular, &self.settings);
                    }
                    emit(&span, &pieces, (self.tolerance, self.settings.sdm), guides, report, &mut segs);
                }
            }
        }
        crate::fit::Curve { start, segs }
    }

    /// The primitive at the start (`last = false`) or the end of an open run, if it is one;
    /// `Err` when the run does not end with a span (a fillet arc).
    pub fn end_prim(&self, models: &[GuideModel], last: bool) -> Result<Option<Prim>, ()> {
        let item = if last { self.items.last() } else { self.items.first() };
        match item {
            Some(Item::Span(plan)) => Ok(plan.end_prim(models, last)),
            _ => Err(()),
        }
    }

    /// Forget which pieces stage I fixed (a variant under measurement).
    pub fn forget_regular(&mut self) {
        for item in &mut self.items {
            if let Item::Span(span) = item {
                span.regular.clear();
            }
        }
    }

    /// Whether the piece at the start (`last = false`) or the end of an open run has a primitive
    /// fixed by stage I.
    pub fn end_regular(&self, last: bool) -> bool {
        let item = if last { self.items.last() } else { self.items.first() };
        match item {
            Some(Item::Span(plan)) if !plan.pieces.is_empty() => {
                let k = if last { plan.pieces.len() - 1 } else { 0 };
                plan.regular.get(k).copied().unwrap_or(false)
            }
            _ => false,
        }
    }

    /// The anchors between two spans that are sharp corners met by two primitives: where they
    /// meet (§10.5), by item index of the span that ends there.
    pub fn corner_moves(&self, models: &[GuideModel]) -> Vec<(usize, P)> {
        let mut out = Vec::new();
        if !self.settings.joint {
            return out;
        }
        let count = self.items.len();
        let last = if self.open || count < 2 { count.saturating_sub(1) } else { count };
        for k in 0..last {
            let (Item::Span(a), Item::Span(b)) = (&self.items[k], &self.items[(k + 1) % count]) else {
                continue;
            };
            if !self.sharp.get(k).copied().unwrap_or(false) {
                continue;
            }
            let at = a.pts[a.pts.len() - 1];
            let prims: Vec<Prim> =
                [a.end_prim(models, true), b.end_prim(models, false)].into_iter().flatten().collect();
            if let Some(x) = meet(&prims, at) {
                out.push((k, x));
            }
        }
        out
    }
}

/// The joint fit at the fixed ends of a span (§10.5): a line or a free arc that passes beside a
/// fixed end is refitted through it when that costs less than the straight join it saves (a line
/// piece and a break, §3.3).
fn pin_ends(span: &Span, pieces: &mut [Piece], regular: &[bool], s: &segment::Settings) {
    let n = span.pts.len();
    let last = pieces.len() - 1;
    let lambda_b = criterion::break_cost(n / segment::NODE_STEP);
    for k in if last == 0 { vec![0] } else { vec![0, last] } {
        if regular.get(k).copied().unwrap_or(false) {
            continue;
        }
        let piece = pieces[k];
        let Some(prim) = Prim::of(span, &piece.model) else { continue };
        let gap = match prim {
            Prim::Line { .. } => MAX_JOIN_GAP,
            _ => MAX_CURVE_END_GAP,
        };
        let off = |p: P| (prim.project(p) - p).len() > gap;
        let start = (k == 0 && off(span.pts[0])).then_some(span.pts[0]);
        let end = (k == last && off(span.pts[n - 1])).then_some(span.pts[n - 1]);
        let Some(a) = start.or(end) else { continue };
        let b = if start.is_some() { end } else { None };
        // Both ends at one point: a piece that closes on itself, nothing to pin.
        if b.is_some_and(|b| (b - a).len() < 1.0) {
            continue;
        }
        let (from, to) = (piece.from, piece.to);
        let pts = &span.pts[from..=to];
        let w: Vec<f64> = span.var[from..=to].iter().map(|v| 1.0 / v).collect();
        let pinned = match piece.model {
            Model::Line(_) => pin::line_through(pts, &w, a, b).map(Model::Line),
            Model::Arc(c) => pin::circle_through(pts, &w, c, a, b).map(Model::Arc),
            _ => None,
        };
        let Some(model) = pinned else { continue };
        let kappa = if s.finite_kappa { criterion::kappa_finite(&s.rho, to - from + 1) } else { s.kappa };
        let before = span.dead_zone(&piece.model, from, to, s.tau) / kappa;
        let after = span.dead_zone(&model, from, to, s.tau) / kappa;
        let shift = (from..=to)
            .map(|q| (span.distance(&model, q) - span.distance(&piece.model, q)).abs())
            .fold(0.0, f64::max);
        if after - before <= s.lambda * criterion::DOF_LINE + lambda_b && shift <= PIN_SHIFT.max(s.tau) {
            pieces[k].model = model;
        }
    }
}

/// Length of the control polygon of a curve (a bound on its length).
fn polygon_length(c: &crate::fit::Curve) -> f64 {
    let mut from = c.start;
    let mut sum = 0.0;
    for s in &c.segs {
        sum += match *s {
            Seg::Line(e) => (e - from).len(),
            Seg::Cubic(c1, c2, e) => (c1 - from).len() + (c2 - c1).len() + (e - c2).len(),
        };
        from = s.end();
    }
    sum
}

/// Damping of the meeting point (in units of Σ n nᵀ): along a direction that the primitives do
/// not fix (two collinear lines through a junction), it stays where it is.
const MEET_DAMPING: f64 = 0.01;
/// Farthest (px) a junction or a corner moves to where its primitives meet.
pub(crate) const MAX_MEET_SHIFT: f64 = 1.5;

/// Where primitives that end near `at` meet (§10.5): the point nearest to all of them in the
/// least-squares sense (damped Gauss–Newton on the distances, from `at`), if it is within
/// [`MAX_MEET_SHIFT`] of `at` and nearer to them than `at`.
pub(crate) fn meet(prims: &[Prim], at: P) -> Option<P> {
    if prims.len() < 2 {
        return None;
    }
    let sum = |x: P| prims.iter().map(|p| sq((p.project(x) - x).len())).sum::<f64>();
    let mut x = at;
    for _ in 0..4 {
        let (mut a, mut b) = ([[0.0; 2]; 2], [0.0; 2]);
        for p in prims {
            let f = p.project(x);
            let t = p.tangent(f, P::new(1.0, 0.0));
            let n = P::new(-t.y, t.x);
            let d = (x - f).dot(n);
            let nv = [n.x, n.y];
            for i in 0..2 {
                b[i] -= nv[i] * d;
                for j in 0..2 {
                    a[i][j] += nv[i] * nv[j];
                }
            }
        }
        for (i, row) in a.iter_mut().enumerate() {
            row[i] += MEET_DAMPING * prims.len() as f64;
        }
        let dx = crate::detect::fit::solve(a, b)?;
        x = P::new(x.x + dx[0], x.y + dx[1]);
    }
    ((x - at).len() <= MAX_MEET_SHIFT && sum(x) < sum(at)).then_some(x)
}

/// The primitive of a piece, if it is one (not a Bézier).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Prim {
    Line { c: P, t: P },
    Circle { c: P, r: f64 },
    Ellipse(crate::detect::fit::Ellipse),
}

impl Prim {
    fn of(span: &Span, model: &Model) -> Option<Prim> {
        match model {
            Model::Line(l) => Some(Prim::Line { c: l.centroid, t: l.dir }),
            Model::Arc(c) => Some(Prim::Circle { c: c.center, r: c.r }),
            Model::Ellipse(e) => Some(Prim::Ellipse(e.ellipse)),
            Model::Guide(g) => Some(match span.models[span.guides[*g].model].shape {
                Shape::Line { c, t } => Prim::Line { c, t },
                Shape::Circle { c, r } => Prim::Circle { c, r },
                Shape::Ellipse(e) => Prim::Ellipse(e),
            }),
            Model::Bezier => None,
        }
    }

    pub(crate) fn project(&self, p: P) -> P {
        match *self {
            Prim::Line { c, t } => c + t * (p - c).dot(t),
            Prim::Circle { c, r } => c + (p - c).normalized_or_x() * r,
            Prim::Ellipse(e) => {
                let (d, _, n) = crate::detect::fit::ellipse_foot(&e, (p.x, p.y));
                p - P::new(n.0, n.1) * d
            }
        }
    }

    /// Unit tangent at `p` (on the primitive), oriented along `travel`.
    fn tangent(&self, p: P, travel: P) -> P {
        let t = match *self {
            Prim::Line { t, .. } => t,
            Prim::Circle { c, .. } => {
                let u = (p - c).normalized_or_x();
                P::new(-u.y, u.x)
            }
            Prim::Ellipse(e) => {
                let (_, _, n) = crate::detect::fit::ellipse_foot(&e, (p.x, p.y));
                P::new(-n.1, n.0)
            }
        };
        if t.dot(travel) < 0.0 { -t } else { t }
    }
}

/// Draw the pieces of a span. Breaks between two primitives lie on both (the intersection of two
/// lines at a corner, else the mean of the projections); a Bézier next to a primitive takes the
/// primitive's tangent when the boundary turns smoothly there.
#[allow(clippy::too_many_lines)] // one block per kind of piece, and the guides of each
fn emit(
    span: &Span,
    pieces: &[Piece],
    (tolerance, sdm): (f64, bool),
    guides: &mut Guides,
    report: &mut SegmentedReport,
    segs: &mut Vec<Seg>,
) {
    let pts = span.pts;
    let n = pts.len();
    let prims: Vec<Option<Prim>> = pieces.iter().map(|p| Prim::of(span, &p.model)).collect();
    // Break points: where each piece starts and ends. Two primitives meet at the intersection
    // of two lines at a corner, else at the mean of their projections of the boundary point
    // when those agree; otherwise a short straight join links them (the boundary turns within
    // a couple of points, the tip of a thin stroke).
    // The span's own ends are fixed (corners, junctions): a primitive that passes beside one
    // is joined to it by a short straight line.
    let first = prims[0].map_or(pts[0], |q| q.project(pts[0]));
    // Curved primitives are pinned on the end by bending a whole cubic: join them sooner.
    let gap_at = |k: usize| match prims[k] {
        Some(Prim::Circle { .. } | Prim::Ellipse(_)) => MAX_CURVE_END_GAP,
        _ => MAX_JOIN_GAP,
    };
    let mut starts = vec![if (first - pts[0]).len() <= gap_at(0) { pts[0] } else { first }];
    if (starts[0] - pts[0]).len() > 0.0 {
        segs.push(Seg::Line(starts[0]));
        report.joins[0] += 1;
    }
    let mut ends = Vec::with_capacity(pieces.len());
    for k in 1..pieces.len() {
        let node = pts[pieces[k].from];
        let (a, b) = (prims[k - 1], prims[k]);
        let (pa, pb) = (a.map_or(node, |q| q.project(node)), b.map_or(node, |q| q.project(node)));
        let (end, start) = match (a, b) {
            (Some(Prim::Line { c: c1, t: t1 }), Some(Prim::Line { c: c2, t: t2 }))
                if let Some(x) =
                    intersect(c1, t1, c2, t2).filter(|x| (*x - node).len() <= MAX_APEX_SHIFT) =>
            {
                (x, x)
            }
            _ if (pa - pb).len() <= MAX_JOIN_GAP => ((pa + pb) * 0.5, (pa + pb) * 0.5),
            _ => (pa, pb),
        };
        ends.push(end);
        starts.push(start);
    }
    let last = prims[pieces.len() - 1].map_or(pts[n - 1], |q| q.project(pts[n - 1]));
    let joined_end = (last - pts[n - 1]).len() > gap_at(pieces.len() - 1);
    ends.push(if joined_end { last } else { pts[n - 1] });
    let data_tangent = |k: usize| {
        let (a, b) = (k.saturating_sub(3), (k + 3).min(n - 1));
        (pts[b] - pts[a]).normalized_or_x()
    };
    for (k, piece) in pieces.iter().enumerate() {
        let (a, b) = (starts[k], ends[k]);
        if k > 0 && (a - ends[k - 1]).len() > 1e-9 {
            segs.push(Seg::Line(a));
            report.joins[if prims[k - 1].is_some() && prims[k].is_some() { 1 } else { 2 }] += 1;
        }
        if let Some(log) = report.log.as_mut() {
            // Kind and parameters: a line's point and direction angle, a circle's centre and radius.
            let (kind, params) = match prims[k] {
                Some(Prim::Line { c, t }) => (0, [c.x, c.y, crate::num::math::atan2(t.y, t.x)]),
                Some(Prim::Circle { c, r }) => (1, [c.x, c.y, r]),
                Some(Prim::Ellipse(e)) => (2, [e.c.0, e.c.1, e.a]),
                None => (3, [f64::NAN; 3]),
            };
            log.push((kind, pts[piece.from..=piece.to].to_vec(), params));
        }
        let dir = (pts[piece.to] - pts[piece.from]).normalized_or_x();
        match prims[k] {
            Some(Prim::Line { .. }) => {
                segs.push(Seg::Line(b));
                report.pieces[if matches!(piece.model, Model::Guide(_)) { 3 } else { 0 }] += 1;
            }
            Some(prim) => {
                let shape = match prim {
                    Prim::Circle { c, r } => crate::shape::Ellipse { center: c, a: r, b: r, angle: 0.0 },
                    Prim::Ellipse(e) => {
                        crate::shape::Ellipse { center: P::new(e.c.0, e.c.1), a: e.a, b: e.b, angle: e.angle }
                    }
                    Prim::Line { .. } => unreachable!("lines are drawn above"),
                };
                let mid = usize::midpoint(piece.from, piece.to);
                let length: f64 = pts[piece.from..=piece.to].windows(2).map(|w| (w[1] - w[0]).len()).sum();
                let perimeter = match prim {
                    Prim::Circle { r, .. } => std::f64::consts::TAU * r,
                    Prim::Ellipse(e) => std::f64::consts::PI * (e.a + e.b),
                    Prim::Line { .. } => f64::INFINITY,
                };
                if (a - b).len() < 1e-6 && length > 0.5 * perimeter {
                    // A whole loop: two halves, through the quarter points.
                    let m = prim.project(pts[mid]);
                    let q1 = prim.project(pts[usize::midpoint(piece.from, mid)]);
                    let q3 = prim.project(pts[usize::midpoint(mid, piece.to)]);
                    segs.extend(shape.arc_through(a, q1, m).segs);
                    segs.extend(shape.arc_through(m, q3, b).segs);
                } else {
                    let mut arc = shape.arc_through(a, prim.project(pts[mid]), b);
                    // Ends moved past the middle (stage H) would send the arc the long way round.
                    if polygon_length(&arc) > 1.5 * length + 2.0 {
                        arc = shape.arc_through(a, prim.project((a + b) * 0.5), b);
                    }
                    segs.extend(arc.segs);
                }
                report.pieces[match piece.model {
                    Model::Guide(_) => 3,
                    Model::Ellipse(_) => 4,
                    _ => 1,
                }] += 1;
            }
            None => {
                // Bézier: tangent to a primitive neighbour that continues smoothly.
                let smooth = |q: usize, prim: Option<Prim>, at: P| {
                    let t = prim?.tangent(at, dir);
                    (t.dot(data_tangent(q)) > 0.98).then_some(t)
                };
                let mut inner = vec![a];
                inner.extend_from_slice(&pts[piece.from + 1..piece.to]);
                inner.push(b);
                let t_start = if k == 0 {
                    span.t1
                } else {
                    smooth(piece.from, prims[k - 1], a)
                        .or_else(|| prims[k - 1].is_none().then(|| data_tangent(piece.from)))
                }
                .unwrap_or_else(|| end_tangent(inner.iter().copied()));
                let t_end = if k + 1 == pieces.len() {
                    span.t2
                } else {
                    smooth(piece.to, prims[k + 1], b)
                        .or_else(|| prims[k + 1].is_none().then(|| data_tangent(piece.to)))
                        .map(|t| -t)
                }
                .unwrap_or_else(|| end_tangent(inner.iter().rev().copied()));
                fit_cubic_with(&inner, t_start, t_end, tolerance, sdm, segs, 0);
                report.pieces[2] += 1;
            }
        }
        // Guides of the editor.
        match piece.model {
            Model::Line(_) => {
                guides.add_on_path(GuideKind::Line, (a + b) * 0.5, crate::guide::segment(a, b), true);
            }
            Model::Arc(c) => {
                let mid = c.center
                    + (pts[usize::midpoint(piece.from, piece.to)] - c.center).normalized_or_x() * c.r;
                let (u, v) = (a - c.center, mid - c.center);
                let sense = u.x * v.y - u.y * v.x > 0.0;
                let d = crate::guide::arc(a, mid, c.r, sense) + &crate::guide::arc(mid, b, c.r, sense);
                guides.add_on_path(GuideKind::Arc, mid, d, true);
            }
            Model::Guide(g) => report.followed.push(span.models[span.guides[g].model].index),
            Model::Ellipse(_) | Model::Bezier => {}
        }
    }
    if joined_end {
        segs.push(Seg::Line(pts[n - 1]));
        report.joins[0] += 1;
    }
}
