//! Fits of the primitives of stage D (docs/ALGORITHME.md §6): weighted total least squares
//! lines, circles (Hyper, then Levenberg–Marquardt in Chernov's parametrisation), ellipses
//! (Halíř–Flusser with guards, then a geometric refinement on Eberly's point–ellipse distance)
//! and the straight–arc–straight composite of a fillet (§6.3).
//!
//! Sources: Al-Sharadqah & Chernov 2009 (Hyper), Chernov & Lesort 2005 (parametrisation),
//! Halíř & Flusser 1998, Eberly "Distance from a point to an ellipse" (Geometric Tools, Boost
//! licence; see `THIRD_PARTY.md`). Written from the papers; all in f64.

use crate::num::math::{atan2, sin_cos};
use crate::num::sq;

pub type Pt = (f64, f64);

fn dot(a: Pt, b: Pt) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}

fn norm(a: Pt) -> f64 {
    (a.0 * a.0 + a.1 * a.1).sqrt()
}

/// Weighted first and centred second moments of points, updated one point at a time (weighted
/// Welford) or merged (Chan): no difference of large sums (§18.1, R6).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Moments {
    pub w: f64,
    pub mx: f64,
    pub my: f64,
    pub cxx: f64,
    pub cxy: f64,
    pub cyy: f64,
}

/// A line fitted by weighted total least squares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    /// Weighted centroid.
    pub c: Pt,
    /// Unit direction (sign arbitrary; callers orient it).
    pub t: Pt,
    /// Σ w d²: the weighted residual (χ² units when w = 1/v).
    pub j: f64,
    /// Σ w s², s the abscissa along the line from the centroid.
    pub spread: f64,
    pub w: f64,
}

impl Line {
    /// Unit normal (t rotated by +90°).
    pub fn n(&self) -> Pt {
        (-self.t.1, self.t.0)
    }

    /// Signed distance of `p` to the line, along [`Line::n`].
    pub fn distance(&self, p: Pt) -> f64 {
        dot(sub(p, self.c), self.n())
    }

    /// Orthogonal projection of `p` on the line.
    pub fn project(&self, p: Pt) -> Pt {
        let s = dot(sub(p, self.c), self.t);
        (self.c.0 + s * self.t.0, self.c.1 + s * self.t.1)
    }

    /// The same line with its direction reversed if it points against `d`.
    #[must_use]
    pub fn oriented(mut self, d: Pt) -> Self {
        if dot(self.t, d) < 0.0 {
            self.t = (-self.t.0, -self.t.1);
        }
        self
    }
}

impl Moments {
    pub fn add(&mut self, x: f64, y: f64, w: f64) {
        let nw = self.w + w;
        if nw <= 0.0 {
            return;
        }
        let (dx, dy) = (x - self.mx, y - self.my);
        self.mx += dx * w / nw;
        self.my += dy * w / nw;
        self.cxx += w * dx * (x - self.mx);
        self.cxy += w * dx * (y - self.my);
        self.cyy += w * dy * (y - self.my);
        self.w = nw;
    }

    #[must_use]
    pub fn merge(&self, o: &Moments) -> Moments {
        if self.w <= 0.0 {
            return *o;
        }
        if o.w <= 0.0 {
            return *self;
        }
        let w = self.w + o.w;
        let (dx, dy) = (o.mx - self.mx, o.my - self.my);
        let f = self.w * o.w / w;
        Moments {
            w,
            mx: self.mx + dx * o.w / w,
            my: self.my + dy * o.w / w,
            cxx: self.cxx + o.cxx + dx * dx * f,
            cxy: self.cxy + o.cxy + dx * dy * f,
            cyy: self.cyy + o.cyy + dy * dy * f,
        }
    }

    /// Total least squares line: direction = eigenvector of the largest eigenvalue of the
    /// scatter matrix (stable closed form, §14.7).
    pub fn line(&self) -> Option<Line> {
        if self.w <= 0.0 {
            return None;
        }
        let (a, b, c) = (self.cxx, self.cxy, self.cyy);
        let h = 0.5 * (a - c);
        let root = (h * h + b * b).sqrt();
        let (lmax, lmin) = (f64::midpoint(a, c) + root, f64::midpoint(a, c) - root);
        // Eigenvector of λmax from the better conditioned of its two expressions.
        let (vx, vy) = if a >= c { (lmax - c, b) } else { (b, lmax - a) };
        let len = (vx * vx + vy * vy).sqrt();
        let t = if len > 0.0 && len.is_finite() { (vx / len, vy / len) } else { (1.0, 0.0) };
        Some(Line { c: (self.mx, self.my), t, j: lmin.max(0.0), spread: lmax.max(0.0), w: self.w })
    }
}

/// Solve the symmetric positive system `a x = b` (n ≤ 5) by Gaussian elimination with partial
/// pivoting. `None` if singular.
pub fn solve<const N: usize>(mut a: [[f64; N]; N], mut b: [f64; N]) -> Option<[f64; N]> {
    for k in 0..N {
        let mut p = k;
        for i in k + 1..N {
            if a[i][k].abs() > a[p][k].abs() {
                p = i;
            }
        }
        if a[p][k].abs() < 1e-300 || !a[p][k].is_finite() {
            return None;
        }
        a.swap(k, p);
        b.swap(k, p);
        for i in k + 1..N {
            let f = a[i][k] / a[k][k];
            for j in k..N {
                a[i][j] -= f * a[k][j];
            }
            b[i] -= f * b[k];
        }
    }
    let mut x = [0.0; N];
    for k in (0..N).rev() {
        let mut s = b[k];
        for j in k + 1..N {
            s -= a[k][j] * x[j];
        }
        x[k] = s / a[k][k];
    }
    Some(x)
}

