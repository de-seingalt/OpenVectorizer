//! Whole shapes: a closed boundary that follows a circle or an ellipse is replaced by the exact
//! shape (four cubic quarter arcs).
//!
//! Ellipses use the direct least-squares fit of Fitzgibbon et al., in the numerically stable form
//! of Halíř & Flusser; circles the algebraic (Kåsa) fit. The circle wins when it fits about as
//! well (one parameter set less to get wrong).

use crate::fit::{Curve, P, Seg};
use crate::num::math::{acos, atan2, cbrt, cos, hypot, pow, sin_cos, tan};
use crate::num::{cube, sq};

/// Largest distance (px) from a boundary point to the shape, and largest RMS distance, for the
/// geometry setting g: 0.6 and 0.22 at g = 0.5.
fn round_tolerance(g: f64) -> (f64, f64) {
    (0.3 + 0.6 * g, 0.1 + 0.24 * g)
}
/// \[taste] The shape's perimeter must match the outline's length within this fraction.
const PERIMETER_SLACK: f64 = 0.15;
/// \[numeric] Smallest semi-axis (px) and most elongated ratio considered.
const MIN_AXIS: f64 = 2.0;
const MAX_RATIO: f64 = 12.0;
/// \[taste] A circle is preferred while its RMS error stays within this of the ellipse's.
const CIRCLE_BONUS: f64 = 0.04;
/// \[definition] Cubic handle length of a quarter arc, relative to the radius.
const KAPPA: f64 = 0.552_284_749_830_793_6;

/// Center, semi-axes (a along `angle`, b across) and rotation of an ellipse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ellipse {
    pub center: P,
    pub a: f64,
    pub b: f64,
    pub angle: f64,
}

impl Ellipse {
    /// Approximate distance from `p` to the ellipse (accurate near it).
    pub fn distance(&self, p: P) -> f64 {
        let (s, c) = sin_cos(self.angle);
        let d = p - self.center;
        let (u, v) = (d.x * c + d.y * s, -d.x * s + d.y * c);
        // First-order (Sampson) distance: |f| / |∇f| with f = (u/a)² + (v/b)² − 1.
        let f = sq(u / self.a) + sq(v / self.b) - 1.0;
        let grad = hypot(2.0 * u / (self.a * self.a), 2.0 * v / (self.b * self.b));
        if grad < 1e-12 { self.b } else { f.abs() / grad }
    }

    fn at(&self, t: f64) -> (P, P) {
        let (s, c) = sin_cos(self.angle);
        let (st, ct) = sin_cos(t);
        let rot = |x: f64, y: f64| P::new(x * c - y * s, x * s + y * c);
        (self.center + rot(self.a * ct, self.b * st), rot(-self.a * st, self.b * ct))
    }

    /// The point of the ellipse nearest to `p` (radial estimate refined by Newton steps).
    pub fn nearest(&self, p: P) -> P {
        let (s, c) = sin_cos(self.angle);
        let d = p - self.center;
        let (u, v) = (d.x * c + d.y * s, -d.x * s + d.y * c);
        let mut t = self.param(p);
        for _ in 0..6 {
            // Minimize |E(t) − q|²: f(t) = (E − q)·E', f'(t) = E'·E' + (E − q)·E''.
            let (st, ct) = sin_cos(t);
            let (ex, ey) = (self.a * ct - u, self.b * st - v);
            let (dx, dy) = (-self.a * st, self.b * ct);
            let (ddx, ddy) = (-self.a * ct, -self.b * st);
            let f = ex * dx + ey * dy;
            let df = dx * dx + dy * dy + ex * ddx + ey * ddy;
            if df.abs() < 1e-12 {
                break;
            }
            t -= f / df;
        }
        self.at(t).0
    }

    /// Parameter of the point of the ellipse nearest (radially) to `p`.
    fn param(&self, p: P) -> f64 {
        let (s, c) = sin_cos(self.angle);
        let d = p - self.center;
        let (u, v) = (d.x * c + d.y * s, -d.x * s + d.y * c);
        atan2(v / self.b, u / self.a)
    }

