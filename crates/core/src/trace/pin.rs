//! The joint fit of stage H (docs/ALGORITHME.md §10.5) where it is a constraint eliminated by
//! parametrization: a line or an arc whose end is a fixed point of the boundary (a corner, a
//! junction, the end of a span) is refitted through that point, instead of being linked to it by a
//! short straight join.

use super::moments::{CircleFit, LineFit};
use crate::fit::P;
use crate::num::sq;

/// \[budget] Gauss–Newton iterations of a pinned circle.
const CIRCLE_STEPS: usize = 8;

/// The weighted total least-squares line through `a` (and `b`): (line, Σ w d²).
pub(crate) fn line_through(pts: &[P], w: &[f64], a: P, b: Option<P>) -> Option<LineFit> {
    let dir = if let Some(b) = b {
        let d = b - a;
        if d.len() <= 1e-9 {
            return None;
        }
        d.normalized_or_x()
    } else {
        // Scatter about the fixed point: the line through it of least Σ w d².
        let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
        for (p, &wi) in pts.iter().zip(w) {
            let d = *p - a;
            sxx += wi * d.x * d.x;
            sxy += wi * d.x * d.y;
            syy += wi * d.y * d.y;
        }
        let h = 0.5 * (sxx - syy);
        let root = (h * h + sxy * sxy).sqrt();
        let lmax = f64::midpoint(sxx, syy) + root;
        let (vx, vy) = if sxx >= syy { (lmax - syy, sxy) } else { (sxy, lmax - sxx) };
        let len = (vx * vx + vy * vy).sqrt();
        if !(len > 0.0 && len.is_finite()) {
            return None;
        }
        P::new(vx / len, vy / len)
    };
    let n = P::new(-dir.y, dir.x);
    let cost = pts.iter().zip(w).map(|(p, wi)| wi * sq((*p - a).dot(n))).sum();
    Some(LineFit { centroid: a, dir, cost })
}

/// The circle through `a` (and `b`) nearest to `init` in the least-squares sense (Gauss–Newton
/// on the geometric distances, from the free circle): (circle, Σ w d²).
pub(crate) fn circle_through(pts: &[P], w: &[f64], init: CircleFit, a: P, b: Option<P>) -> Option<CircleFit> {
    let cost = |c: P| -> f64 {
        let r = (c - a).len();
        pts.iter().zip(w).map(|(p, wi)| wi * sq((*p - c).len() - r)).sum()
    };
    let mut c = init.center;
    if let Some(b) = b {
        // Centre on the bisector of ab: c = m + s·n, one parameter.
        let m = (a + b) * 0.5;
        let d = b - a;
        if d.len() <= 1e-9 {
            return None;
        }
        let n = P::new(-d.y, d.x).normalized_or_x();
        let mut s = (c - m).dot(n);
        let mut f = cost(m + n * s);
        for _ in 0..CIRCLE_STEPS {
            let c0 = m + n * s;
            let r = (c0 - a).len().max(1e-12);
            let (mut jtj, mut jtr) = (0.0, 0.0);
            for (p, &wi) in pts.iter().zip(w) {
                let q = *p - c0;
                let l = q.len().max(1e-12);
                // d = |p − c| − |c − a|; ∂d/∂s = −(q/l)·n − ((c − a)/r)·n.
                let g = -(q * (1.0 / l)).dot(n) - ((c0 - a) * (1.0 / r)).dot(n);
                jtj += wi * g * g;
                jtr += wi * g * (l - r);
            }
            if jtj <= 0.0 {
                break;
            }
            let ns = s - jtr / jtj;
            let nf = cost(m + n * ns);
            if nf.is_nan() || nf >= f {
                break;
            }
            s = ns;
            f = nf;
        }
        c = m + n * s;
    } else {
        let mut f = cost(c);
        for _ in 0..CIRCLE_STEPS {
            let r = (c - a).len().max(1e-12);
            let ua = (c - a) * (1.0 / r);
            let mut m = [[0.0; 2]; 2];
            let mut v = [0.0; 2];
            for (p, &wi) in pts.iter().zip(w) {
                let q = *p - c;
                let l = q.len().max(1e-12);
                let g = [-q.x / l - ua.x, -q.y / l - ua.y];
                let d = l - r;
                for i in 0..2 {
                    v[i] += wi * g[i] * d;
                    for j in 0..2 {
                        m[i][j] += wi * g[i] * g[j];
                    }
                }
            }
            let Some(dx) = crate::detect::fit::solve(m, [-v[0], -v[1]]) else { break };
            let nc = P::new(c.x + dx[0], c.y + dx[1]);
            let nf = cost(nc);
            if nf.is_nan() || nf >= f {
                break;
            }
            c = nc;
            f = nf;
        }
    }
    let r = (c - a).len();
    let f = cost(c);
    (r.is_finite() && r > 0.0 && f.is_finite()).then_some(CircleFit { center: c, r, cost: f })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::math::sin_cos;

    #[test]
    fn pinned_fits_pass_through_their_points() {
        let pts: Vec<P> = (0..30).map(|i| P::new(f64::from(i), 0.1 * f64::from(i % 2))).collect();
        let w = vec![1.0; pts.len()];
        let a = P::new(-0.5, 0.3);
        let l = line_through(&pts, &w, a, None).expect("a line");
        assert!((l.centroid - a).len() < 1e-12 && l.dir.x.abs() > 0.99, "{l:?}");
        let arc: Vec<P> = (0..40)
            .map(|i| {
                let (s, c) = sin_cos(f64::from(i) * 0.04);
                P::new(10.0 + 20.0 * c, 5.0 + 20.0 * s)
            })
            .collect();
        let w = vec![1.0; arc.len()];
        let init = CircleFit { center: P::new(10.3, 5.2), r: 19.8, cost: 0.0 };
        let a = arc[0] + P::new(0.2, 0.0);
        let c = circle_through(&arc, &w, init, a, None).expect("a circle");
        assert!(((c.center - a).len() - c.r).abs() < 1e-9 && c.cost < 0.5, "{c:?}");
        let b = arc[39];
        let c = circle_through(&arc, &w, init, arc[0], Some(b)).expect("a circle");
        assert!((c.r - 20.0).abs() < 1e-6 && (c.center - P::new(10.0, 5.0)).len() < 1e-6, "{c:?}");
    }
}