/// Inverse of a small matrix (`None` if singular).
pub fn invert<const N: usize>(a: [[f64; N]; N]) -> Option<[[f64; N]; N]> {
    let mut out = [[0.0; N]; N];
    for col in 0..N {
        let mut e = [0.0; N];
        e[col] = 1.0;
        let x = solve(a, e)?;
        for row in 0..N {
            out[row][col] = x[row];
        }
    }
    Some(out)
}

/// A circle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    pub c: Pt,
    pub r: f64,
}

impl Circle {
    /// Signed distance of `p` (positive outside).
    pub fn distance(&self, p: Pt) -> f64 {
        norm(sub(p, self.c)) - self.r
    }
}

fn weighted_mean(points: &[Pt], w: &[f64]) -> Option<(Pt, f64)> {
    let sw: f64 = w.iter().sum();
    if points.len() < 3 || sw <= 0.0 {
        return None;
    }
    let mx = points.iter().zip(w).map(|(p, w)| p.0 * w).sum::<f64>() / sw;
    let my = points.iter().zip(w).map(|(p, w)| p.1 * w).sum::<f64>() / sw;
    Some(((mx, my), sw))
}

/// Centred moments used by the algebraic circle fits.
#[derive(Debug, Clone, Copy)]
struct CircleMoments {
    xx: f64,
    yy: f64,
    xy: f64,
    xz: f64,
    yz: f64,
    zz: f64,
}

fn circle_moments(points: &[Pt], w: &[f64], m: Pt, sw: f64) -> CircleMoments {
    let mut c = CircleMoments { xx: 0.0, yy: 0.0, xy: 0.0, xz: 0.0, yz: 0.0, zz: 0.0 };
    for (p, &wi) in points.iter().zip(w) {
        let (x, y) = (p.0 - m.0, p.1 - m.1);
        let z = x * x + y * y;
        c.xx += wi * x * x;
        c.yy += wi * y * y;
        c.xy += wi * x * y;
        c.xz += wi * x * z;
        c.yz += wi * y * z;
        c.zz += wi * z * z;
    }
    for v in [&mut c.xx, &mut c.yy, &mut c.xy, &mut c.xz, &mut c.yz, &mut c.zz] {
        *v /= sw;
    }
    c
}

/// Coefficients (a0, a1, a2) of the characteristic polynomial of the Hyper fit,
/// P(η) = a0 + a1 η + a2 η² + 4 η⁴ ∝ det(M − η N) on centred data.
fn hyper_polynomial(c: &CircleMoments) -> (f64, f64, f64) {
    let mz = c.xx + c.yy;
    let cov = c.xx * c.yy - c.xy * c.xy;
    let var_z = c.zz - mz * mz;
    let a2 = 4.0 * cov - 3.0 * mz * mz - c.zz;
    let a1 = var_z * mz + 4.0 * cov * mz - c.xz * c.xz - c.yz * c.yz;
    let a0 = c.xz * (c.xz * c.yy - c.yz * c.xy) + c.yz * (c.yz * c.xx - c.xz * c.xy) - var_z * cov;
    (a0, a1, a2)
}

/// Hyper algebraic circle fit (Al-Sharadqah & Chernov 2009): the smallest non-negative root of
/// the characteristic polynomial, by Newton's method from 0 (Chernov's scheme, R11).
#[allow(clippy::float_cmp)] // Newton stops when the iterate no longer changes, exactly
pub fn hyper(points: &[Pt], w: &[f64]) -> Option<Circle> {
    let (m, sw) = weighted_mean(points, w)?;
    let c = circle_moments(points, w, m, sw);
    let (a0, a1, a2) = hyper_polynomial(&c);
    let (mut x, mut y) = (0.0f64, a0);
    for _ in 0..99 {
        let dy = a1 + x * (2.0 * a2 + 16.0 * x * x);
        if dy == 0.0 {
            break;
        }
        let nx = x - y / dy;
        if nx == x || !nx.is_finite() {
            break;
        }
        let ny = a0 + nx * (a1 + nx * (a2 + 4.0 * nx * nx));
        if ny.abs() >= y.abs() {
            break;
        }
        x = nx;
        y = ny;
    }
    let mz = c.xx + c.yy;
    let det = x * x - x * mz + c.xx * c.yy - c.xy * c.xy;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let cx = (c.xz * (c.yy - x) - c.yz * c.xy) / det / 2.0;
    let cy = (c.yz * (c.xx - x) - c.xz * c.xy) / det / 2.0;
    let r2 = cx * cx + cy * cy + mz - 2.0 * x;
    (r2 > 0.0 && r2.is_finite()).then(|| Circle { c: (cx + m.0, cy + m.1), r: r2.sqrt() })
}

