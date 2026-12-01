//! Weighted moments of a block of boundary points up to the fourth order, about a local origin,
//! moved to another origin by the binomial translation formulas (Pébay): the block moments of
//! docs/ALGORITHME.md §18.1 R6. A span is the union of the blocks between its nodes; its moments
//! are gathered about an origin inside it and centred on its own barycentre before use, so no
//! large sums are ever subtracted. They give the line cost (smallest eigenvalue of the scatter
//! matrix) and the Pratt circle (R11: Newton on the characteristic polynomial, from N. Chernov,
//! "Circular and Linear Regression", CRC 2010, written from the book), both in
//! O(1) per span.

use crate::fit::P;
use crate::num::sq;

/// Exponents (p, q) of the moments Σ w xᵖ yᵠ, p + q ≤ 4.
const ORDERS: [(usize, usize); 15] = [
    (0, 0),
    (1, 0),
    (0, 1),
    (2, 0),
    (1, 1),
    (0, 2),
    (3, 0),
    (2, 1),
    (1, 2),
    (0, 3),
    (4, 0),
    (3, 1),
    (2, 2),
    (1, 3),
    (0, 4),
];

fn index(p: usize, q: usize) -> usize {
    let n = p + q;
    n * (n + 1) / 2 + q
}

const BINOMIAL: [[f64; 5]; 5] = [
    [1.0, 0.0, 0.0, 0.0, 0.0],
    [1.0, 1.0, 0.0, 0.0, 0.0],
    [1.0, 2.0, 1.0, 0.0, 0.0],
    [1.0, 3.0, 3.0, 1.0, 0.0],
    [1.0, 4.0, 6.0, 4.0, 1.0],
];

/// Σ w xᵖ yᵠ (p + q ≤ 4) of points relative to `origin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moments {
    pub origin: P,
    pub s: [f64; 15],
}

/// A circle fitted to a span: centre, radius, and Σ w d² to first order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CircleFit {
    pub center: P,
    pub r: f64,
    pub cost: f64,
}

/// An ellipse fitted to a span (Halíř–Flusser) and Σ w d² to first order (Sampson).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EllipseFit {
    pub ellipse: crate::detect::fit::Ellipse,
    pub cost: f64,
    /// Distances by Sampson's approximation (M9).
    pub sampson: bool,
}

/// Below this ratio of its axes, an ellipse is too flat for the Sampson distance (M9).
const SAMPSON_FLAT: f64 = 0.2;

impl EllipseFit {
    /// Signed distance of `p` (positive outside): Sampson's first-order distance (M9), or
    /// Eberly's exact one for a flat ellipse or when [`EllipseFit::sampson`] is off.
    pub fn distance(&self, p: P) -> f64 {
        let e = &self.ellipse;
        if !self.sampson || e.b < SAMPSON_FLAT * e.a {
            return crate::detect::fit::ellipse_foot(e, (p.x, p.y)).0;
        }
        let (s, c) = crate::num::math::sin_cos(e.angle);
        let (dx, dy) = (p.x - e.c.0, p.y - e.c.1);
        let (u, v) = (c * dx + s * dy, -s * dx + c * dy);
        let (a2, b2) = (e.a * e.a, e.b * e.b);
        let q = u * u / a2 + v * v / b2 - 1.0;
        let g = 2.0 * (u * u / (a2 * a2) + v * v / (b2 * b2)).sqrt();
        if g > 0.0 { q / g } else { -e.b }
    }
}

/// A line fitted to a span: weighted centroid, unit direction, Σ w d².
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineFit {
    pub centroid: P,
    pub dir: P,
    pub cost: f64,
}

impl Moments {
    pub fn new(origin: P) -> Self {
        Moments { origin, s: [0.0; 15] }
    }

    /// Total weight.
    pub fn weight(&self) -> f64 {
        self.s[0]
    }

    pub fn add(&mut self, p: P, w: f64) {
        let (x, y) = (p.x - self.origin.x, p.y - self.origin.y);
        let xs = [1.0, x, x * x, x * x * x, sq(x * x)];
        let ys = [1.0, y, y * y, y * y * y, sq(y * y)];
        for (k, &(a, b)) in ORDERS.iter().enumerate() {
            self.s[k] += w * xs[a] * ys[b];
        }
    }

