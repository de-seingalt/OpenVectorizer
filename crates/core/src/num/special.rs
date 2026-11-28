//! Error function and normal distribution, written for this project (no ported code): a
//! power series near 0 and a continued fraction in the tails, built on the deterministic
//! `exp` of [`super::math`]. Accuracy is about 1e-14, far below any use made of them.

use super::math::exp;

const FRAC_2_SQRT_PI: f64 = std::f64::consts::FRAC_2_SQRT_PI;

/// erf(x) = 2/√π ∫₀ˣ e^{−t²} dt.
pub fn erf(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    let a = x.abs();
    let v = if a < 3.0 { series(a) } else { 1.0 - erfc_tail(a) };
    if x < 0.0 { -v } else { v }
}

/// erfc(x) = 1 − erf(x), without cancellation for large x.
pub fn erfc(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x < 0.0 {
        return 2.0 - erfc(-x);
    }
    if x < 3.0 { 1.0 - series(x) } else { erfc_tail(x) }
}

/// erf(x) = 2/√π · e^{−x²} · Σ 2ⁿ x^{2n+1} / (1·3·…·(2n+1)), all terms positive (0 ≤ x < 3).
fn series(x: f64) -> f64 {
    let x2 = x * x;
    let mut term = x;
    let mut sum = x;
    for n in 1..200 {
        term *= 2.0 * x2 / f64::from(2 * n + 1);
        sum += term;
        if term < 1e-17 * sum {
            break;
        }
    }
    FRAC_2_SQRT_PI * exp(-x2) * sum
}

/// erfc(x) = e^{−x²}/√π · 1/(x + ½/(x + 1/(x + 3⁄2/(x + …)))), evaluated bottom-up (x ≥ 3).
fn erfc_tail(x: f64) -> f64 {
    let mut f = x;
    for k in (1..=60).rev() {
        f = x + 0.5 * f64::from(k) / f;
    }
    0.5 * FRAC_2_SQRT_PI * exp(-x * x) / f
}

/// Φ(z): probability that a standard normal variable is below z.
pub fn normal_cdf(z: f64) -> f64 {
    0.5 * erfc(-z * std::f64::consts::FRAC_1_SQRT_2)
}

/// Density of the standard normal law.
pub fn normal_pdf(z: f64) -> f64 {
    0.398_942_280_401_432_7 * exp(-0.5 * z * z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_reference_values() {
        // Reference values (Abramowitz & Stegun, table 7.1, and exact tails).
        for (x, want) in [
            (0.0, 0.0),
            (0.1, 0.112_462_916_018_284_9),
            (0.5, 0.520_499_877_813_046_5),
            (1.0, 0.842_700_792_949_714_9),
            (2.0, 0.995_322_265_018_952_7),
            (2.999, 0.999_977_769_831_400_2),
            (3.5, 0.999_999_256_901_627_7),
        ] {
            assert!((erf(x) - want).abs() < 1e-13, "erf({x}) = {}", erf(x));
            assert!((erf(-x) + want).abs() < 1e-13);
            assert!((erfc(x) - (1.0 - want)).abs() < 1e-13);
        }
        assert!((erfc(5.0) / 1.537_459_794_428_034_8e-12 - 1.0).abs() < 1e-11);
        assert!((erfc(10.0) / 2.088_487_583_762_544_7e-45 - 1.0).abs() < 1e-11);
        assert!((normal_cdf(1.959_963_984_540_054) - 0.975).abs() < 1e-13);
        assert!((normal_cdf(-1.0) + normal_cdf(1.0) - 1.0).abs() < 1e-15);
        // The two branches meet at 3.
        assert!((erf(3.0 - 1e-12) - erf(3.0)).abs() < 1e-13);
    }
}