/// Geometric distance to the circle A(x²+y²) + Bx + Cy + D = 0 with B² + C² − 4AD = 1, written
/// without cancellation (Chernov & Lesort 2005): d = 2P/(1 + √(1 + 4AP)).
fn chernov_distance(p: [f64; 3], q: Pt) -> f64 {
    let [a, d, theta] = p;
    let s = (1.0 + 4.0 * a * d).max(0.0).sqrt();
    let (st, ct) = sin_cos(theta);
    let pp = a * (q.0 * q.0 + q.1 * q.1) + s * ct * q.0 + s * st * q.1 + d;
    let root = (1.0 + 4.0 * a * pp).max(0.0).sqrt();
    2.0 * pp / (1.0 + root)
}

/// The distance of [`chernov_distance`] and its gradient with respect to (A, D, θ), analytic:
/// P = A z + s (x cos θ + y sin θ) + D with s = √(1 + 4AD), R = √(1 + 4AP), d = 2P/(1 + R).
fn chernov_gradient(p: [f64; 3], q: Pt) -> (f64, [f64; 3]) {
    let [a, d, theta] = p;
    let s = (1.0 + 4.0 * a * d).max(1e-300).sqrt();
    let (st, ct) = sin_cos(theta);
    let u = q.0 * ct + q.1 * st;
    let z = q.0 * q.0 + q.1 * q.1;
    let pp = a * z + s * u + d;
    let r = (1.0 + 4.0 * a * pp).max(1e-300).sqrt();
    let dist = 2.0 * pp / (1.0 + r);
    // ∂d/∂P at fixed A, and the explicit dependence of R on A.
    let dd_dp = (2.0 * (1.0 + r) - 2.0 * pp * 2.0 * a / r) / sq(1.0 + r);
    let dd_da_explicit = -4.0 * pp * pp / (r * sq(1.0 + r));
    let wrt_a = z + 2.0 * d / s * u;
    let wrt_d = 1.0 + 2.0 * a / s * u;
    let wrt_theta = s * (-q.0 * st + q.1 * ct);
    (dist, [dd_dp * wrt_a + dd_da_explicit, dd_dp * wrt_d, dd_dp * wrt_theta])
}

/// Levenberg–Marquardt on Σ w d² in Chernov's parametrisation (A, D, θ), which stays well
/// conditioned up to the straight-line limit A → 0 (§6.4). The origin is a data point, so the
/// circle passes near it and √(1 + 4AD) ≈ 1. Returns the circle and Σ w d², or `None` when the
/// best fit is a line (|A| too small for a radius under `max_radius`).
pub fn refine_circle(points: &[Pt], w: &[f64], init: Circle, max_radius: f64) -> Option<(Circle, f64)> {
    if points.len() < 3 {
        return None;
    }
    let o = points[points.len() / 2];
    let q: Vec<Pt> = points.iter().map(|p| sub(*p, o)).collect();
    let a = 1.0 / (2.0 * init.r);
    let (cx, cy) = (init.c.0 - o.0, init.c.1 - o.1);
    let (b, c) = (-2.0 * a * cx, -2.0 * a * cy);
    let d = a * (cx * cx + cy * cy - init.r * init.r);
    let mut p = [a, d, atan2(c, b)];
    let cost = |p: &[f64; 3]| q.iter().zip(w).map(|(q, w)| w * sq(chernov_distance(*p, *q))).sum::<f64>();
    let mut f = cost(&p);
    let mut mu = 1e-3;
    for _ in 0..30 {
        let mut jtj = [[0.0; 3]; 3];
        let mut jtr = [0.0; 3];
        for (qi, &wi) in q.iter().zip(w) {
            let (r0, g) = chernov_gradient(p, *qi);
            for i in 0..3 {
                jtr[i] += wi * g[i] * r0;
                for j in 0..3 {
                    jtj[i][j] += wi * g[i] * g[j];
                }
            }
        }
        let mut improved = false;
        for _ in 0..8 {
            let mut m = jtj;
            for (i, row) in m.iter_mut().enumerate() {
                row[i] += mu * jtj[i][i].max(1e-300);
            }
            let Some(delta) = solve(m, jtr.map(|v| -v)) else { break };
            let np = [p[0] + delta[0], p[1] + delta[1], p[2] + delta[2]];
            let nf = cost(&np);
            if nf.is_finite() && nf < f {
                let small = (f - nf) <= 1e-12 * f;
                p = np;
                f = nf;
                mu = (mu * 0.1).max(1e-12);
                improved = !small;
                break;
            }
            mu *= 10.0;
        }
        if !improved {
            break;
        }
    }
    let [a, d, theta] = p;
    if a.abs() < 1.0 / (2.0 * max_radius) {
        return None;
    }
    let s = (1.0 + 4.0 * a * d).max(0.0).sqrt();
    let (st, ct) = sin_cos(theta);
    let c = (o.0 - s * ct / (2.0 * a), o.1 - s * st / (2.0 * a));
    let circle = Circle { c, r: 1.0 / (2.0 * a.abs()) };
    let j = points.iter().zip(w).map(|(p, w)| w * sq(circle.distance(*p))).sum();
    Some((circle, j))
}