    /// The part of the ellipse from `from` to `to` (points near it) whose length best matches
    /// `length` (the boundary it replaces): of the two ways round, the one that boundary
    /// takes. Cubics of at most a quarter turn; the curve starts and ends exactly at `from`
    /// and `to`.
    pub fn arc(&self, from: P, to: P, length: f64) -> Curve {
        let tau = std::f64::consts::TAU;
        let (t0, t1) = (self.param(from), self.param(to));
        let up = (t1 - t0).rem_euclid(tau);
        // Arc length of a parameter sweep, from a few chords.
        let along = |sweep: f64| {
            let k = 32;
            (0..k)
                .map(|i| {
                    let (a, b) = (
                        t0 + sweep * f64::from(i) / f64::from(k),
                        t0 + sweep * f64::from(i + 1) / f64::from(k),
                    );
                    (self.at(b).0 - self.at(a).0).len()
                })
                .sum::<f64>()
        };
        let (forward, backward) = (up, up - tau);
        let sweep = if (along(forward) - length).abs() <= (along(backward) - length).abs() {
            forward
        } else {
            backward
        };
        self.sweep_curve(from, to, t0, sweep)
    }

    /// The part of the ellipse from `from` to `to` that passes by `via` (points near it).
    pub fn arc_through(&self, from: P, via: P, to: P) -> Curve {
        let tau = std::f64::consts::TAU;
        let (t0, t1, tm) = (self.param(from), self.param(to), self.param(via));
        let up = (t1 - t0).rem_euclid(tau);
        let sweep = if (tm - t0).rem_euclid(tau) <= up { up } else { up - tau };
        self.sweep_curve(from, to, t0, sweep)
    }

    /// Cubics of at most a quarter turn from parameter `t0` over `sweep`, pinned on `from` and
    /// `to`.
    fn sweep_curve(&self, from: P, to: P, t0: f64, sweep: f64) -> Curve {
        let pieces = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0);
        let step = sweep / pieces;
        let k = 4.0 / 3.0 * tan(step / 4.0);
        let count = pieces as usize;
        let segs = (0..count)
            .map(|i| {
                let (p0, d0) = self.at(t0 + step * i as f64);
                let (p3, d3) = self.at(t0 + step * (i + 1) as f64);
                // Pin the ends on the given points (they are within the fit tolerance).
                let (shift0, shift3) = (
                    if i == 0 { from - p0 } else { P::default() },
                    if i + 1 == count { to - p3 } else { P::default() },
                );
                Seg::Cubic(p0 + shift0 + d0 * k, p3 + shift3 - d3 * k, p3 + shift3)
            })
            .collect();
        Curve { start: from, segs }
    }

    /// The ellipse as four cubics, traversed in the direction of increasing parameter, or the
    /// reverse when `reverse`.
    pub fn curve(&self, reverse: bool) -> Curve {
        let quarter = std::f64::consts::FRAC_PI_2;
        let (start, _) = self.at(0.0);
        let segs = (0..4)
            .map(|k| {
                let (p0, d0) = self.at(f64::from(k) * quarter);
                let (p3, d3) = self.at(f64::from(k + 1) * quarter);
                Seg::Cubic(p0 + d0 * KAPPA, p3 - d3 * KAPPA, p3)
            })
            .collect();
        let curve = Curve { start, segs };
        if reverse { curve.reversed() } else { curve }
    }
}

/// The circle or ellipse that `pts` (a closed boundary) follows, if any, and whether the
/// boundary runs against its parametrization.
pub fn fit_round(pts: &[P], g: f64, rel: f64) -> Option<(Ellipse, bool)> {
    let (max_err, rms_err) = round_tolerance(g);
    let outline: f64 = (0..pts.len()).map(|i| (pts[(i + 1) % pts.len()] - pts[i]).len()).sum();
    if g <= 0.0 || pts.len() < 12 {
        return None;
    }
    let score = |e: &Ellipse| {
        let d: Vec<f64> = pts.iter().map(|&p| e.distance(p)).collect();
        let max = d.iter().copied().fold(0.0, f64::max);
        let rms = (d.iter().map(|x| x * x).sum::<f64>() / d.len() as f64).sqrt();
        (max, rms)
    };
    let ok = |e: &Ellipse, (max, rms): (f64, f64)| {
        // A closed outline goes all the way round its shape: their perimeters agree (a small
        // speck must not be "a stretch of a huge circle").
        let perimeter =
            std::f64::consts::PI * (3.0 * (e.a + e.b) - ((3.0 * e.a + e.b) * (e.a + 3.0 * e.b)).sqrt());
        let round_trip = (perimeter / outline - 1.0).abs() <= PERIMETER_SLACK;
        // Larger outlines may stray a little more (Scale setting; size from the outline itself).
        let extra = rel * outline / std::f64::consts::TAU;
        round_trip
            && e.b >= MIN_AXIS
            && e.a / e.b <= MAX_RATIO
            && max <= max_err + extra
            && rms <= rms_err + 0.4 * extra
    };
    let circle = fit_circle(pts).map(|(center, r)| Ellipse { center, a: r, b: r, angle: 0.0 });
    let ellipse = fit_ellipse(pts);
    let circle = circle.map(|e| (e, score(&e))).filter(|(e, s)| ok(e, *s));
    let ellipse = ellipse.map(|e| (e, score(&e))).filter(|(e, s)| ok(e, *s));
    let best = match (circle, ellipse) {
        (Some(c), Some(e)) => Some(if c.1.1 <= e.1.1 + CIRCLE_BONUS { c } else { e }),
        (c, e) => c.or(e),
    }?;
    // The parametrization turns from the a axis toward the b axis: positive shoelace area.
    let n = pts.len();
    let area: f64 = (0..n).map(|i| pts[i].x * pts[(i + 1) % n].y - pts[(i + 1) % n].x * pts[i].y).sum();
    Some((best.0, area < 0.0))
}

