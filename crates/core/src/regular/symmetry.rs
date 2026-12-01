//! Mirror and rotational symmetry of a closed outline (docs/ALGORITHME.md §11.1, phase P6a).
//!
//! Candidates come from the area moments: a mirror axis of a shape is a principal axis of its
//! inertia, unless the inertia is isotropic (then the shape may also have a rotational symmetry
//! of order 3 or more, and the axes go through its farthest and nearest points); a rotation of
//! order 2 is always tried. Each candidate maps every point onto the outline; the half-distance
//! is the move that the symmetry asks of the point. It is accepted if those moves are
//! compatible with the points' variances, the moves under the perception scale being free
//! (§3.5): a small notch does not break a symmetry. Points that cannot follow (a larger detail)
//! keep their place, if they are few. The outline keeps its points (and their statistics): each
//! accepted point moves to the mean of itself and its images.

use super::{AreaMoments, Judge, follow, follow_while};
use crate::fit::P;
use crate::guide::{GuideKind, Guides};
use crate::num::math::{atan2, sin_cos};

/// Fewest points of an outline (hatching strokes and specks are left alone).
pub const MIN_POINTS: usize = 32;
/// Below this anisotropy of the inertia, a shape may have a rotation of order 3 or more.
const ISOTROPIC: f64 = 0.02;
/// Highest order of rotation tried.
const MAX_ORDER: u32 = 8;
/// Slack of the first look at a mirror axis, before it is refined.
const LOOSE: f64 = 4.0;
/// Largest share of the points that may be a detail outside a symmetry.
const MAX_DETAIL: f64 = 0.1;

/// A symmetric outline: the moved points and their variances (each the combination of a point
/// and its images).
#[derive(Debug, Clone)]
pub struct Symmetric {
    pub pts: Vec<P>,
    pub var: Vec<f64>,
    /// Centre, mirror axis (unit direction) and order of rotation.
    pub center: P,
    pub axis: Option<P>,
    pub order: u32,
}

impl Symmetric {
    /// The outline resampled evenly (a multiple of the order of points, the first one on the
    /// mirror axis) and made exactly symmetric, with the variances: the form that
    /// [`crate::fit::prepare`] takes to keep the corners symmetric.
    pub fn evenly(&self) -> (Vec<P>, Vec<f64>, crate::shape::Symmetry) {
        let (c, k) = (self.center, self.order.max(1));
        let n = self.pts.len();
        let lp = crate::shape::Loop::new(&self.pts);
        let mut vl = self.var.clone();
        vl.push(self.var[0]);
        let len = lp.length();
        // Arc length where the mirror axis leaves the centre (the point most on it, ahead).
        let s0 = match self.axis {
            Some(u) => {
                let normal = P::new(-u.y, u.x);
                let best = (0..n)
                    .filter(|&i| (self.pts[i] - c).dot(u) > 0.0)
                    .min_by(|&a, &b| {
                        (self.pts[a] - c)
                            .dot(normal)
                            .abs()
                            .total_cmp(&(self.pts[b] - c).dot(normal).abs())
                            .then(a.cmp(&b))
                    })
                    .unwrap_or(0);
                lp.position(best)
            }
            None => 0.0,
        };
        let var_at = |s: f64| {
            let (i, t) = lp.locate(s);
            vl[i] * (1.0 - t) + vl[i + 1] * t
        };
        let m = n.div_ceil(k as usize) * k as usize;
        let images = if self.axis.is_some() { 2 * k } else { k };
        let mut pts = Vec::with_capacity(m);
        let mut var = Vec::with_capacity(m);
        for i in 0..m {
            let s = len * i as f64 / m as f64;
            let (mut sum, mut vsum) = (P::default(), 0.0);
            for j in 0..k {
                let shift = len * f64::from(j) / f64::from(k);
                let angle = -std::f64::consts::TAU * f64::from(j) / f64::from(k) * self.sense();
                sum = sum + rotate(lp.at(s0 + s + shift), c, angle);
                vsum += var_at(s0 + s + shift);
                if let Some(u) = self.axis {
                    sum = sum + rotate(mirror(lp.at(s0 - s - shift), c, u), c, angle);
                    vsum += var_at(s0 - s - shift);
                }
            }
            pts.push(sum * (1.0 / f64::from(images)));
            var.push(vsum / f64::from(images) / f64::from(images));
        }
        (pts, var, crate::shape::Symmetry { order: k, mirror: self.axis.is_some() })
    }