    /// The same moments about `origin`.
    #[must_use]
    pub fn moved(&self, origin: P) -> Moments {
        // Old coordinates x = x' + a with a = new origin − old origin... the points are fixed:
        // x' = x − a, so Σ w x'ᵖ y'ᵠ = Σ_i Σ_j C(p,i) C(q,j) (−a)^{p−i} (−b)^{q−j} S_ij.
        let (a, b) = (origin.x - self.origin.x, origin.y - self.origin.y);
        let pa = [1.0, -a, a * a, -a * a * a, sq(a * a)];
        let pb = [1.0, -b, b * b, -b * b * b, sq(b * b)];
        let mut s = [0.0; 15];
        for (k, &(p, q)) in ORDERS.iter().enumerate() {
            let mut sum = 0.0;
            for i in 0..=p {
                for j in 0..=q {
                    sum += BINOMIAL[p][i] * BINOMIAL[q][j] * pa[p - i] * pb[q - j] * self.s[index(i, j)];
                }
            }
            s[k] = sum;
        }
        Moments { origin, s }
    }

    /// Add `other` (moved to this origin).
    pub fn merge(&mut self, other: &Moments) {
        let o = if other.origin == self.origin { *other } else { other.moved(self.origin) };
        for (a, b) in self.s.iter_mut().zip(o.s) {
            *a += b;
        }
    }

    /// The moments about the weighted barycentre.
    #[must_use]
    pub fn centred(&self) -> Moments {
        let w = self.s[0];
        if w <= 0.0 {
            return *self;
        }
        let c = P::new(self.origin.x + self.s[1] / w, self.origin.y + self.s[2] / w);
        let mut m = self.moved(c);
        // Exactly zero by construction.
        m.s[1] = 0.0;
        m.s[2] = 0.0;
        m
    }

    /// Weighted total least-squares line (§10.1: λmin of the scatter matrix).
    pub fn line(&self) -> Option<LineFit> {
        let m = self.centred();
        let w = m.s[0];
        if w <= 0.0 {
            return None;
        }
        let (a, b, c) = (m.s[index(2, 0)], m.s[index(1, 1)], m.s[index(0, 2)]);
        let h = 0.5 * (a - c);
        let root = (h * h + b * b).sqrt();
        let lmax = f64::midpoint(a, c) + root;
        let lmin = (f64::midpoint(a, c) - root).max(0.0);
        let (vx, vy) = if a >= c { (lmax - c, b) } else { (b, lmax - a) };
        let len = (vx * vx + vy * vy).sqrt();
        let dir = if len > 0.0 && len.is_finite() { P::new(vx / len, vy / len) } else { P::new(1.0, 0.0) };
        Some(LineFit { centroid: m.origin, dir, cost: lmin })
    }

    /// Pratt circle (B² + C² − 4AD = 1), by Newton's method on the characteristic polynomial from
    /// 0 (Chernov's form, R11). Its algebraic residual d(1 + d/2r) is the geometric one to first
    /// order. `None` for a degenerate set (all points on a line, too few points).
    pub fn pratt(&self) -> Option<CircleFit> {
        let m = self.centred();
        let w = m.s[0];
        if w <= 0.0 {
            return None;
        }
        let mean = |p: usize, q: usize| m.s[index(p, q)] / w;
        let (mxx, myy, mxy) = (mean(2, 0), mean(0, 2), mean(1, 1));
        let mxz = mean(3, 0) + mean(1, 2);
        let myz = mean(2, 1) + mean(0, 3);
        let mzz = mean(4, 0) + 2.0 * mean(2, 2) + mean(0, 4);
        let mz = mxx + myy;
        let cov_xy = mxx * myy - mxy * mxy;
        let (xz_sq, yz_sq) = (mxz * mxz, myz * myz);
        let a2 = 4.0 * cov_xy - 3.0 * mz * mz - mzz;
        let a1 = mzz * mz + 4.0 * cov_xy * mz - xz_sq - yz_sq - mz * mz * mz;
        let a0 = xz_sq * myy + yz_sq * mxx - mzz * cov_xy - 2.0 * mxz * myz * mxy + mz * mz * cov_xy;
        let mut x = 0.0f64;
        let mut y = f64::MAX;
        for _ in 0..30 {
            let y_new = a0 + x * (a1 + x * (a2 + 4.0 * x * x));
            if y_new.abs() > y.abs() {
                break; // diverging: keep the last estimate
            }
            y = y_new;
            let dy = a1 + x * (2.0 * a2 + 16.0 * x * x);
            if dy == 0.0 || !dy.is_finite() {
                break;
            }
            let x_new = x - y / dy;
            if !x_new.is_finite() {
                break;
            }
            let done = (x_new - x).abs() <= 1e-14 * x_new.abs().max(1e-300);
            x = x_new.max(0.0);
            if done {
                break;
            }
        }
        let det = x * x - x * mz + cov_xy;
        if det.abs() < 1e-300 || !det.is_finite() {
            return None;
        }
        let cx = (mxz * (myy - x) - myz * mxy) / det / 2.0;
        let cy = (myz * (mxx - x) - mxz * mxy) / det / 2.0;
        let r2 = cx * cx + cy * cy + mz + 2.0 * x;
        if r2 <= 0.0 || !r2.is_finite() {
            return None;
        }
        Some(CircleFit {
            center: P::new(m.origin.x + cx, m.origin.y + cy),
            r: r2.sqrt(),
            cost: (w * x).max(0.0),
        })
    }
}