/// Covariance of (cx, cy, r) of a geometric circle fit, (JᵀWJ)⁻¹ · `κ_c`.
pub fn circle_covariance(points: &[Pt], w: &[f64], circle: Circle, kappa: f64) -> Option<[[f64; 3]; 3]> {
    let mut m = [[0.0; 3]; 3];
    for (p, &wi) in points.iter().zip(w) {
        let d = sub(*p, circle.c);
        let l = norm(d).max(1e-12);
        let g = [-d.0 / l, -d.1 / l, -1.0];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += wi * g[i] * g[j];
            }
        }
    }
    invert(m).map(|inv| inv.map(|row| row.map(|v| v * kappa)))
}

/// An ellipse: centre, semi-axes, direction of the `a` axis (radians).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ellipse {
    pub c: Pt,
    pub a: f64,
    pub b: f64,
    pub angle: f64,
}

/// Real roots of x³ + p2 x² + p1 x + p0 (stable trigonometric / Cardano forms).
fn cubic_roots(p2: f64, p1: f64, p0: f64) -> Vec<f64> {
    let q = (3.0 * p1 - p2 * p2) / 9.0;
    let r = (9.0 * p2 * p1 - 27.0 * p0 - 2.0 * p2 * p2 * p2) / 54.0;
    let disc = q * q * q + r * r;
    let shift = p2 / 3.0;
    if disc > 0.0 {
        let s = disc.sqrt();
        let cbrt = crate::num::math::cbrt;
        vec![cbrt(r + s) + cbrt(r - s) - shift]
    } else {
        let mq = (-q).max(0.0);
        let rho = mq.sqrt();
        if rho == 0.0 {
            return vec![-shift];
        }
        let cos_arg = (r / (rho * rho * rho)).clamp(-1.0, 1.0);
        let t = crate::num::math::acos(cos_arg);
        let two = 2.0 * rho;
        let third = 2.0 * std::f64::consts::PI / 3.0;
        vec![
            two * crate::num::math::cos(t / 3.0) - shift,
            two * crate::num::math::cos(t / 3.0 + third) - shift,
            two * crate::num::math::cos(t / 3.0 + 2.0 * third) - shift,
        ]
    }
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// Conic coefficients (A, B, C, D, E, F) of A x² + B xy + C y² + D x + E y + F = 0 → ellipse.
pub fn conic_to_ellipse(k: [f64; 6]) -> Option<Ellipse> {
    let [a, b, c, d, e, f] = k;
    let det = 4.0 * a * c - b * b;
    if det <= 0.0 || !det.is_finite() {
        return None;
    }
    let x0 = (b * e - 2.0 * c * d) / det;
    let y0 = (b * d - 2.0 * a * e) / det;
    let f0 = a * x0 * x0 + b * x0 * y0 + c * y0 * y0 + d * x0 + e * y0 + f;
    let h = 0.5 * (a - c);
    let root = (h * h + 0.25 * b * b).sqrt();
    let (l1, l2) = (f64::midpoint(a, c) - root, f64::midpoint(a, c) + root);
    let (s1, s2) = (-f0 / l1, -f0 / l2);
    if s1 <= 0.0 || s2 <= 0.0 || !s1.is_finite() || !s2.is_finite() {
        return None;
    }
    // Eigenvector of the smaller eigenvalue l1 (the major axis) of [[a, b/2], [b/2, c]].
    let (vx, vy) = if a <= c { (c - l1, -0.5 * b) } else { (-0.5 * b, a - l1) };
    let angle = if vx == 0.0 && vy == 0.0 { 0.0 } else { atan2(vy, vx) };
    Some(Ellipse { c: (x0, y0), a: s1.sqrt(), b: s2.sqrt(), angle })
}

/// Halíř & Flusser 1998 direct ellipse fit, after Hartley normalisation, with the guards of §6.4:
/// singular S₃ or no eigenvector with 4ac − b² > 0 → `None` (the caller falls back on the circle).
pub fn halir_flusser(points: &[Pt], w: &[f64]) -> Option<Ellipse> {
    let (m, sw) = weighted_mean(points, w)?;
    if points.len() < 6 {
        return None;
    }
    let mean_dist = points.iter().zip(w).map(|(p, w)| w * norm(sub(*p, m))).sum::<f64>() / sw;
    if mean_dist <= 0.0 {
        return None;
    }
    let s = std::f64::consts::SQRT_2 / mean_dist;
    let (mut s1, mut s2, mut s3) = ([[0.0; 3]; 3], [[0.0; 3]; 3], [[0.0; 3]; 3]);
    for (p, &wi) in points.iter().zip(w) {
        let (x, y) = ((p.0 - m.0) * s, (p.1 - m.1) * s);
        let d1 = [x * x, x * y, y * y];
        let d2 = [x, y, 1.0];
        for i in 0..3 {
            for j in 0..3 {
                s1[i][j] += wi * d1[i] * d1[j];
                s2[i][j] += wi * d1[i] * d2[j];
                s3[i][j] += wi * d2[i] * d2[j];
            }
        }
    }
    halir_flusser_scatter(s1, s2, s3, s, m).map(|(e, _)| e)
}

/// Halíř & Flusser from the scatter matrices of the points normalised by `x' = s (x − m)`:
/// S₁ = Σ w d₁d₁ᵀ, S₂ = Σ w d₁d₂ᵀ, S₃ = Σ w d₂d₂ᵀ with d₁ = (x'², x'y', y'²), d₂ = (x', y', 1).
/// Returns the ellipse and the conic (a₁, a₂) in normalised coordinates.
pub fn halir_flusser_scatter(
    s1: [[f64; 3]; 3],
    s2: [[f64; 3]; 3],
    s3: [[f64; 3]; 3],
    s: f64,
    m: Pt,
) -> Option<(Ellipse, [f64; 6])> {
    let s3i = invert(s3)?;
    // T = −S₃⁻¹ S₂ᵀ.
    let mut t = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            t[i][j] = -(0..3).map(|k| s3i[i][k] * s2[j][k]).sum::<f64>();
        }
    }
    let mut mm = s1;
    for i in 0..3 {
        for j in 0..3 {
            mm[i][j] += (0..3).map(|k| s2[i][k] * t[k][j]).sum::<f64>();
        }
    }
    // Premultiply by C₁⁻¹ = [[0, 0, ½], [0, −1, 0], [½, 0, 0]].
    let me = [mm[2].map(|v| 0.5 * v), mm[1].map(|v| -v), mm[0].map(|v| 0.5 * v)];
    let tr = me[0][0] + me[1][1] + me[2][2];
    let c1 = me[0][0] * me[1][1] - me[0][1] * me[1][0] + me[0][0] * me[2][2] - me[0][2] * me[2][0]
        + me[1][1] * me[2][2]
        - me[1][2] * me[2][1];
    let det = me[0][0] * (me[1][1] * me[2][2] - me[1][2] * me[2][1])
        - me[0][1] * (me[1][0] * me[2][2] - me[1][2] * me[2][0])
        + me[0][2] * (me[1][0] * me[2][1] - me[1][1] * me[2][0]);
    let mut best: Option<([f64; 3], f64)> = None;
    for lam in cubic_roots(-tr, c1, -det) {
        let rows: Vec<[f64; 3]> = (0..3)
            .map(|i| {
                let mut r = me[i];
                r[i] -= lam;
                r
            })
            .collect();
        // Eigenvector: the largest cross product of two rows of (M − λI).
        let mut v = [0.0; 3];
        let mut vn = 0.0;
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            let c = cross3(rows[i], rows[j]);
            let n = c[0] * c[0] + c[1] * c[1] + c[2] * c[2];
            if n > vn {
                vn = n;
                v = c;
            }
        }
        if vn <= 0.0 {
            continue;
        }
        let cond = 4.0 * v[0] * v[2] - v[1] * v[1];
        if cond > 0.0 && best.is_none_or(|(_, l)| lam.abs() < l) {
            best = Some((v, lam.abs()));
        }
    }
    let (a1, _) = best?;
    let a2: [f64; 3] = std::array::from_fn(|i| (0..3).map(|k| t[i][k] * a1[k]).sum());
    // Back to image coordinates: x' = s (x − mx).
    let [a, b, c] = a1.map(|v| v * s * s);
    let (d, e, f) = (a2[0] * s, a2[1] * s, a2[2]);
    let (mx, my) = m;
    let k = [
        a,
        b,
        c,
        -2.0 * a * mx - b * my + d,
        -b * mx - 2.0 * c * my + e,
        a * mx * mx + b * mx * my + c * my * my - d * mx - e * my + f,
    ];
    conic_to_ellipse(k).map(|e| (e, [a1[0], a1[1], a1[2], a2[0], a2[1], a2[2]]))
}