/// Algebraic (Kåsa) circle fit: (center, radius).
pub fn fit_circle(pts: &[P]) -> Option<(P, f64)> {
    let k = 1.0 / pts.len() as f64;
    let c = pts.iter().fold(P::default(), |a, &p| a + p) * k;
    // Centered coordinates: minimize Σ (x² + y² + D x + E y + F)².
    let mut m = [[0.0; 3]; 3];
    let mut rhs = [0.0; 3];
    for &p in pts {
        let (x, y) = (p.x - c.x, p.y - c.y);
        let row = [x, y, 1.0];
        let z = x * x + y * y;
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += row[i] * row[j];
            }
            rhs[i] -= row[i] * z;
        }
    }
    let [d, e, f] = solve3(m, rhs)?;
    let r2 = (d * d + e * e) / 4.0 - f;
    (r2 > 0.0).then(|| (c + P::new(-d / 2.0, -e / 2.0), r2.sqrt()))
}

/// Direct least-squares ellipse fit (Fitzgibbon; Halíř & Flusser formulation).
pub fn fit_ellipse(pts: &[P]) -> Option<Ellipse> {
    // Normalize: centroid at the origin, mean distance 1.
    let k = 1.0 / pts.len() as f64;
    let c = pts.iter().fold(P::default(), |a, &p| a + p) * k;
    let s = pts.iter().map(|&p| (p - c).len()).sum::<f64>() * k;
    if s < 1e-9 {
        return None;
    }
    let mut s1 = [[0.0; 3]; 3];
    let mut s2 = [[0.0; 3]; 3];
    let mut s3 = [[0.0; 3]; 3];
    for &p in pts {
        let (x, y) = ((p.x - c.x) / s, (p.y - c.y) / s);
        let d1 = [x * x, x * y, y * y];
        let d2 = [x, y, 1.0];
        for i in 0..3 {
            for j in 0..3 {
                s1[i][j] += d1[i] * d1[j];
                s2[i][j] += d1[i] * d2[j];
                s3[i][j] += d2[i] * d2[j];
            }
        }
    }
    // T = −S3⁻¹ S2ᵀ (column by column), M = S1 + S2 T.
    let mut t = [[0.0; 3]; 3];
    for col in 0..3 {
        let rhs = [-s2[col][0], -s2[col][1], -s2[col][2]];
        let x = solve3(s3, rhs)?;
        for row in 0..3 {
            t[row][col] = x[row];
        }
    }
    let mut m = s1;
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] += (0..3).map(|k| s2[i][k] * t[k][j]).sum::<f64>();
        }
    }
    // Premultiply by C1⁻¹ = [[0, 0, ½], [0, −1, 0], [½, 0, 0]].
    let m = [
        [m[2][0] / 2.0, m[2][1] / 2.0, m[2][2] / 2.0],
        [-m[1][0], -m[1][1], -m[1][2]],
        [m[0][0] / 2.0, m[0][1] / 2.0, m[0][2] / 2.0],
    ];
    let a1 = eigenvectors3(m).into_iter().find(|v| 4.0 * v[0] * v[2] - v[1] * v[1] > 0.0)?;
    let a2: [f64; 3] = std::array::from_fn(|i| (0..3).map(|j| t[i][j] * a1[j]).sum());
    let (qa, qb, qc, qd, qe, qf) = (a1[0], a1[1], a1[2], a2[0], a2[1], a2[2]);

    // Conic → center, axes, angle (normalized coordinates).
    let den = qb * qb - 4.0 * qa * qc;
    if den >= 0.0 {
        return None;
    }
    let x0 = (2.0 * qc * qd - qb * qe) / den;
    let y0 = (2.0 * qa * qe - qb * qd) / den;
    let f0 = qf + f64::midpoint(qd * x0, qe * y0);
    // Eigen-decomposition of [[A, B/2], [B/2, C]].
    let (h, half_b) = (f64::midpoint(qa, qc), qb / 2.0);
    let r = hypot((qa - qc) / 2.0, half_b);
    let (l1, l2) = (h - r, h + r);
    // Direction of the eigenvector of l1: (B/2, l1 − A), or an axis when B ≈ 0.
    let angle = if half_b.abs() > 1e-12 {
        atan2(l1 - qa, half_b)
    } else if qa <= qc {
        0.0
    } else {
        std::f64::consts::FRAC_PI_2
    };
    let (ax2, bx2) = (-f0 / l1, -f0 / l2);
    if ax2 <= 0.0 || bx2 <= 0.0 {
        return None;
    }
    let (a, b) = (ax2.sqrt() * s, bx2.sqrt() * s);
    let center = c + P::new(x0, y0) * s;
    // Keep a as the major axis.
    Some(if a >= b {
        Ellipse { center, a, b, angle }
    } else {
        Ellipse { center, a: b, b: a, angle: angle + std::f64::consts::FRAC_PI_2 }
    })
}

