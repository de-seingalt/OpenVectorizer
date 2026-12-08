//! The single decision criterion of docs/ALGORITHME.md §3, in χ² units (−2 log-likelihood):
//! per-point variance, correlation of neighbouring points (`κ_c`, M5), dead-zone loss under the
//! perception scale `τ_perc`, the penalty λ between G-AIC and G-MDL, and the Jensen bounds of the
//! dead-zone cost (M6).

use crate::detect::lambda_mdl;
use crate::num::math::ln;
use crate::num::sq;

/// \[perception] Absolute cap of the perception scale (px, §3.5).
pub const TAU_ABS: f64 = 4.0;
/// \[calibration] Largest relative perception scale, reached at Scale = 1 (§12.4). The design said 0.01;
/// measured in P5a on the benchmark, the dead zone at that value costs 3.7 % of mean ΔE for no
/// fewer nodes, at a third of it 1.1 %: calibrated to 0.0033 (docs/ALGORITHME.md §3.5).
const RHO_MAX: f64 = 0.0033;
/// \[taste] A thin shape gets the tolerance of a shape this many times its thickness (§3.5).
const THICKNESS_SPAN: f64 = 20.0;

/// \[taste] Simplicity priors π of the free models, in units of λ (§3.3).
pub const PRIOR_LINE: f64 = 0.0;
pub const PRIOR_ARC: f64 = 0.5;
pub const PRIOR_ELLIPSE: f64 = 1.0;
pub const PRIOR_BEZIER: f64 = 1.5;
/// \[theory] Shape degrees of freedom c(m) of a piece between two breaks (§3.3).
pub const DOF_LINE: f64 = 2.0;
pub const DOF_ARC: f64 = 3.0;
pub const DOF_ELLIPSE: f64 = 5.0;
pub const DOF_BEZIER: f64 = 6.0;

/// Perception scale of a shape whose bounding box has diagonal `diag` and whose thickness
/// (2 × area / perimeter) is `thickness`, for the Scale setting `scale` ∈ [0, 1] (§3.5).
pub fn tau_perc(scale: f64, diag: f64, thickness: f64) -> f64 {
    let d = diag.min(THICKNESS_SPAN * thickness).max(0.0);
    (RHO_MAX * scale.clamp(0.0, 1.0) * d).min(TAU_ABS)
}

/// Penalty per parameter for the Geometry setting `g`: from the geometric AIC (λ = 2, g = 0) to
/// the geometric MDL 2 ln(L/σ̄) (g = 1), L the diagonal of the boundary's bounding box and σ̄
/// the typical standard deviation of its points (§3.3).
pub fn lambda(g: f64, diag: f64, sigma_bar: f64) -> f64 {
    2.0 + g.clamp(0.0, 1.0) * (lambda_mdl(diag, sigma_bar) - 2.0)
}

/// Description length of a break chosen among `candidates` positions: `2 ln N_c` (§3.3).
pub fn break_cost(candidates: usize) -> f64 {
    2.0 * ln(candidates.max(1) as f64 + 1.0)
}

/// Dead-zone loss of one point at distance `d`, variance `v` (§3.5): 0 under τ.
pub fn dead_zone(d: f64, tau: f64, v: f64) -> f64 {
    sq((d.abs() - tau).max(0.0)) / v
}

/// The distance `d` passed through the dead zone (signed): what the "on guide" model weighs.
pub fn dead_zone_residual(d: f64, tau: f64) -> f64 {
    (d.abs() - tau).max(0.0).copysign(d)
}

/// Jensen bounds of the dead-zone cost from the least-squares one (M6): with
/// `J = Σ d²/v` and `W = Σ 1/v` at the same parameters, `W (√(J/W) − τ)₊² ≤ Σ (|d| − τ)₊²/v ≤ J`.
/// (s ↦ (√s − τ)₊² is convex.)
pub fn jensen_lower(j: f64, w: f64, tau: f64) -> f64 {
    if w <= 0.0 { 0.0 } else { w * sq(((j / w).max(0.0).sqrt() - tau).max(0.0)) }
}

