//! Stage I of docs/ALGORITHME.md §11 on whole outlines (phase P6a): symmetries of a closed
//! outline ([`symmetry`]) and repeated shapes ([`repeat`], drawn once and placed with `<use>`,
//! §11.4). They replaced (P6a, removed in P8) the first tracer's symmetrization and repeat
//! unification, whose tolerances were fixed lengths: here a relation is accepted when the
//! points are compatible with it under their own variances (§3), details under the perception
//! scale left free (§3.5), and the candidates come from the moments of the outline instead of
//! a search over every axis and every shift.
//!
//! The relations between primitives (parallel, collinear, equal radii…) are in
//! `trace::relations`: they act on the segmented runs.

pub mod repeat;
pub mod symmetry;

use crate::fit::P;
use crate::num::math::atan2;
use crate::num::sq;

/// Correlation of neighbouring boundary points (the smoothing of the coverage points, §3.2).
fn kappa() -> f64 {
    crate::trace::criterion::kappa_asymptotic(&crate::trace::criterion::SMOOTHING_RHO)
}

/// Area moments of a closed polygon: signed area, centroid, and the central second moments
/// (μ20, μ11, μ02) per unit area.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AreaMoments {
    pub area: f64,
    pub c: P,
    pub mu20: f64,
    pub mu11: f64,
    pub mu02: f64,
}

impl AreaMoments {
    pub fn of(pts: &[P]) -> Option<AreaMoments> {
        let n = pts.len();
        if n < 3 {
            return None;
        }
        // Relative to the first point, for precision.
        let o = pts[0];
        let (mut a2, mut cx, mut cy, mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for i in 0..n {
            let (p, q) = (pts[i] - o, pts[(i + 1) % n] - o);
            let cross = p.x * q.y - q.x * p.y;
            a2 += cross;
            cx += (p.x + q.x) * cross;
            cy += (p.y + q.y) * cross;
            xx += (p.x * p.x + p.x * q.x + q.x * q.x) * cross;
            yy += (p.y * p.y + p.y * q.y + q.y * q.y) * cross;
            xy += (p.x * q.y + 2.0 * p.x * p.y + 2.0 * q.x * q.y + q.x * p.y) * cross;
        }
        if a2.abs() < 1e-9 {
            return None;
        }
        let area = a2 / 2.0;
        let c = P::new(cx / (3.0 * a2), cy / (3.0 * a2));
        // ∫x² = Σ(...)/12, ∫xy = Σ(...)/24; central, per unit area.
        let mu20 = xx / 12.0 / area - c.x * c.x;
        let mu02 = yy / 12.0 / area - c.y * c.y;
        let mu11 = xy / 24.0 / area - c.x * c.y;
        Some(AreaMoments { area, c: c + o, mu20, mu11, mu02 })
    }

    /// Angle of the principal axis and anisotropy (λ₁ − λ₂)/(λ₁ + λ₂) ∈ [0, 1].
    pub fn axis(&self) -> (f64, f64) {
        let half = 0.5 * (self.mu20 - self.mu02);
        let root = (sq(half) + sq(self.mu11)).sqrt();
        let sum = self.mu20 + self.mu02;
        (0.5 * atan2(2.0 * self.mu11, self.mu20 - self.mu02), if sum > 0.0 { 2.0 * root / sum } else { 0.0 })
    }
}

/// The foot of a point on a closed polyline: position, distance, segment and parameter on it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Foot {
    pub p: P,
    pub d: f64,
    pub k: usize,
    pub t: f64,
}

impl Foot {
    /// A per-vertex value of the polyline, interpolated at the foot.
    pub fn at(&self, values: &[f64]) -> f64 {
        let n = values.len();
        values[self.k % n] * (1.0 - self.t) + values[(self.k + 1) % n] * self.t
    }
}

/// Nearest points on the closed polyline `poly` of the points `q`, which run along it (forward,
/// or backward with `reverse`). The first point searches the whole polyline, the others a window
/// around the last match.
pub(crate) fn follow(poly: &[P], q: &[P], reverse: bool) -> Vec<Foot> {
    follow_while(poly, q, reverse, |_, _| true).unwrap_or_default()
}