/// A closed boundary as a function of arc length.
pub struct Loop {
    pts: Vec<P>,
    /// Cumulative length at each point (cum[0] = 0), total length last.
    cum: Vec<f64>,
}

impl Loop {
    pub fn new(pts: &[P]) -> Self {
        let n = pts.len();
        let mut cum = vec![0.0; n + 1];
        for i in 0..n {
            cum[i + 1] = cum[i] + (pts[(i + 1) % n] - pts[i]).len();
        }
        Loop { pts: pts.to_vec(), cum }
    }
    pub fn length(&self) -> f64 {
        self.cum[self.pts.len()]
    }
    /// Point at arc length `s` (any real; wraps around).
    pub fn at(&self, s: f64) -> P {
        let n = self.pts.len();
        let s = s.rem_euclid(self.length());
        let i = self.cum.partition_point(|&c| c <= s).clamp(1, n) - 1;
        let seg = self.cum[i + 1] - self.cum[i];
        let t = if seg > 1e-12 { (s - self.cum[i]) / seg } else { 0.0 };
        self.pts[i] + (self.pts[(i + 1) % n] - self.pts[i]) * t
    }
}

impl Ellipse {
    /// Topmost point: the guide key (concentric shapes share a center, not a top).
    pub fn top(&self) -> P {
        let (s, c) = sin_cos(self.angle);
        let half_height = (self.a * self.a * s * s + self.b * self.b * c * c).sqrt();
        self.center - P::new(0.0, half_height)
    }

    /// Circle or ellipse guide.
    pub fn kind(&self) -> crate::guide::GuideKind {
        if (self.a - self.b).abs() < 1e-9 {
            crate::guide::GuideKind::Circle
        } else {
            crate::guide::GuideKind::Ellipse
        }
    }

    /// Path data drawing the ellipse.
    pub fn guide(&self) -> String {
        crate::guide::ellipse(self.center, self.a, self.b, self.angle)
    }
}

/// Solve m·x = rhs (Cramer's rule).
fn solve3(m: [[f64; 3]; 3], rhs: [f64; 3]) -> Option<[f64; 3]> {
    let det3 = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let det = det3(m);
    let scale = m.iter().flatten().fold(0.0f64, |a, v| a.max(v.abs()));
    if det.abs() <= 1e-12 * cube(scale) {
        return None;
    }
    Some(std::array::from_fn(|col| {
        let mut mm = m;
        for (row, v) in mm.iter_mut().zip(rhs) {
            row[col] = v;
        }
        det3(mm) / det
    }))
}

/// Eigenvectors of the real eigenvalues of a 3×3 matrix.
fn eigenvectors3(m: [[f64; 3]; 3]) -> Vec<[f64; 3]> {
    // Characteristic polynomial λ³ + a λ² + b λ + c.
    let tr = m[0][0] + m[1][1] + m[2][2];
    let minors = m[0][0] * m[1][1] - m[0][1] * m[1][0] + m[0][0] * m[2][2] - m[0][2] * m[2][0]
        + m[1][1] * m[2][2]
        - m[1][2] * m[2][1];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let roots = cubic_roots(-tr, minors, -det);
    let cross = |u: [f64; 3], v: [f64; 3]| {
        [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]]
    };
    let norm2 = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>();
    roots
        .into_iter()
        .filter_map(|l| {
            let r: [[f64; 3]; 3] =
                std::array::from_fn(|i| std::array::from_fn(|j| m[i][j] - if i == j { l } else { 0.0 }));
            [cross(r[0], r[1]), cross(r[0], r[2]), cross(r[1], r[2])]
                .into_iter()
                .max_by(|a, b| norm2(*a).total_cmp(&norm2(*b)))
                .filter(|v| norm2(*v) > 1e-24)
        })
        .collect()
}

