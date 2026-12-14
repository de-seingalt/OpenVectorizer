//! Colorfulness of an image (Hasler and Süsstrunk 2003, "Measuring colourfulness in natural
//! images", SPIE 5007): a single number that follows the colorfulness people rate (correlation
//! about 0.95 in their study). Shown in the interface as a measurement of the source, and used by
//! the benchmark to tell when an output is duller than its source (`crates/eval`).

use crate::RgbaImage;
use crate::num::math::hypot_corrected;

/// sRGB (0..1) of an RGBA pixel composited over white.
fn over_white(p: [u8; 4]) -> [f64; 3] {
    let a = f64::from(p[3]) / 255.0;
    [0, 1, 2].map(|i| (f64::from(p[i]) / 255.0) * a + (1.0 - a))
}

/// Colorfulness of `img` composited on white: with `rg = R − G` and `yb = (R + G) / 2 − B` on
/// sRGB 0..255, `M = √(σ_rg² + σ_yb²) + 0.3 √(μ_rg² + μ_yb²)`. 0 for an empty image.
pub fn colorfulness(img: &RgbaImage) -> f64 {
    let (mut s, mut s2) = ([0.0f64; 2], [0.0f64; 2]);
    let mut n = 0.0;
    for p in img.data().as_chunks::<4>().0 {
        let [r, g, b] = over_white(*p).map(|v| v * 255.0);
        let (rg, yb) = (r - g, f64::midpoint(r, g) - b);
        s[0] += rg;
        s[1] += yb;
        s2[0] += rg * rg;
        s2[1] += yb * yb;
        n += 1.0;
    }
    if n == 0.0 {
        return 0.0;
    }
    let mean = [s[0] / n, s[1] / n];
    let var = [(s2[0] / n - mean[0] * mean[0]).max(0.0), (s2[1] / n - mean[1] * mean[1]).max(0.0)];
    (var[0] + var[1]).sqrt() + 0.3 * hypot_corrected(mean[0], mean[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gray_is_not_colorful_and_red_and_green_are() {
        let gray = RgbaImage::new(2, 1, vec![40, 40, 40, 255, 200, 200, 200, 255]).expect("a 2 × 1 image");
        assert!(colorfulness(&gray) < 1e-9);
        let rg = RgbaImage::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]).expect("a 2 × 1 image");
        assert!(colorfulness(&rg) > 100.0);
    }
}
