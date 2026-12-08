//! Raster guides offered to the segmentation as the "on guide" model (docs/ALGORITHME.md §10.2):
//! a piece of boundary that lies on a guide measured elsewhere costs the deviations of its points
//! with the guide's uncertainty as an error common to all of them, plus an Occam term, instead of
//! the λ·c(m) of a free model.

use crate::detect::fit::{Ellipse, ellipse_foot, ellipse_gradient};
use crate::detect::{Arena, Geometry, Kind};
use crate::fit::P;
use crate::guide::{GuideStatus, Guides};
use crate::num::math::ln;

/// The primitive of a guide.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Shape {
    /// Through `c` (the middle of the segment) with unit direction `t`; parameters (θ, offset).
    Line {
        c: P,
        t: P,
    },
    Circle {
        c: P,
        r: f64,
    },
    Ellipse(Ellipse),
}

/// A guide the segmentation may follow.
#[derive(Debug, Clone)]
pub(crate) struct GuideModel {
    /// Index in the arena.
    pub index: usize,
    pub shape: Shape,
    /// Covariance of the parameters (row-major, already × `κ_c`), and their number.
    pub cov: Vec<f64>,
    pub dof: usize,
    /// Supporting edge points (ranges) and their number.
    pub support: Vec<(u32, u32)>,
    pub support_count: u32,
    /// A segment is offered along its own extent and as far again on each side (a line cut by
    /// other shapes, §13.2); circles and ellipses all round.
    pub extent: Option<(P, P)>,
    pub forced: bool,
    /// Bounding box of the region where it may be offered.
    pub lo: P,
    pub hi: P,
}

/// \[taste] Smallest number of boundary points on which a guide is offered.
pub(crate) const MIN_ATTACHED: usize = 6;

impl GuideModel {
    /// Signed distance of `p` to the primitive.
    pub fn distance(&self, p: P) -> f64 {
        match self.shape {
            Shape::Line { c, t } => (p - c).dot(P::new(-t.y, t.x)),
            Shape::Circle { c, r } => (p - c).len() - r,
            Shape::Ellipse(e) => ellipse_foot(&e, (p.x, p.y)).0,
        }
    }

    /// Signed distance and its gradient with respect to the parameters.
    pub fn jacobian(&self, p: P) -> (f64, [f64; 5]) {
        match self.shape {
            Shape::Line { c, t } => {
                let n = P::new(-t.y, t.x);
                // d = (p − c)·n(θ) − o: ∂d/∂θ = −(p − c)·t, ∂d/∂o = −1.
                ((p - c).dot(n), [-(p - c).dot(t), -1.0, 0.0, 0.0, 0.0])
            }
            Shape::Circle { c, r } => {
                let d = p - c;
                let l = d.len().max(1e-12);
                (l - r, [-d.x / l, -d.y / l, -1.0, 0.0, 0.0])
            }
            Shape::Ellipse(e) => {
                let (d, foot, n) = ellipse_foot(&e, (p.x, p.y));
                (d, ellipse_gradient(&e, foot, n))
            }
        }
    }

    /// Unit tangent at the point nearest to `p` (sign arbitrary).
    pub fn tangent(&self, p: P) -> P {
        match self.shape {
            Shape::Line { t, .. } => t,
            Shape::Circle { c, .. } => {
                let u = (p - c).normalized_or_x();
                P::new(-u.y, u.x)
            }
            Shape::Ellipse(e) => {
                let (_, _, n) = ellipse_foot(&e, (p.x, p.y));
                P::new(-n.1, n.0)
            }
        }
    }

    /// Whether `p` is where the guide may be offered (inside the extent of a segment).
    pub fn reaches(&self, p: P) -> bool {
        match (self.shape, self.extent) {
            (Shape::Line { c, t }, Some((a, b))) => {
                let (sa, sb) = ((a - c).dot(t), (b - c).dot(t));
                let (lo, hi) = (sa.min(sb), sa.max(sb));
                let margin = hi - lo;
                let s = (p - c).dot(t);
                s >= lo - margin && s <= hi + margin
            }
            _ => true,
        }
    }
}