/// Eberly's root of F(s) = (r0 z0/(s + r0))² + (z1/(s + 1))² − 1 by guaranteed bisection.
#[allow(clippy::float_cmp)] // the bisection stops when the midpoint is an end, exactly
fn eberly_root(r0: f64, z0: f64, z1: f64, g: f64) -> f64 {
    let n0 = r0 * z0;
    let mut s0 = z1 - 1.0;
    let mut s1 = if g < 0.0 { 0.0 } else { (n0 * n0 + z1 * z1).sqrt() - 1.0 };
    let mut s = 0.0;
    for _ in 0..200 {
        s = f64::midpoint(s0, s1);
        if s == s0 || s == s1 {
            break;
        }
        let (a, b) = (n0 / (s + r0), z1 / (s + 1.0));
        let v = a * a + b * b - 1.0;
        if v > 0.0 {
            s0 = s;
        } else if v < 0.0 {
            s1 = s;
        } else {
            break;
        }
    }
    s
}

/// Closest point of the axis-aligned ellipse x²/e0² + y²/e1² = 1 (e0 ≥ e1 > 0) to (y0, y1),
/// both ≥ 0 (Eberly).
fn eberly_first_quadrant(e0: f64, e1: f64, y0: f64, y1: f64) -> Pt {
    if y1 > 0.0 {
        if y0 > 0.0 {
            let (z0, z1) = (y0 / e0, y1 / e1);
            let g = z0 * z0 + z1 * z1 - 1.0;
            if g == 0.0 {
                return (y0, y1);
            }
            let r0 = (e0 / e1) * (e0 / e1);
            let sb = eberly_root(r0, z0, z1, g);
            (r0 * y0 / (sb + r0), y1 / (sb + 1.0))
        } else {
            (0.0, e1)
        }
    } else {
        let (numer, denom) = (e0 * y0, e0 * e0 - e1 * e1);
        if numer < denom {
            let x = numer / denom;
            (e0 * x, e1 * (1.0 - x * x).max(0.0).sqrt())
        } else {
            (e0, 0.0)
        }
    }
}

