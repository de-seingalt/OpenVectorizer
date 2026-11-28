//! Detection thresholds from the noise model (docs/ALGORITHME.md §5.4).
//!
//! In a flat area, after whitening, the two derivative vectors are independent standard normal
//! vectors of dimension C (the number of active channels), in units of `σ_g`. The trace of the
//! tensor then follows a χ² law with 2C degrees of freedom, and its largest eigenvalue λ+ the
//! law of the largest eigenvalue of a 2×2 Wishart matrix with C degrees of freedom.

use crate::num::math::{exp, ln};

/// P(χ²_{2c} > x) = e^{−x/2} Σ_{i<c} (x/2)^i / i!.
pub fn chi2_tail(c: u32, x: f64) -> f64 {
    let h = 0.5 * x;
    let (mut term, mut sum) = (1.0, 1.0);
    for i in 1..c {
        term *= h / f64::from(i);
        sum += term;
    }
    exp(-h) * sum
}

/// P(λ+ > x) for the largest eigenvalue of the whitened tensor in a flat area, when a closed
/// form exists: C = 1 (rank one, λ+ is the trace) and C = 3, where integrating the joint
/// density ¼(λ₁ − λ₂)e^{−(λ₁+λ₂)/2} gives x·e^{−x/2} + e^{−x} (§18.2, M3; checked by simulation
/// in the tests). `None` otherwise.
pub fn lambda_tail(c: u32, x: f64) -> Option<f64> {
    match c {
        1 => Some(exp(-0.5 * x)),
        3 => Some(x * exp(-0.5 * x) + exp(-x)),
        _ => None,
    }
}

/// Tail of the thresholded statistic λ+: exact when `exact` and a closed form exists, else
/// the conservative bound λ+ ≤ trace.
pub fn tail(c: u32, exact: bool, x: f64) -> f64 {
    if exact && let Some(p) = lambda_tail(c, x) {
        return p;
    }
    chi2_tail(c, x)
}

/// The x at which the decreasing function `tail` equals `p`, by bisection on ln(tail) (the
/// thresholds are computed once per image: speed does not matter, determinism does).
pub fn solve(tail: impl Fn(f64) -> f64, p: f64) -> f64 {
    let target = ln(p);
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    while ln(tail(hi).max(f64::MIN_POSITIVE)) > target && hi < 1e6 {
        hi *= 2.0;
    }
    for _ in 0..80 {
        let mid = f64::midpoint(lo, hi);
        if ln(tail(mid).max(f64::MIN_POSITIVE)) > target { lo = mid } else { hi = mid }
    }
    f64::midpoint(lo, hi)
}

/// Low and high thresholds on λ+ (units of `σ_g²`) for per-pixel false-alarm rates `p_low` and
/// `p_high`.
pub fn thresholds(c: u32, exact: bool, p_low: f64, p_high: f64) -> (f64, f64) {
    (solve(|x| tail(c, exact, x), p_low), solve(|x| tail(c, exact, x), p_high))
}

/// Histogram of the thresholded statistic over the image, to measure how far the real law is
/// from the model (§18.2, M2). The bins follow the floating-point format: eight per octave
/// (the exponent and the first three bits of the mantissa), over the whole range, at the cost
/// of a shift per value. Exact zeros (flat digital areas) are counted apart.
#[derive(Debug, Clone)]
pub struct Histogram {
    pub bins: Vec<u32>,
    pub zeros: u64,
    pub total: u64,
}

const HIST_SHIFT: u32 = 20;
const HIST_BINS: usize = 1 << (31 - HIST_SHIFT);

impl Default for Histogram {
    fn default() -> Self {
        Histogram { bins: vec![0; HIST_BINS], zeros: 0, total: 0 }
    }
}

impl Histogram {
    #[inline]
    pub fn add(&mut self, v: f32) {
        self.total += 1;
        if v > 0.0 && v.is_finite() {
            self.bins[(v.to_bits() >> HIST_SHIFT) as usize] += 1;
        } else {
            self.zeros += 1;
        }
    }

    /// The q-quantile of the non-zero values (interpolated inside its bin), if there are any.
    pub fn quantile(&self, q: f64) -> Option<f64> {
        let n = self.total - self.zeros;
        if n == 0 {
            return None;
        }
        let want = q * n as f64;
        let mut below = 0.0;
        for (k, &c) in self.bins.iter().enumerate() {
            let c = f64::from(c);
            if c > 0.0 && below + c >= want {
                let edge = |k: usize| f64::from(f32::from_bits((k as u32) << HIST_SHIFT));
                let (lo, hi) = (edge(k), if k + 1 < HIST_BINS { edge(k + 1) } else { edge(k) });
                return Some(lo + (hi - lo) * (want - below) / c);
            }
            below += c;
        }
        None
    }
}

/// Fewer active samples than this: no estimate.
pub const SCALE_MIN_SAMPLES: u64 = 2000;
/// Largest factor applied: beyond, the noise model is so far off that the image is treated as
/// texture down to this level.
pub const SCALE_MAX: f64 = 1e4;