/// The guides of the arena that the segmentation may follow: segments, arcs, circles and
/// ellipses that the user did not turn off.
pub(crate) fn models(arena: &Arena, edits: &Guides) -> Vec<GuideModel> {
    let mut out = Vec::new();
    for (index, g) in arena.guides.iter().enumerate() {
        let kind = crate::detect::arena::dto_kind(g.kind);
        let key = P::new(g.key.0, g.key.1);
        let status = if edits.disabled.is_empty() && edits.forced.is_empty() {
            GuideStatus::Candidate
        } else {
            edits.status_on_path(kind, key, g.key_sigma, &crate::detect::arena::path(g))
        };
        if status == GuideStatus::Off {
            continue;
        }
        let forced = status == GuideStatus::Forced;
        let (shape, extent, dof) = match (&g.geometry, g.kind) {
            (Geometry::Segment { a, b }, Kind::Segment) => {
                let (a, b) = (P::new(a.0, a.1), P::new(b.0, b.1));
                let t = (b - a).normalized_or_x();
                // The line of the parameters (θ, offset), through the middle of the segment.
                let theta_t = P::new(crate::num::math::cos(g.params[0]), crate::num::math::sin(g.params[0]));
                let t = if theta_t.dot(t) < 0.0 { -theta_t } else { theta_t };
                let n = P::new(-theta_t.y, theta_t.x);
                let mid = (a + b) * 0.5;
                let c = mid - n * (mid.dot(n) - g.params[1]);
                (Shape::Line { c, t }, Some((a, b)), 2)
            }
            (Geometry::Circle { circle, .. }, Kind::Arc | Kind::Circle) => {
                (Shape::Circle { c: P::new(circle.c.0, circle.c.1), r: circle.r }, None, 3)
            }
            (Geometry::Ellipse { ellipse, .. }, Kind::Ellipse) => (Shape::Ellipse(*ellipse), None, 5),
            _ => continue,
        };
        if g.cov.len() != dof * dof || g.cov.iter().any(|v| !v.is_finite()) {
            continue;
        }
        let (lo, hi) = match shape {
            Shape::Line { c, t } => {
                let (a, b) = extent.unwrap_or((c, c));
                let len = (b - a).len();
                let (a2, b2) = (c + t * ((a - c).dot(t) - len), c + t * ((b - c).dot(t) + len));
                (P::new(a2.x.min(b2.x), a2.y.min(b2.y)), P::new(a2.x.max(b2.x), a2.y.max(b2.y)))
            }
            Shape::Circle { c, r } => (c - P::new(r, r), c + P::new(r, r)),
            Shape::Ellipse(e) => {
                let m = e.a.max(e.b);
                (P::new(e.c.0 - m, e.c.1 - m), P::new(e.c.0 + m, e.c.1 + m))
            }
        };
        let support_count = g.support.iter().map(|r| r.1 - r.0).sum();
        out.push(GuideModel {
            index,
            shape,
            cov: g.cov.clone(),
            dof,
            support: g.support.clone(),
            support_count,
            extent,
            forced,
            lo,
            hi,
        });
    }
    out
}

/// A guide offered on points `from..=to` of a span, with the prefix sums of its cost.
#[derive(Debug, Clone)]
pub(crate) struct Attached {
    /// Index in the list of [`models`].
    pub model: usize,
    pub from: usize,
    pub to: usize,
    /// Covariance of the parameters predicted without the points of this piece (§10.2).
    pub cov: [[f64; 5]; 5],
    pub dof: usize,
    pub forced: bool,
    /// Prefix sums over the points from `from`: Σ w r̃², Σ w A r̃, Σ w A Aᵀ (upper triangle).
    prefix: Vec<[f64; 21]>,
}

fn tri(i: usize, j: usize) -> usize {
    let (i, j) = if i <= j { (i, j) } else { (j, i) };
    j * (j + 1) / 2 + i
}

/// Offer `model` on the span `pts` (variances `var`): every run of at least [`MIN_ATTACHED`]
/// points within `gate` (+ the point's own 3σ) of it. `matched[k]`: the edge point measured at
/// point k (`u32::MAX` if none), to count how much of the guide's support lies in the piece; a
/// guide supported mostly by the piece itself predicts nothing and is not offered.
pub(crate) fn attach(
    model: &GuideModel,
    index: usize,
    pts: &[P],
    var: &[f64],
    matched: &[u32],
    tau: f64,
    gate: f64,
) -> Vec<Attached> {
    let n = pts.len();
    let near: Vec<bool> = (0..n)
        .map(|k| model.reaches(pts[k]) && model.distance(pts[k]).abs() <= gate + tau + 3.0 * var[k].sqrt())
        .collect();
    let mut out = Vec::new();
    let mut k = 0;
    while k < n {
        if !near[k] {
            k += 1;
            continue;
        }
        let from = k;
        while k < n && near[k] {
            k += 1;
        }
        let to = k - 1;
        if to + 1 - from < MIN_ATTACHED {
            continue;
        }
        let inside = (from..=to)
            .filter(|&q| matched[q] != u32::MAX)
            .filter(|&q| model.support.iter().any(|r| (r.0..r.1).contains(&matched[q])))
            .count() as f64;
        let share = inside / f64::from(model.support_count.max(1));
        if share > 0.5 && !model.forced {
            continue;
        }
        let scale = 1.0 / (1.0 - share.min(0.5));
        let mut cov = [[0.0; 5]; 5];
        for (i, row) in cov.iter_mut().enumerate().take(model.dof) {
            for (j, v) in row.iter_mut().enumerate().take(model.dof) {
                *v = model.cov[i * model.dof + j] * scale;
            }
        }
        let mut prefix = Vec::with_capacity(to - from + 2);
        let mut acc = [0.0f64; 21];
        prefix.push(acc);
        for q in from..=to {
            let w = 1.0 / var[q];
            let (d, a) = model.jacobian(pts[q]);
            let r = super::criterion::dead_zone_residual(d, tau);
            acc[0] += w * r * r;
            for i in 0..model.dof {
                acc[1 + i] += w * a[i] * r;
                for j in i..model.dof {
                    acc[6 + tri(i, j)] += w * a[i] * a[j];
                }
            }
            prefix.push(acc);
        }
        out.push(Attached { model: index, from, to, cov, dof: model.dof, forced: model.forced, prefix });
    }
    out
}

