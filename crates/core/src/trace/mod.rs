//! Stage G of docs/ALGORITHME.md (phase P5a): the optimal segmentation of each boundary under
//! the single criterion of §3. Selected by `Experimental::tracer`; the legacy fitter (`fit`)
//! stays the default until this one measures better (§16).
//!
//! [`fit_span`] segments one span between the fixed anchors of a run (corners, ends, changes of
//! status) and draws it: lines, circular arcs (cubics), arcs of raster guides, and Béziers
//! (Schneider's fit with Newton reparametrization, tangent to the neighbouring primitives).

pub(crate) mod attach;
pub(crate) mod criterion;
pub(crate) mod moments;
pub(crate) mod segment;

use attach::{Attached, GuideModel, Shape};
use segment::{Model, Piece, Span};

use crate::fit::{P, Seg, Segmented, SegmentedReport, end_tangent, fit_cubic, intersect};
use crate::guide::{GuideKind, Guides};

/// Gate (px) beyond the perception scale and 3σ of a point within which a guide is offered.
const GUIDE_GATE: f64 = 0.5;
/// Two lines meeting at a corner break meet at their intersection if it is this close (px) to
/// the boundary point.
const MAX_APEX_SHIFT: f64 = 3.0;
/// Two primitives whose projections of a break point are this close (px) meet halfway; farther
/// apart, a straight join links them.
const MAX_JOIN_GAP: f64 = 0.2;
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

/// Segment and draw one span: `pts` with their variances `var` and matched edge points, end
/// tangents `(t1, t2)` (forward at the start, backward at the end), `poster` for a
/// posterization edge; `tolerance` is the largest error of a drawn Bézier.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_span(
    pts: &[P],
    var: &[f64],
    matched: &[u32],
    (t1, t2): (Option<P>, Option<P>),
    poster: bool,
    tolerance: f64,
    seg: &Segmented,
    guides: &mut Guides,
    report: &mut SegmentedReport,
    segs: &mut Vec<Seg>,
) {
    let attached = if poster || seg.models.is_empty() {
        Vec::new()
    } else {
        attachments(seg.models, pts, var, matched, seg.settings.tau)
    };
    let mut settings = seg.settings.clone();
    // Lines and arcs the user turned off (with the edits of the legacy tracer, §7.3).
    for e in &guides.disabled {
        let key = P::new(f64::from(e.x), f64::from(e.y));
        if crate::guide::compatible(e.kind, GuideKind::Line) {
            settings.bans.push((true, key));
        }
        if crate::guide::compatible(e.kind, GuideKind::Arc) {
            settings.bans.push((false, key));
        }
    }
    let breaks = if poster { Vec::new() } else { crate::fit::straight_ends(pts) };
    let span = Span { pts, var, t1, t2, poster, guides: &attached, models: seg.models, breaks: &breaks };
    let pieces = segment::segment(&span, &settings, &mut report.counters);
    report.tolerated += span.tolerated_area(&pieces, settings.tau);
    emit(&span, &pieces, tolerance, guides, report, segs);
}

/// The primitive of a piece, if it is one (not a Bézier).
#[derive(Clone, Copy)]
enum Prim {
    Line { c: P, t: P },
    Circle { c: P, r: f64 },
    Ellipse(crate::detect::fit::Ellipse),
}

impl Prim {
    fn of(span: &Span, model: &Model) -> Option<Prim> {
        match model {
            Model::Line(l) => Some(Prim::Line { c: l.centroid, t: l.dir }),
            Model::Arc(c) => Some(Prim::Circle { c: c.center, r: c.r }),
            Model::Guide(g) => Some(match span.models[span.guides[*g].model].shape {
                Shape::Line { c, t } => Prim::Line { c, t },
                Shape::Circle { c, r } => Prim::Circle { c, r },
                Shape::Ellipse(e) => Prim::Ellipse(e),
            }),
            Model::Bezier => None,
        }
    }

    fn project(&self, p: P) -> P {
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
    tolerance: f64,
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
                let via = prim.project(pts[usize::midpoint(piece.from, piece.to)]);
                segs.extend(shape.arc_through(a, via, b).segs);
                report.pieces[if matches!(piece.model, Model::Guide(_)) { 3 } else { 1 }] += 1;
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
                fit_cubic(&inner, t_start, t_end, tolerance, segs, 0);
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
            Model::Bezier => {}
        }
    }
    if joined_end {
        segs.push(Seg::Line(pts[n - 1]));
    }
}