/// Real roots of x³ + a x² + b x + c.
fn cubic_roots(a: f64, b: f64, c: f64) -> Vec<f64> {
    let q = (a * a - 3.0 * b) / 9.0;
    let r = (2.0 * a * a * a - 9.0 * a * b + 27.0 * c) / 54.0;
    if r * r < q * q * q {
        let theta = acos((r / pow(q, 1.5)).clamp(-1.0, 1.0));
        let sq = -2.0 * q.sqrt();
        let tau = std::f64::consts::TAU;
        (0..3).map(|k| sq * cos((theta + tau * f64::from(k)) / 3.0) - a / 3.0).collect()
    } else {
        let big = -r.signum() * cbrt(r.abs() + (r * r - q * q * q).sqrt());
        let small = if big == 0.0 { 0.0 } else { q / big };
        vec![big + small - a / 3.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::math::sin;

    fn ellipse_pts(e: &Ellipse, n: usize, noise: f64) -> Vec<P> {
        (0..n)
            .map(|i| {
                let t = i as f64 / n as f64 * std::f64::consts::TAU;
                let (p, d) = e.at(t);
                // Alternate ±noise along the normal.
                let normal = P::new(d.y, -d.x) * (1.0 / d.len());
                p + normal * if i % 2 == 0 { noise } else { -noise }
            })
            .collect()
    }

    #[test]
    fn recovers_a_rotated_ellipse() {
        let e = Ellipse { center: P::new(210.0, 100.0), a: 50.0, b: 22.0, angle: -0.26 };
        let (fit, _) = fit_round(&ellipse_pts(&e, 300, 0.2), 0.5, 0.0).expect("ellipse");
        assert!((fit.center - e.center).len() < 0.1, "{fit:?}");
        assert!((fit.a - e.a).abs() < 0.2 && (fit.b - e.b).abs() < 0.2, "{fit:?}");
        assert!(sin(fit.angle - e.angle).abs() < 0.01, "{fit:?}");
    }

    #[test]
    fn prefers_the_circle_and_rejects_squares() {
        let c = Ellipse { center: P::new(100.0, 100.0), a: 28.0, b: 28.0, angle: 0.0 };
        let (fit, _) = fit_round(&ellipse_pts(&c, 200, 0.15), 0.5, 0.0).expect("circle");
        assert!((fit.a - fit.b).abs() < 1e-12 && (fit.a - 28.0).abs() < 0.1, "{fit:?}");

        let square: Vec<P> = (0..160)
            .map(|i| {
                let (side, t) = (i / 40, f64::from(i % 40));
                match side {
                    0 => P::new(t, 0.0),
                    1 => P::new(40.0, t),
                    2 => P::new(40.0 - t, 40.0),
                    _ => P::new(0.0, 40.0 - t),
                }
            })
            .collect();
        assert!(fit_round(&square, 0.5, 0.0).is_none());
    }

    #[test]
    fn a_short_stretch_takes_the_short_way() {
        // Two points 2° apart on a circle of radius 100: the 3.5 px boundary between them is
        // drawn as a 3.5 px arc, not as the whole circle the other way round.
        let c = Ellipse { center: P::new(0.0, 0.0), a: 100.0, b: 100.0, angle: 0.0 };
        let (from, to) = (c.at(0.0).0, c.at(2f64.to_radians()).0);
        for (a, b) in [(from, to), (to, from)] {
            let arc = c.arc(a, b, 3.5);
            let span =
                arc.segs.iter().fold((arc.start, 0.0), |(p, l), s| (s.end(), l + (s.end() - p).len())).1;
            assert!(span < 5.0 && arc.segs.len() == 1, "{arc:?}");
        }
    }

    #[test]
    fn curve_follows_the_boundary_direction() {
        let c = Ellipse { center: P::new(0.0, 0.0), a: 10.0, b: 5.0, angle: 0.3 };
        let pts = ellipse_pts(&c, 100, 0.0);
        let (_, reverse) = fit_round(&pts, 0.5, 0.0).expect("fit");
        assert!(!reverse);
        let rev: Vec<P> = pts.iter().rev().copied().collect();
        assert!(fit_round(&rev, 0.5, 0.0).expect("fit").1);
    }
}