/// \[theory] Correlation of the errors of the boundary points of a run: they are the coverage points
/// smoothed by three passes of [1 2 1]/4 (`fit::smooth`), a binomial kernel h of 7 taps, so
/// neighbours k apart correlate by `ρ_k = Σ h_m h_{m+k} / Σ h² = C(12, 6 + k) / C(12, 6)`.
pub const SMOOTHING_RHO: [f64; 7] =
    [1.0, 792.0 / 924.0, 495.0 / 924.0, 220.0 / 924.0, 66.0 / 924.0, 12.0 / 924.0, 1.0 / 924.0];

/// Asymptotic inflation factor `κ_c = Σ_k ρ_k` over all lags (§3.2).
pub fn kappa_asymptotic(rho: &[f64]) -> f64 {
    1.0 + 2.0 * rho.iter().skip(1).sum::<f64>()
}

/// Inflation factor of a span of `n` points (M5): `1 + 2 Σ_{k<n} (1 − k/n) ρ_k`. Shorter spans
/// have fewer correlated neighbours.
pub fn kappa_finite(rho: &[f64], n: usize) -> f64 {
    if n <= 1 {
        return 1.0;
    }
    let nf = n as f64;
    let tail: f64 = rho.iter().enumerate().skip(1).take(n - 1).map(|(k, r)| (1.0 - k as f64 / nf) * r).sum();
    1.0 + 2.0 * tail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_kappa_is_that_of_the_binomial_kernel() {
        // (Σh)² / Σh² for h = C(6, k)/64: 4096 / 924.
        assert!((kappa_asymptotic(&SMOOTHING_RHO) - 4096.0 / 924.0).abs() < 1e-12);
        // The finite value grows to the asymptote.
        let mut last = 0.0;
        for n in 1..40 {
            let k = kappa_finite(&SMOOTHING_RHO, n);
            assert!(k >= last && k <= kappa_asymptotic(&SMOOTHING_RHO) + 1e-12, "n = {n}: {k}");
            last = k;
        }
        assert!((kappa_finite(&SMOOTHING_RHO, 10_000) - kappa_asymptotic(&SMOOTHING_RHO)).abs() < 1e-3);
    }

    #[test]
    fn jensen_bounds_hold() {
        let mut rng = crate::num::rng::Pcg32::new(7, 1);
        for _ in 0..200 {
            let n = 1 + (rng.next_u32() % 40) as usize;
            let tau = f64::from(rng.next_u32() % 100) / 50.0;
            let (mut j, mut w, mut dz) = (0.0, 0.0, 0.0);
            for _ in 0..n {
                let d = (f64::from(rng.next_u32() % 2000) - 1000.0) / 300.0;
                let v = 0.001 + f64::from(rng.next_u32() % 100) / 400.0;
                j += d * d / v;
                w += 1.0 / v;
                dz += dead_zone(d, tau, v);
            }
            let lo = jensen_lower(j, w, tau);
            assert!(lo <= dz * (1.0 + 1e-12) + 1e-12 && dz <= j * (1.0 + 1e-12), "{lo} {dz} {j}");
        }
    }

    #[test]
    fn perception_scale_follows_the_setting_and_the_thickness() {
        assert_eq!(tau_perc(0.0, 300.0, 100.0), 0.0);
        assert!((tau_perc(0.3, 424.0, 100.0) - 0.3 * RHO_MAX * 424.0).abs() < 1e-12);
        // A long thin stroke: 20 × its width.
        assert!((tau_perc(1.0, 1000.0, 2.0) - 40.0 * RHO_MAX).abs() < 1e-12);
        assert_eq!(tau_perc(1.0, 100_000.0, 10_000.0), TAU_ABS);
        assert_eq!(lambda(0.0, 512.0, 0.03), 2.0);
        assert!((lambda(1.0, 512.0, 0.03) - 2.0 * ln(512.0 / 0.03)).abs() < 1e-12);
    }
}