impl Attached {
    /// Cost of the span `i..=j` (inside `from..=to`) on the guide (§10.2), for the inflation
    /// factor `kappa` and the penalty `lambda`:
    /// r̃ᵀ(κV + AΣAᵀ)⁻¹r̃ + min(λ·c, ln det(I + Σ Aᵀ(κV)⁻¹A)), by Woodbury in O(c³).
    pub fn cost(&self, i: usize, j: usize, kappa: f64, lambda: f64) -> f64 {
        let (a, b) = (&self.prefix[i - self.from], &self.prefix[j + 1 - self.from]);
        let c = self.dof;
        let srr = (b[0] - a[0]) / kappa;
        let mut bv = [0.0; 5];
        let mut m = [[0.0; 5]; 5];
        for p in 0..c {
            bv[p] = (b[1 + p] - a[1 + p]) / kappa;
            for q in 0..c {
                m[p][q] = (b[6 + tri(p, q)] - a[6 + tri(p, q)]) / kappa;
            }
        }
        // (I + ΣM) x = Σ b.
        let mut sys = [[0.0; 5]; 5];
        let mut rhs = [0.0; 5];
        for p in 0..c {
            for q in 0..c {
                sys[p][q] =
                    f64::from(u8::from(p == q)) + (0..c).map(|k| self.cov[p][k] * m[k][q]).sum::<f64>();
            }
            rhs[p] = (0..c).map(|k| self.cov[p][k] * bv[k]).sum();
        }
        let Some((det, x)) = solve_det(sys, rhs, c) else { return f64::INFINITY };
        let quad = srr - (0..c).map(|p| bv[p] * x[p]).sum::<f64>();
        let occam = if det > 0.0 { ln(det).max(0.0) } else { 0.0 };
        quad.max(0.0) + occam.min(lambda * c as f64)
    }
}

/// Gaussian elimination with partial pivoting on the leading `c`×`c` block: (det, solution).
fn solve_det(mut a: [[f64; 5]; 5], mut b: [f64; 5], c: usize) -> Option<(f64, [f64; 5])> {
    let mut det = 1.0;
    for col in 0..c {
        let piv = (col..c).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()).then(y.cmp(&x)))?;
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        if piv != col {
            a.swap(piv, col);
            b.swap(piv, col);
            det = -det;
        }
        det *= a[col][col];
        for r in col + 1..c {
            let f = a[r][col] / a[col][col];
            for k in col..c {
                a[r][k] -= f * a[col][k];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = [0.0; 5];
    for r in (0..c).rev() {
        let s: f64 = (r + 1..c).map(|k| a[r][k] * x[k]).sum();
        x[r] = (b[r] - s) / a[r][r];
    }
    Some((det, x))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certain_guide_costs_its_deviations_and_an_uncertain_one_a_free_model() {
        // Points on y = 0.05 x + 0.1 noise-free, guide y = 0.05 x.
        let t = P::new(1.0, 0.05).normalized_or_x();
        let model = GuideModel {
            index: 0,
            shape: Shape::Line { c: P::new(50.0, 2.5), t },
            cov: vec![1e-12, 0.0, 0.0, 1e-12],
            dof: 2,
            support: vec![(1000, 1100)],
            support_count: 100,
            extent: None,
            forced: false,
            lo: P::default(),
            hi: P::new(100.0, 10.0),
        };
        let pts: Vec<P> = (0..50).map(|i| P::new(f64::from(i), 0.05 * f64::from(i) + 0.1)).collect();
        let var = vec![0.01; 50];
        let matched = vec![u32::MAX; 50];
        let att = attach(&model, 0, &pts, &var, &matched, 0.0, 0.5);
        assert_eq!(att.len(), 1);
        let a = &att[0];
        let d = 0.1 * t.x; // perpendicular offset
        let expected = 50.0 * d * d / 0.01 / 2.0;
        let cost = a.cost(0, 49, 2.0, 10.0);
        assert!((cost - expected).abs() < 1e-3 * expected, "{cost} {expected}");
        // A very uncertain guide: the offset is absorbed, the Occam term tends to λ·c.
        let mut loose = a.clone();
        loose.cov = [[1.0, 0.0, 0.0, 0.0, 0.0], [0.0, 100.0, 0.0, 0.0, 0.0], [0.0; 5], [0.0; 5], [0.0; 5]];
        let cost = loose.cost(0, 49, 2.0, 10.0);
        assert!(cost < 1.0 + 20.0 && cost > 15.0, "{cost}");
    }
}