/// Factor by which the noise of the tensor exceeds the model, measured on the image itself
/// (§18.2, M2), from the histogram of the **smaller** eigenvalue λ− of the whitened tensor.
///
/// An edge, a gradient or the skirt of an edge make all the channels vary along one direction:
/// they add a rank-one term to the tensor and leave λ− to the noise. For three channels, the
/// joint density ¼(λ₁ − λ₂)e^{−(λ₁+λ₂)/2} of the eigenvalues integrates to P(λ− > x) = e^{−x}:
/// λ−/`σ_g²` is exponential with mean 1 (checked by simulation in the tests), and its median over
/// the image, divided by ln 2, is the factor. Other channel counts keep the model (with one
/// channel λ− is identically zero).
///
/// The factor never goes below 1: the noise floor is a deliberate lower bound (§4.3).
pub fn threshold_scale(hist: &Histogram, c: u32) -> f64 {
    if c != 3 || hist.total - hist.zeros < SCALE_MIN_SAMPLES {
        return 1.0;
    }
    hist.quantile(0.5).map_or(1.0, |m| (m / std::f64::consts::LN_2).clamp(1.0, SCALE_MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::rng::Pcg32;
    use crate::synth::degrade::gaussian;

    #[test]
    fn thresholds_invert_the_tails() {
        for c in [1, 3, 4] {
            for exact in [false, true] {
                let (lo, hi) = thresholds(c, exact, 1e-2, 1e-5);
                assert!((tail(c, exact, lo) / 1e-2 - 1.0).abs() < 1e-9);
                assert!((tail(c, exact, hi) / 1e-5 - 1.0).abs() < 1e-9);
                assert!(lo < hi);
            }
        }
        // χ²₂ tail is e^{−x/2}: x = −2 ln p.
        assert!((thresholds(1, false, 1e-2, 1e-5).0 - 9.210_340_371_976_184).abs() < 1e-9);
        // The bound on λ+ is conservative by the factor quoted in §5.4.
        let lo = thresholds(3, false, 1e-2, 1e-5).0;
        let factor = 1e-2 / lambda_tail(3, lo).expect("closed form");
        assert!((2.4..2.9).contains(&factor), "{factor}");
    }

    /// §18.2, M3: the closed form of the law of λ+ for three channels against a simulation.
    #[test]
    fn the_closed_form_of_the_largest_eigenvalue_matches_a_simulation() {
        let mut rng = Pcg32::new(2024, 3);
        let n = 400_000;
        let levels = [2.0, 6.0, 12.0, 18.0];
        let mut above = [0u32; 4];
        for _ in 0..n {
            let (mut g11, mut g22, mut g12) = (0.0, 0.0, 0.0);
            for _ in 0..3 {
                let (a, b) = (gaussian(&mut rng), gaussian(&mut rng));
                g11 += a * a;
                g22 += b * b;
                g12 += a * b;
            }
            let lam = 0.5 * (g11 + g22 + ((g11 - g22) * (g11 - g22) + 4.0 * g12 * g12).sqrt());
            for (k, &x) in levels.iter().enumerate() {
                above[k] += u32::from(lam > x);
            }
        }
        for (k, &x) in levels.iter().enumerate() {
            let p = lambda_tail(3, x).expect("closed form");
            let got = f64::from(above[k]) / f64::from(n);
            let sd = (p * (1.0 - p) / f64::from(n)).sqrt();
            assert!((got - p).abs() < 4.0 * sd, "x = {x}: simulated {got}, formula {p} (σ {sd})");
        }
    }

    /// The smaller eigenvalue of the tensor of three noise channels is exponential, and the
    /// scale read on its median follows the strength of the noise.
    #[test]
    fn the_scale_is_one_on_model_noise_and_follows_stronger_noise() {
        let mut rng = Pcg32::new(7, 7);
        for k in [1.0f64, 2.5, 400.0] {
            let mut h = Histogram::default();
            let n = 200_000;
            let mut above = [0u32; 3];
            for _ in 0..n {
                let (mut g11, mut g22, mut g12) = (0.0, 0.0, 0.0);
                for _ in 0..3 {
                    let (a, b) = (k.sqrt() * gaussian(&mut rng), k.sqrt() * gaussian(&mut rng));
                    g11 += a * a;
                    g22 += b * b;
                    g12 += a * b;
                }
                let small = 0.5 * (g11 + g22 - ((g11 - g22) * (g11 - g22) + 4.0 * g12 * g12).sqrt());
                h.add(small as f32);
                for (slot, x) in above.iter_mut().zip([0.5, 1.5, 4.0]) {
                    *slot += u32::from(small > k * x);
                }
            }
            for (&count, x) in above.iter().zip([0.5f64, 1.5, 4.0]) {
                let (got, p) = (f64::from(count) / f64::from(n), exp(-x));
                let sd = (p * (1.0 - p) / f64::from(n)).sqrt();
                assert!((got - p).abs() < 4.0 * sd, "P(λ− > {x}) = {got}, expected {p}");
            }
            let s = threshold_scale(&h, 3);
            assert!((s / k - 1.0).abs() < 0.03, "{s} for {k}");
        }
        assert!((threshold_scale(&Histogram::default(), 3) - 1.0).abs() < 1e-12);
    }
}