/// [`follow`], stopped (`None`) as soon as `go` refuses a foot.
pub(crate) fn follow_while(
    poly: &[P],
    q: &[P],
    reverse: bool,
    mut go: impl FnMut(usize, &Foot) -> bool,
) -> Option<Vec<Foot>> {
    let m = poly.len();
    let mut out = Vec::with_capacity(q.len());
    if m < 2 {
        return Some(
            q.iter().map(|&p| Foot { p: poly.first().copied().unwrap_or(p), d: 0.0, k: 0, t: 0.0 }).collect(),
        );
    }
    let foot = |p: P, k: usize| {
        let (a, b) = (poly[k], poly[(k + 1) % m]);
        let ab = b - a;
        let l2 = ab.dot(ab);
        let t = if l2 > 0.0 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let f = a + ab * t;
        Foot { p: f, d: (p - f).len(), k, t }
    };
    let mut at = 0usize;
    let window = (WINDOW_AHEAD + WINDOW_BACK).min(m);
    for (i, &p) in q.iter().enumerate() {
        let mut best = Foot { p, d: f64::INFINITY, k: usize::MAX, t: 0.0 };
        let mut try_k = |k: usize| {
            let f = foot(p, k);
            if f.d.total_cmp(&best.d).then(k.cmp(&best.k)).is_lt() {
                best = f;
            }
        };
        if i == 0 {
            (0..m).for_each(&mut try_k);
        } else if reverse {
            (0..window).for_each(|j| try_k((at + m * 2 + WINDOW_BACK - j) % m));
        } else {
            (0..window).for_each(|j| try_k((at + m * 2 - WINDOW_BACK + j) % m));
        }
        at = best.k;
        if !go(i, &best) {
            return None;
        }
        out.push(best);
    }
    Some(out)
}

/// \[budget] Segments searched ahead of and behind the last match by [`follow`].
const WINDOW_AHEAD: usize = 24;
const WINDOW_BACK: usize = 6;

/// \[calibration] Dead zone of the acceptance of a symmetry or a repeat, in perception scales (the distance
/// between two points that may each be τ off). §3.5 says 2; measured on the benchmark (P6a), the
/// dead zone accepts the near-symmetries of hand-drawn logos and costs 3 % of mean ΔE: none.
const DEAD_ZONE: f64 = 0.0;

/// \[probability] Standard deviations of the χ² beyond its expectation that a relation may cost.
const CHI2_Z: f64 = 3.0;

/// The verdict on a relation between points (§3.4, §3.5), point by point: with `e` the distance
/// of a point to where the relation puts it and `v` the variance of that distance, the cost
/// (over `κ_c`) of the points that follow the relation, and the points that do not (beyond the
/// Šidák deviation: a detail). The relation is refused when the cost is not compatible with the
/// noise (χ² beyond its expectation by [`CHI2_Z`] standard deviations, × `slack`) or the details
/// are more than `max_detail` of the points (× `slack`): [`Judge::add`] says so as soon as it
/// is certain.
pub(crate) struct Judge {
    kappa: f64,
    z2: f64,
    tau: f64,
    budget: f64,
    max_count: f64,
    pub cost: f64,
    pub detail: Vec<bool>,
    count: usize,
}

impl Judge {
    pub fn new(n: usize, tau: f64, max_detail: f64, slack: f64) -> Judge {
        let kappa = kappa();
        let n_eff = (n as f64 / kappa).max(1.0);
        let z = crate::detect::z_sidak(n_eff, 1e-2);
        Judge {
            kappa,
            z2: z * z,
            tau,
            budget: slack * (n_eff + CHI2_Z * (2.0 * n_eff).sqrt()) * kappa,
            max_count: slack * max_detail * n as f64,
            cost: 0.0,
            detail: vec![false; n],
            count: 0,
        }
    }

    /// Add point `i`; `false` once the relation is refused.
    pub fn add(&mut self, i: usize, e: f64, v: f64) -> bool {
        let dz = crate::trace::criterion::dead_zone(e, self.tau, v);
        if dz > self.z2 {
            self.detail[i] = true;
            self.count += 1;
        } else {
            self.cost += dz;
        }
        self.count as f64 <= self.max_count && self.cost <= self.budget
    }

    /// The cost over `κ_c`.
    pub fn total(&self) -> f64 {
        self.cost / self.kappa
    }
}