impl Moments {
    /// Halíř–Flusser ellipse (§6.4) from the moments, normalised by the RMS distance to the
    /// barycentre, and its residual to first order: the algebraic residual over the mean squared
    /// gradient of the conic (§10.1). `None` when the points are not on an ellipse.
    pub fn ellipse(&self) -> Option<EllipseFit> {
        let m = self.centred();
        let w = m.s[0];
        if w <= 0.0 {
            return None;
        }
        let rms = ((m.s[index(2, 0)] + m.s[index(0, 2)]) / w).sqrt();
        if !(rms > 0.0 && rms.is_finite()) {
            return None;
        }
        let sc = std::f64::consts::SQRT_2 / rms;
        let pow = [1.0, sc, sc * sc, sc * sc * sc, sq(sc * sc)];
        let n = |p: usize, q: usize| m.s[index(p, q)] * pow[p + q];
        let s1 = [[n(4, 0), n(3, 1), n(2, 2)], [n(3, 1), n(2, 2), n(1, 3)], [n(2, 2), n(1, 3), n(0, 4)]];
        let s2 = [[n(3, 0), n(2, 1), n(2, 0)], [n(2, 1), n(1, 2), n(1, 1)], [n(1, 2), n(0, 3), n(0, 2)]];
        let s3 = [[n(2, 0), n(1, 1), 0.0], [n(1, 1), n(0, 2), 0.0], [0.0, 0.0, w]];
        let (ellipse, k) =
            crate::detect::fit::halir_flusser_scatter(s1, s2, s3, sc, (m.origin.x, m.origin.y))?;
        let [a, b, c, d, e, f] = k;
        // kᵀ S k with S = [[S₁, S₂], [S₂ᵀ, S₃]].
        let (k1, k2) = ([a, b, c], [d, e, f]);
        let mut alg = 0.0;
        for i in 0..3 {
            for j in 0..3 {
                alg += k1[i] * s1[i][j] * k1[j] + 2.0 * k1[i] * s2[i][j] * k2[j] + k2[i] * s3[i][j] * k2[j];
            }
        }
        // Σ w |∇Q|², ∇Q = (2a x + b y + d, b x + 2c y + e), centred (Σ w x = Σ w y = 0).
        let (sxx, sxy, syy) = (n(2, 0), n(1, 1), n(0, 2));
        let grad = 4.0 * a * a * sxx
            + b * b * syy
            + 4.0 * a * b * sxy
            + d * d * w
            + b * b * sxx
            + 4.0 * c * c * syy
            + 4.0 * b * c * sxy
            + e * e * w;
        if grad <= 0.0 {
            return None;
        }
        let cost = (alg.max(0.0) / (grad / w)) / (sc * sc);
        cost.is_finite().then_some(EllipseFit { ellipse, cost, sampson: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::math::sin_cos;

    #[test]
    fn moved_moments_match_the_direct_sums_far_from_the_origin() {
        // Points far from the image origin: the block moments keep their precision.
        let pts: Vec<P> =
            (0..40).map(|i| P::new(3000.0 + f64::from(i) * 0.7, 2000.0 + 0.01 * f64::from(i * i))).collect();
        let mut a = Moments::new(pts[0]);
        let mut b = Moments::new(pts[20]);
        for (i, &p) in pts.iter().enumerate() {
            let w = 1.0 + f64::from(i as u32 % 3);
            if i < 20 {
                a.add(p, w);
            } else {
                b.add(p, w);
            }
        }
        let mut whole = Moments::new(pts[5]);
        for (i, &p) in pts.iter().enumerate() {
            whole.add(p, 1.0 + f64::from(i as u32 % 3));
        }
        a.merge(&b);
        let a = a.moved(pts[5]);
        for k in 0..15 {
            let tol = 1e-9 * whole.s[k].abs().max(1.0);
            assert!((a.s[k] - whole.s[k]).abs() <= tol, "{k}: {} {}", a.s[k], whole.s[k]);
        }
    }

    #[test]
    fn line_and_circle_costs_match_the_geometric_residual() {
        let mut rng = crate::num::rng::Pcg32::new(3, 9);
        let noise = |rng: &mut crate::num::rng::Pcg32| (rng.next_f64() - 0.5) * 0.2;
        // A noisy arc of 60° of radius 40 far from the origin.
        let (c, r) = (P::new(1500.0, 900.0), 40.0);
        let mut m = Moments::new(P::new(1500.0, 860.0));
        let mut pts = Vec::new();
        for i in 0..60 {
            let (s, co) = sin_cos(-1.6 + f64::from(i) * 0.0175);
            let rr = r + noise(&mut rng);
            let p = P::new(c.x + rr * co, c.y + rr * s);
            pts.push(p);
            m.add(p, 4.0);
        }
        let fit = m.pratt().expect("circle");
        assert!((fit.center - c).len() < 0.3 && (fit.r - r).abs() < 0.3, "{fit:?}");
        let geometric: f64 = pts.iter().map(|&p| 4.0 * sq((p - fit.center).len() - fit.r)).sum();
        assert!((fit.cost - geometric).abs() < 0.02 * geometric, "{} {}", fit.cost, geometric);
        // A noisy line.
        let mut m = Moments::new(P::new(0.0, 0.0));
        let mut pts = Vec::new();
        for i in 0..50 {
            let p = P::new(800.0 + f64::from(i), 300.0 + 0.3 * f64::from(i) + noise(&mut rng));
            pts.push(p);
            m.add(p, 2.0);
        }
        let line = m.line().expect("line");
        let n = P::new(-line.dir.y, line.dir.x);
        let direct: f64 = pts.iter().map(|&p| 2.0 * sq((p - line.centroid).dot(n))).sum();
        assert!((line.cost - direct).abs() < 1e-6 * direct.max(1e-9), "{} {}", line.cost, direct);
        // Collinear points: no circle, or a huge one.
        assert!(m.pratt().is_none_or(|c| c.r > 1e3));
    }

    #[test]
    fn ellipse_from_moments_matches_the_direct_fit() {
        // A noisy arc of 200° of an ellipse (a = 50, b = 25, 0.4 rad) far from the origin.
        let mut rng = crate::num::rng::Pcg32::new(5, 2);
        let e = crate::detect::fit::Ellipse { c: (2000.0, 1200.0), a: 50.0, b: 25.0, angle: 0.4 };
        let (sa, ca) = sin_cos(e.angle);
        let mut m = Moments::new(P::new(2010.0, 1190.0));
        let mut pts = Vec::new();
        for i in 0..120 {
            let (s, c) = sin_cos(-1.0 + f64::from(i) * 0.029);
            let jitter = (rng.next_f64() - 0.5) * 0.1;
            let (u, v) = ((e.a + jitter) * c, (e.b + jitter) * s);
            let p = P::new(e.c.0 + ca * u - sa * v, e.c.1 + sa * u + ca * v);
            pts.push((p.x, p.y));
            m.add(p, 3.0);
        }
        let fit = m.ellipse().expect("ellipse");
        let direct = crate::detect::fit::halir_flusser(&pts, &vec![3.0; pts.len()]).expect("direct");
        let f = fit.ellipse;
        assert!((f.c.0 - direct.c.0).abs() < 0.05 && (f.c.1 - direct.c.1).abs() < 0.05, "{f:?} {direct:?}");
        assert!((f.a - e.a).abs() < 0.2 && (f.b - e.b).abs() < 0.2, "{f:?}");
        let geometric = crate::detect::fit::ellipse_cost(&f, &pts, &vec![3.0; pts.len()]);
        assert!((fit.cost - geometric).abs() < 0.1 * geometric, "{} {}", fit.cost, geometric);
    }
}