/// Foot point of `p` on the ellipse: signed distance (positive outside), the foot point in the
/// ellipse frame (u along `a`, v along `b`) and the outward unit normal in image coordinates.
pub fn ellipse_foot(e: &Ellipse, p: Pt) -> (f64, Pt, Pt) {
    let (s, c) = sin_cos(e.angle);
    let d = sub(p, e.c);
    let (u, v) = (c * d.0 + s * d.1, -s * d.0 + c * d.1);
    let (au, av) = (u.abs(), v.abs());
    let (x0, x1) = if e.a >= e.b {
        eberly_first_quadrant(e.a, e.b, au, av)
    } else {
        let (q1, q0) = eberly_first_quadrant(e.b, e.a, av, au);
        (q0, q1)
    };
    let (fu, fv) = (x0.copysign(u), x1.copysign(v));
    // Normal of the ellipse at the foot point, in the frame then rotated back.
    let (gu, gv) = (fu / (e.a * e.a), fv / (e.b * e.b));
    let gl = (gu * gu + gv * gv).sqrt().max(1e-300);
    let (nu, nv) = (gu / gl, gv / gl);
    let n = (c * nu - s * nv, s * nu + c * nv);
    let inside = (u / e.a) * (u / e.a) + (v / e.b) * (v / e.b) < 1.0;
    let dist = ((u - fu) * (u - fu) + (v - fv) * (v - fv)).sqrt();
    (if inside { -dist } else { dist }, (fu, fv), n)
}

/// Gradient of the signed distance with respect to (cx, cy, a, b, angle), at the foot point.
pub(crate) fn ellipse_gradient(e: &Ellipse, foot: Pt, n: Pt) -> [f64; 5] {
    let (s, c) = sin_cos(e.angle);
    let (cphi, sphi) = (foot.0 / e.a, foot.1 / e.b);
    // ∂q/∂β for the foot point at fixed parameter φ; ∂d/∂β = −nᵀ ∂q/∂β.
    let da = (c * cphi, s * cphi);
    let db = (-s * sphi, c * sphi);
    let dt = (-s * foot.0 - c * foot.1, c * foot.0 - s * foot.1);
    [-n.0, -n.1, -dot(n, da), -dot(n, db), -dot(n, dt)]
}

/// Σ w d² of the points to the ellipse (Eberly distances).
pub fn ellipse_cost(e: &Ellipse, points: &[Pt], w: &[f64]) -> f64 {
    points.iter().zip(w).map(|(p, w)| w * sq(ellipse_foot(e, *p).0)).sum()
}

/// Geometric refinement of an ellipse (Levenberg–Marquardt on the Eberly distances, analytic
/// Jacobian). Returns the ellipse, Σ w d² and the normal matrix `JᵀWJ`.
pub fn refine_ellipse(points: &[Pt], w: &[f64], init: Ellipse) -> (Ellipse, f64, [[f64; 5]; 5]) {
    let mut e = init;
    let mut f = ellipse_cost(&e, points, w);
    let mut mu = 1e-3;
    let normal = |e: &Ellipse| {
        let mut jtj = [[0.0; 5]; 5];
        let mut jtr = [0.0; 5];
        for (p, &wi) in points.iter().zip(w) {
            let (d, foot, n) = ellipse_foot(e, *p);
            let g = ellipse_gradient(e, foot, n);
            for i in 0..5 {
                jtr[i] += wi * g[i] * d;
                for j in 0..5 {
                    jtj[i][j] += wi * g[i] * g[j];
                }
            }
        }
        (jtj, jtr)
    };
    for _ in 0..30 {
        let (jtj, jtr) = normal(&e);
        let mut improved = false;
        for _ in 0..8 {
            let mut m = jtj;
            for (i, row) in m.iter_mut().enumerate() {
                row[i] += mu * jtj[i][i].max(1e-300);
            }
            let Some(dx) = solve(m, jtr.map(|v| -v)) else { break };
            let ne = Ellipse {
                c: (e.c.0 + dx[0], e.c.1 + dx[1]),
                a: e.a + dx[2],
                b: e.b + dx[3],
                angle: e.angle + dx[4],
            };
            if ne.a <= 0.0 || ne.b <= 0.0 {
                mu *= 10.0;
                continue;
            }
            let nf = ellipse_cost(&ne, points, w);
            if nf.is_finite() && nf < f {
                let small = (f - nf) <= 1e-12 * f;
                e = ne;
                f = nf;
                mu = (mu * 0.1).max(1e-12);
                improved = !small;
                break;
            }
            mu *= 10.0;
        }
        if !improved {
            break;
        }
    }
    // Canonical form: a ≥ b, angle in [0, π).
    if e.b > e.a {
        std::mem::swap(&mut e.a, &mut e.b);
        e.angle += std::f64::consts::FRAC_PI_2;
    }
    e.angle = e.angle.rem_euclid(std::f64::consts::PI);
    let (jtj, _) = normal(&e);
    (e, f, jtj)
}

/// The straight–arc–straight composite of a corner (§6.3): vertex `v`, unit directions `u1`,
/// `u2` of the two branches away from the vertex, arc of radius `r` tangent to both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Composite {
    pub v: Pt,
    pub u1: Pt,
    pub u2: Pt,
}