    /// +1 if the outline turns counter-clockwise (positive area), −1 otherwise.
    fn sense(&self) -> f64 {
        AreaMoments::of(&self.pts).map_or(1.0, |m| m.area.signum())
    }
}

/// Samples of the arc-length comparison of [`refine_axis`], and its golden-section steps.
const AXIS_SAMPLES: usize = 64;
const AXIS_STEPS: usize = 20;

/// The mirror axis through `c` near `u`, refined: the axis through `c` and the outline point at
/// arc length s0 whose arc-length mirror pairs (s0 + t, s0 − t) fit best.
fn refine_axis(lp: &crate::shape::Loop, c: P, u: P) -> P {
    let len = lp.length();
    // Where the first axis leaves the centre: the sample most on it, ahead of the centre.
    let normal = P::new(-u.y, u.x);
    let count = 4 * AXIS_SAMPLES;
    let start = (0..count)
        .map(|i| len * i as f64 / count as f64)
        .filter(|&s| (lp.at(s) - c).dot(u) > 0.0)
        .min_by(|a, b| (lp.at(*a) - c).dot(normal).abs().total_cmp(&(lp.at(*b) - c).dot(normal).abs()))
        .unwrap_or(0.0);
    let err = |s0: f64| {
        let d = lp.at(s0) - c;
        let l = d.len();
        if l < 1e-9 {
            return f64::MAX;
        }
        let v = d * (1.0 / l);
        (0..AXIS_SAMPLES)
            .map(|i| {
                let t = len * i as f64 / AXIS_SAMPLES as f64 / 2.0;
                crate::num::sq((lp.at(s0 + t) - mirror(lp.at(s0 - t), c, v)).len())
            })
            .sum::<f64>()
    };
    let step = len / count as f64 * 2.0;
    let (mut lo, mut hi) = (start - step, start + step);
    let phi = (5f64.sqrt() - 1.0) / 2.0;
    for _ in 0..AXIS_STEPS {
        let (m1, m2) = (hi - phi * (hi - lo), lo + phi * (hi - lo));
        if err(m1) < err(m2) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    let d = lp.at(f64::midpoint(lo, hi)) - c;
    if d.len() < 1e-9 { u } else { d.normalized_or_x() }
}

fn rotate(p: P, c: P, angle: f64) -> P {
    let (s, co) = sin_cos(angle);
    let d = p - c;
    c + P::new(d.x * co - d.y * s, d.x * s + d.y * co)
}

fn mirror(p: P, c: P, u: P) -> P {
    let d = p - c;
    c + u * (2.0 * d.dot(u)) - d
}

/// The symmetric version of the closed outline `pts` (variances `var`, perception scale `tau`),
/// if it has a symmetry; the guide is recorded in `guides` (not applied if the user turned it
/// off).
#[allow(clippy::too_many_lines)] // mirror, then rotation, then the guide
pub fn symmetrize(pts: &[P], var: &[f64], tau: f64, guides: &mut Guides) -> Option<Symmetric> {
    let n = pts.len();
    if n < MIN_POINTS || var.len() != n {
        return None;
    }
    let m = AreaMoments::of(pts)?;
    let c = m.c;
    let (axis, anisotropy) = m.axis();
    let isotropic = anisotropy < ISOTROPIC;

    // Mirror: the principal axes, or (isotropic) the axes through the farthest and nearest points.
    let mut candidates = Vec::new();
    if isotropic {
        let by_radius =
            |a: &usize, b: &usize| (pts[*a] - c).len().total_cmp(&(pts[*b] - c).len()).then(a.cmp(b));
        for k in [(0..n).max_by(by_radius), (0..n).min_by(by_radius)].into_iter().flatten() {
            let d = pts[k] - c;
            candidates.push(atan2(d.y, d.x));
        }
    } else {
        candidates.extend([axis, axis + std::f64::consts::FRAC_PI_2]);
    }
    // Each point moves to the precision-weighted mean of itself and its images: the distance to
    // an image has the variance of both points, and both may be within the perception scale.
    let lp = crate::shape::Loop::new(pts);
    let mut best: Option<(f64, Vec<P>, Vec<f64>, P)> = None;
    let judged = |images: &[P], reverse: bool, values: &[f64], slack: f64| {
        let mut judge = Judge::new(n, super::DEAD_ZONE * tau, MAX_DETAIL, slack);
        let near = follow_while(pts, images, reverse, |i, f| judge.add(i, f.d, values[i] + f.at(values)))?;
        Some((near, judge))
    };
    for &a in &candidates {
        let (s, co) = sin_cos(a);
        let mut u = P::new(co, s);
        // A first look, loose (the axis is not refined yet), stopped as soon as it fails. The
        // axes of an isotropic shape come from single points: always refined.
        let images: Vec<P> = pts.iter().map(|&p| mirror(p, c, u)).collect();
        let near = if isotropic {
            follow(pts, &images, true)
        } else {
            let Some((near, _)) = judged(&images, true, var, LOOSE) else { continue };
            near
        };
        // The principal axis of a noisy outline is a little tilted: refine it as the axis through
        // the centre and the outline point at arc length s0 that best maps s0 + t onto s0 − t
        // (golden section on s0 around the crossing of the first axis).
        let _ = &near;
        u = refine_axis(&lp, c, u);
        let images: Vec<P> = pts.iter().map(|&p| mirror(p, c, u)).collect();
        let Some((near, judge)) = judged(&images, true, var, 1.0) else { continue };
        if best.as_ref().is_none_or(|b| judge.total() < b.0) {
            let mut moved = pts.to_vec();
            let mut moved_var = var.to_vec();
            for i in (0..n).filter(|&i| !judge.detail[i]) {
                let (wp, wq) = (1.0 / var[i], 1.0 / near[i].at(var));
                moved[i] = (pts[i] * wp + mirror(near[i].p, c, u) * wq) * (1.0 / (wp + wq));
                moved_var[i] = 1.0 / (wp + wq);
            }
            best = Some((judge.total(), moved, moved_var, u));
        }
    }
    let (mut out, mut out_var, mirror_axis) = match best {
        Some((_, moved, moved_var, u)) => (moved, moved_var, Some(u)),
        None => (pts.to_vec(), var.to_vec(), None),
    };

    // Rotation: the highest order whose images all fit (3 and more only for an isotropic shape).
    let orders: Vec<u32> = if isotropic { (2..=MAX_ORDER).rev().collect() } else { vec![2] };
    let mut order = 1;
    for k in orders {
        let mut sum: Vec<P> = (0..n).map(|i| out[i] * (1.0 / out_var[i])).collect();
        let mut weight: Vec<f64> = out_var.iter().map(|v| 1.0 / v).collect();
        let mut detail_any = vec![false; n];
        let mut ok = true;
        for j in 1..k {
            let angle = std::f64::consts::TAU * f64::from(j) / f64::from(k);
            let images: Vec<P> = out.iter().map(|&p| rotate(p, c, angle)).collect();
            let mut judge = Judge::new(n, super::DEAD_ZONE * tau, MAX_DETAIL, 1.0);
            let values = &out_var;
            let Some(near) =
                follow_while(&out, &images, false, |i, f| judge.add(i, f.d, values[i] + f.at(values)))
            else {
                ok = false;
                break;
            };
            for i in 0..n {
                detail_any[i] |= judge.detail[i];
                let w = 1.0 / near[i].at(&out_var);
                sum[i] = sum[i] + rotate(near[i].p, c, -angle) * w;
                weight[i] += w;
            }
        }
        if ok {
            for i in (0..n).filter(|&i| !detail_any[i]) {
                out[i] = sum[i] * (1.0 / weight[i]);
                // Images of one outline are not independent (the same pixels
                // round them alike): the variance drops by half at most.
                out_var[i] = (1.0 / weight[i]).max(var[i] / 2.0);
            }
            order = k;
            break;
        }
    }
    if order == 1 && mirror_axis.is_none() {
        return None;
    }
    // The guide: the mirror axes, or a small circle at the centre of a rotation.
    let extent = pts.iter().map(|&p| (p - c).len()).fold(0.0, f64::max);
    let guide = match mirror_axis {
        Some(u) => (0..order.min(6))
            .map(|k| {
                let v = rotate(u, P::default(), std::f64::consts::PI * f64::from(k) / f64::from(order));
                crate::guide::segment(c - v * extent, c + v * extent)
            })
            .collect::<String>(),
        None => crate::guide::ellipse(c, 2.0, 2.0, 0.0),
    };
    let top = pts.iter().copied().min_by(|p, q| p.y.total_cmp(&q.y)).unwrap_or(c);
    if !guides.add(GuideKind::Symmetry, top, guide, true) {
        return None;
    }
    Some(Symmetric { pts: out, var: out_var, center: c, axis: mirror_axis, order })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::math::{cos, sin};

    /// A closed outline every 0.5 px along a polygon.
    fn outline(vertices: &[P]) -> Vec<P> {
        let mut out = Vec::new();
        for i in 0..vertices.len() {
            let (a, b) = (vertices[i], vertices[(i + 1) % vertices.len()]);
            let k = ((b - a).len() * 2.0).ceil() as usize;
            out.extend((0..k).map(|j| a + (b - a) * (j as f64 / k as f64)));
        }
        out
    }

    #[test]
    fn a_kite_is_made_symmetric_and_a_lopsided_quad_is_not() {
        // A kite, symmetric about a slanted axis, its points shaken a little.
        let axis = 0.3f64;
        let (s, c) = (sin(axis), cos(axis));
        let at = |x: f64, y: f64| P::new(100.0 + x * c - y * s, 100.0 + x * s + y * c);
        let kite = outline(&[at(-40.0, 0.0), at(0.0, -20.0), at(60.0, 0.0), at(0.0, 20.0)]);
        let shaken: Vec<P> = kite
            .iter()
            .enumerate()
            .map(|(i, &p)| p + P::new(0.0, if i % 3 == 0 { 0.05 } else { -0.03 }))
            .collect();
        let var = vec![0.01; shaken.len()];
        let mut guides = Guides::default();
        let sym = symmetrize(&shaken, &var, 0.0, &mut guides).expect("a kite is symmetric");
        // Every point's mirror image lies on the output outline.
        let u = P::new(c, s);
        let centre = AreaMoments::of(&sym.pts).expect("area").c;
        let images: Vec<P> = sym.pts.iter().map(|&p| mirror(p, centre, u)).collect();
        let worst = follow(&sym.pts, &images, true).iter().map(|x| x.d).fold(0.0, f64::max);
        assert!(worst < 0.05, "{worst}");
        let lopsided =
            outline(&[P::new(10.0, 10.0), P::new(90.0, 14.0), P::new(70.0, 60.0), P::new(20.0, 50.0)]);
        assert!(symmetrize(&lopsided, &vec![0.01; lopsided.len()], 0.0, &mut guides).is_none());
    }
}
