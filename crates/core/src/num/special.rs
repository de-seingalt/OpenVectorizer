//! Error function and normal distribution, written for this project (no ported code): a
//! power series near 0 and a continued fraction in the tails, built on the deterministic
//! `exp` of [`super::math`]. Accuracy is about 1e-14, far below any use made of them.

use super::math::{exp, ln, ln_1p};

/// \[definition] 2/√π.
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

/// ln Γ(x) for x > 0: Lanczos approximation (g = 7, nine coefficients; relative error about
/// 1e-15), with the reflection-free shift Γ(x) = Γ(x + 1)/x below ½.
pub fn ln_gamma(x: f64) -> f64 {
    /// \[definition] Lanczos approximation of ln Γ: g = 7 and its nine coefficients (P. Godfrey).
    const G: f64 = 7.0;
    const C: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        return ln_gamma(x + 1.0) - ln(x);
    }
    let x = x - 1.0;
    let mut a = C[0];
    let t = x + G + 0.5;
    for (k, &c) in C.iter().enumerate().skip(1) {
        a += c / (x + k as f64);
    }
    0.5 * ln(2.0 * std::f64::consts::PI) + (x + 0.5) * ln(t) - t + ln(a)
}

/// log₁₀ of the binomial tail B(n, k, p) = Σ_{j ≥ k} C(n, j) pʲ (1 − p)^{n−j} (§2), summed from
/// its first term by the ratio of consecutive terms, in logarithms: never computed as 1 − the
/// lower tail, so it stays exact far into the tail.
pub fn log10_binomial_tail(n: u32, k: u32, p: f64) -> f64 {
    if k == 0 {
        return 0.0;
    }
    if k > n {
        return f64::NEG_INFINITY;
    }
    let (nf, kf) = (f64::from(n), f64::from(k));
    let first = ln_gamma(nf + 1.0) - ln_gamma(kf + 1.0) - ln_gamma(nf - kf + 1.0)
        + kf * ln(p)
        + (nf - kf) * ln_1p(-p);
    let ratio = p / (1.0 - p);
    let (mut term, mut sum) = (1.0f64, 1.0f64);
    for j in k..n {
        term *= f64::from(n - j) / f64::from(j + 1) * ratio;
        sum += term;
        if term < 1e-16 * sum {
            break;
        }
    }
    (first + ln(sum)) / std::f64::consts::LN_10
}

/// z such that Φ(z) = q, for q in (0, 1): Acklam's rational approximation refined by two
/// Halley steps on the deterministic `erfc` (about 1e-15).
pub fn normal_quantile(q: f64) -> f64 {
    /// \[definition] Coefficients of P. J. Acklam's rational approximation of the normal quantile (2003).
    const A: [f64; 6] = [
        -3.969_683_028_665_376e1,
        2.209_460_984_245_205e2,
        -2.759_285_104_469_687e2,
        1.383_577_518_672_69e2,
        -3.066_479_806_614_716e1,
        2.506_628_277_459_239,
    ];
    const B: [f64; 5] = [
        -5.447_609_879_822_406e1,
        1.615_858_368_580_409e2,
        -1.556_989_798_598_866e2,
        6.680_131_188_771_972e1,
        -1.328_068_155_288_572e1,
    ];
    const C: [f64; 6] = [
        -7.784_894_002_430_293e-3,
        -3.223_964_580_411_365e-1,
        -2.400_758_277_161_838,
        -2.549_732_539_343_734,
        4.374_664_141_464_968,
        2.938_163_982_698_783,
    ];
    const D: [f64; 4] =
        [7.784_695_709_041_462e-3, 3.224_671_290_700_398e-1, 2.445_134_137_142_996, 3.754_408_661_907_416];
    if q <= 0.0 {
        return f64::NEG_INFINITY;
    }
    if q >= 1.0 {
        return f64::INFINITY;
    }
    let tail = |r: f64| {
        let s = (-2.0 * ln(r)).sqrt();
        (((((C[0] * s + C[1]) * s + C[2]) * s + C[3]) * s + C[4]) * s + C[5])
            / ((((D[0] * s + D[1]) * s + D[2]) * s + D[3]) * s + 1.0)
    };
    let mut z = if q < 0.024_25 {
        tail(q)
    } else if q > 1.0 - 0.024_25 {
        -tail(1.0 - q)
    } else {
        let r = q - 0.5;
        let t = r * r;
        (((((A[0] * t + A[1]) * t + A[2]) * t + A[3]) * t + A[4]) * t + A[5]) * r
            / (((((B[0] * t + B[1]) * t + B[2]) * t + B[3]) * t + B[4]) * t + 1.0)
    };
    for _ in 0..2 {
        // Error in the probability, from the side where it has no cancellation.
        let e = if z < 0.0 {
            normal_cdf(z) - q
        } else {
            (1.0 - q) - 0.5 * erfc(z * std::f64::consts::FRAC_1_SQRT_2)
        };
        let u = e / normal_pdf(z);
        z -= u / (1.0 + 0.5 * z * u);
    }
    z
}

/// Upper quantile of the χ² law with `k` (real) degrees of freedom at tail probability `p`
/// (Wilson–Hilferty cube-root approximation; a few per cent in the tail, enough for a threshold
/// that is checked by simulation).
pub fn chi2_upper_quantile(k: f64, p: f64) -> f64 {
    let z = normal_quantile(1.0 - p);
    let a = 2.0 / (9.0 * k);
    let c = 1.0 - a + z * a.sqrt();
    k * c * c * c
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

    #[test]
    fn gamma_binomial_and_quantiles() {
        // ln Γ at integers is ln of a factorial.
        let mut f = 0.0f64;
        for n in 1..30u32 {
            assert!((ln_gamma(f64::from(n)) - f).abs() < 1e-12 * f.abs().max(1.0), "{n}");
            f += ln(f64::from(n));
        }
        assert!((ln_gamma(0.5) - 0.572_364_942_924_700_1).abs() < 1e-13);
        // Binomial tail against a direct sum.
        for &(n, k, p) in
            &[(10u32, 3u32, 0.125), (40, 20, 0.125), (200, 150, 0.125), (7, 7, 0.5), (5, 1, 0.3)]
        {
            let mut direct = 0.0;
            for j in k..=n {
                let c = exp(ln_gamma(f64::from(n + 1))
                    - ln_gamma(f64::from(j + 1))
                    - ln_gamma(f64::from(n - j + 1)));
                direct += c * exp(f64::from(j) * ln(p) + f64::from(n - j) * ln(1.0 - p));
            }
            let want = ln(direct) / std::f64::consts::LN_10;
            assert!((log10_binomial_tail(n, k, p) - want).abs() < 1e-9 * want.abs().max(1.0), "{n} {k}");
        }
        assert_eq!(log10_binomial_tail(10, 0, 0.1), 0.0);
        for q in [1e-12, 1e-6, 0.01, 0.2, 0.5, 0.7, 0.975, 1.0 - 1e-9] {
            let z = normal_quantile(q);
            assert!((normal_cdf(z) - q).abs() < 1e-13 * q.max(1e-3) + 1e-15, "{q} {z}");
        }
        assert!((normal_quantile(0.975) - 1.959_963_984_540_054).abs() < 1e-12);
        // Wilson–Hilferty: within 1 % of the exact 99.9 % quantile of χ²₁₀ (29.588).
        assert!((chi2_upper_quantile(10.0, 1e-3) / 29.588 - 1.0).abs() < 0.01);
    }
}