impl Composite {
    /// Wedge angle φ between the branches, in (0, π).
    pub fn angle(&self) -> f64 {
        let cross = (self.u1.0 * self.u2.1 - self.u1.1 * self.u2.0).abs();
        atan2(cross, dot(self.u1, self.u2))
    }

    /// Tangent points and centre of the arc of radius `r`.
    pub fn fillet(&self, r: f64) -> (Pt, Pt, Pt) {
        let half = 0.5 * self.angle();
        let (sh, ch) = sin_cos(half);
        let t = r * ch / sh.max(1e-12);
        let bis = (self.u1.0 + self.u2.0, self.u1.1 + self.u2.1);
        let bl = norm(bis).max(1e-12);
        let k = r / sh.max(1e-12);
        (
            (self.v.0 + t * self.u1.0, self.v.1 + t * self.u1.1),
            (self.v.0 + t * self.u2.0, self.v.1 + t * self.u2.1),
            (self.v.0 + k * bis.0 / bl, self.v.1 + k * bis.1 / bl),
        )
    }

    /// Distance of `p` to the composite with radius `r`.
    pub fn distance(&self, p: Pt, r: f64) -> f64 {
        let (t1, t2, c) = self.fillet(r);
        let ray = |t: Pt, u: Pt| {
            let d = sub(p, t);
            if dot(d, u) >= 0.0 { (d.0 * u.1 - d.1 * u.0).abs() } else { norm(d) }
        };
        let mut best = ray(t1, self.u1).min(ray(t2, self.u2));
        if r > 0.0 {
            // Within the arc's sector: the sector seen from the centre between the tangent points
            // (the short way round), i.e. on the far side of both tangent normals.
            let (a, b, q) = (sub(t1, c), sub(t2, c), sub(p, c));
            let cross = |x: Pt, y: Pt| x.0 * y.1 - x.1 * y.0;
            let s = cross(a, b).signum();
            if cross(a, q) * s >= 0.0 && cross(q, b) * s >= 0.0 {
                best = best.min((norm(q) - r).abs());
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::math::sin_cos;

    #[test]
    fn line_moments_fit_and_merge() {
        let pts: Vec<Pt> = (0..20).map(|k| (10.0 + f64::from(k), 5.0 + 0.5 * f64::from(k))).collect();
        let mut m = Moments::default();
        for p in &pts {
            m.add(p.0, p.1, 2.0);
        }
        let l = m.line().expect("line").oriented((1.0, 0.0));
        assert!(l.j < 1e-9);
        assert!((l.t.1 / l.t.0 - 0.5).abs() < 1e-12);
        let (mut a, mut b) = (Moments::default(), Moments::default());
        for p in &pts[..7] {
            a.add(p.0, p.1, 2.0);
        }
        for p in &pts[7..] {
            b.add(p.0, p.1, 2.0);
        }
        let u = a.merge(&b);
        assert!((u.cxx - m.cxx).abs() < 1e-9 && (u.cxy - m.cxy).abs() < 1e-9 && (u.mx - m.mx).abs() < 1e-12);
    }

    fn arc(c: Pt, r: f64, a0: f64, a1: f64, n: usize, wobble: f64) -> Vec<Pt> {
        (0..n)
            .map(|k| {
                let t = a0 + (a1 - a0) * k as f64 / (n - 1) as f64;
                let (s, co) = sin_cos(t);
                let rr = r + wobble * if k % 2 == 0 { 1.0 } else { -1.0 };
                (c.0 + rr * co, c.1 + rr * s)
            })
            .collect()
    }

    #[test]
    fn hyper_polynomial_is_the_characteristic_polynomial() {
        let pts = arc((3.0, -2.0), 7.0, 0.2, 2.0, 30, 0.05);
        let w = vec![1.0; pts.len()];
        let (m, sw) = weighted_mean(&pts, &w).expect("mean");
        let c = circle_moments(&pts, &w, m, sw);
        let (a0, a1, a2) = hyper_polynomial(&c);
        let mz = c.xx + c.yy;
        let det4 = |eta: f64| {
            let mm = [
                [c.zz - 8.0 * mz * eta, c.xz, c.yz, mz - 2.0 * eta],
                [c.xz, c.xx - eta, c.xy, 0.0],
                [c.yz, c.xy, c.yy - eta, 0.0],
                [mz - 2.0 * eta, 0.0, 0.0, 1.0],
            ];
            det(mm)
        };
        let poly = |e: f64| a0 + e * (a1 + e * (a2 + 4.0 * e * e));
        let ratios: Vec<f64> = [0.3, 1.1, -0.7, 2.5].iter().map(|&e| det4(e) / poly(e)).collect();
        for r in &ratios {
            assert!((r / ratios[0] - 1.0).abs() < 1e-6, "{ratios:?}");
        }
    }

    #[test]
    fn chernov_gradient_matches_differences() {
        let p = [0.03, -0.4, 0.7];
        for q in [(1.0, 2.0), (-3.0, 0.5), (10.0, -7.0)] {
            let (d, g) = chernov_gradient(p, q);
            assert!((d - chernov_distance(p, q)).abs() < 1e-14);
            for k in 0..3 {
                let h = 1e-6;
                let (mut hi, mut lo) = (p, p);
                hi[k] += h;
                lo[k] -= h;
                let num = (chernov_distance(hi, q) - chernov_distance(lo, q)) / (2.0 * h);
                assert!((num - g[k]).abs() < 1e-6 * num.abs().max(1.0), "{k}: {num} {}", g[k]);
            }
        }
    }

    #[test]
    fn circle_fits_recover_the_circle() {
        let pts = arc((40.5, 31.25), 17.0, -0.4, 1.4, 40, 0.0);
        let w = vec![1.0; pts.len()];
        let h = hyper(&pts, &w).expect("hyper");
        assert!((h.c.0 - 40.5).abs() < 1e-8 && (h.r - 17.0).abs() < 1e-8, "{h:?}");
        let noisy = arc((40.5, 31.25), 17.0, -0.4, 1.4, 40, 0.05);
        let init = hyper(&noisy, &w).expect("hyper");
        let (c, j) = refine_circle(&noisy, &w, init, 1e5).expect("lm");
        assert!((c.c.0 - 40.5).abs() < 0.05 && (c.r - 17.0).abs() < 0.05, "{c:?}");
        assert!(j <= init_cost(&noisy, &w, init) + 1e-12);
        // A straight run is not a circle.
        let line: Vec<Pt> = (0..30).map(|k| (f64::from(k), 2.0)).collect();
        let lw = vec![1.0; 30];
        if let Some(h) = hyper(&line, &lw) {
            assert!(refine_circle(&line, &lw, h, 1e4).is_none());
        }
        let cov = circle_covariance(&noisy, &w, c, 1.0).expect("cov");
        assert!(cov[2][2] > 0.0);
    }

    fn det<const N: usize>(mut a: [[f64; N]; N]) -> f64 {
        let mut d = 1.0;
        for k in 0..N {
            let p = (k..N).max_by(|&i, &j| a[i][k].abs().total_cmp(&a[j][k].abs())).expect("rows");
            if p != k {
                a.swap(k, p);
                d = -d;
            }
            d *= a[k][k];
            for i in k + 1..N {
                let f = a[i][k] / a[k][k];
                for j in k..N {
                    a[i][j] -= f * a[k][j];
                }
            }
        }
        d
    }

    fn init_cost(p: &[Pt], w: &[f64], c: Circle) -> f64 {
        p.iter().zip(w).map(|(p, w)| w * sq(c.distance(*p))).sum()
    }

    fn ellipse_points(e: &Ellipse, t0: f64, t1: f64, n: usize) -> Vec<Pt> {
        let (s, c) = sin_cos(e.angle);
        (0..n)
            .map(|k| {
                let t = t0 + (t1 - t0) * k as f64 / n as f64;
                let (st, ct) = sin_cos(t);
                let (x, y) = (e.a * ct, e.b * st);
                (e.c.0 + c * x - s * y, e.c.1 + s * x + c * y)
            })
            .collect()
    }

    #[test]
    fn ellipse_fits_and_distance() {
        let truth = Ellipse { c: (60.3, 41.7), a: 30.0, b: 14.0, angle: 0.6 };
        let pts = ellipse_points(&truth, 0.3, 4.6, 120);
        let w = vec![1.0; pts.len()];
        let e = halir_flusser(&pts, &w).expect("fit");
        assert!(
            (e.c.0 - 60.3).abs() < 1e-6 && (e.a - 30.0).abs() < 1e-6 && (e.b - 14.0).abs() < 1e-6,
            "{e:?}"
        );
        assert!(
            ((e.angle - 0.6).rem_euclid(std::f64::consts::PI))
                .min(std::f64::consts::PI - (e.angle - 0.6).rem_euclid(std::f64::consts::PI))
                < 1e-6
        );
        // Eberly distance against a dense sampling.
        let dense = ellipse_points(&truth, 0.0, 2.0 * std::f64::consts::PI, 200_000);
        for p in [(60.0, 80.0), (100.0, 41.0), (61.0, 42.0), (45.0, 30.0), (90.3, 41.7)] {
            let (d, _, _) = ellipse_foot(&truth, p);
            let brute = dense.iter().map(|q| norm(sub(p, *q))).fold(f64::INFINITY, f64::min);
            assert!((d.abs() - brute).abs() < 1e-3, "{p:?}: {d} vs {brute}");
        }
        // Refinement from a perturbed start.
        let start = Ellipse { c: (61.0, 41.0), a: 28.0, b: 15.0, angle: 0.5 };
        let (r, j, _) = refine_ellipse(&pts, &w, start);
        assert!(j < 1e-12 && (r.a - 30.0).abs() < 1e-6 && (r.angle - 0.6).abs() < 1e-6, "{r:?} {j}");
    }

    #[test]
    fn composite_distance() {
        let c = Composite { v: (0.0, 0.0), u1: (1.0, 0.0), u2: (0.0, 1.0) };
        assert!((c.angle() - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        let (t1, t2, ctr) = c.fillet(2.0);
        assert!((t1.0 - 2.0).abs() < 1e-12 && (t2.1 - 2.0).abs() < 1e-12 && (ctr.0 - 2.0).abs() < 1e-12);
        assert!((c.distance((5.0, 0.3), 2.0) - 0.3).abs() < 1e-12);
        // On the arc.
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let on = (2.0 - 2.0 * s, 2.0 - 2.0 * s);
        assert!(c.distance(on, 2.0) < 1e-12);
        assert!((c.distance(on, 0.0) - on.0).abs() < 1e-12);
    }
}
