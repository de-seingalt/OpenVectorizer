//! What kind of image this is (docs/ALGORITHM.md §4.1): JPEG, small, transparent. Pixel art is
//! found by the pre-processing (`pixel`).

use crate::RgbaImage;

/// \[taste] Images whose smaller side is below this are "small" (finer smoothing, global noise).
pub const SMALL_SIDE: u32 = 128;
/// \[calibration] JPEG score above which the image is taken for a decoded JPEG (calibrated on the benchmark
/// with `openvectorizer analyze`).
pub const JPEG_SCORE: f64 = 1.1;
/// \[calibration] The excess of the steps at block boundaries must also exceed this many standard errors: on
/// an image with few varying pixels (a blurred shape on a flat background), the ratio alone
/// passes the threshold by chance. Measured in P2: without this test, 27 % of blurred synthetic
/// discs are taken for JPEG; with it, 5 %, for 51 % of the JPEG variants of the benchmark found
/// (60 % without) and 0.9 % of false alarms (2 %).
pub const JPEG_SIGNIFICANCE: f64 = 4.0;

#[derive(Debug, Clone, PartialEq)]
pub struct InputInfo {
    pub width: u32,
    pub height: u32,
    /// Block-boundary discontinuity ratio (see `jpeg_score`), about 1 without block structure.
    pub jpeg_score: f64,
    /// Standard errors by which the mean step at block boundaries exceeds the mean step
    /// elsewhere (0 when not measured).
    pub jpeg_significance: f64,
    pub jpeg: bool,
    pub small: bool,
    /// Alpha is not constant.
    pub transparent: bool,
}

pub fn classify(image: &RgbaImage) -> InputInfo {
    let (w, h) = (image.width(), image.height());
    let px = image.data().as_chunks::<4>().0;
    let transparent = px.iter().any(|p| p[3] != px[0][3]);
    let (jpeg_score, significance) = jpeg_score(px, w, h);
    InputInfo {
        width: w,
        height: h,
        jpeg_score,
        jpeg_significance: significance,
        jpeg: jpeg_score >= JPEG_SCORE && significance >= JPEG_SIGNIFICANCE,
        small: w.min(h) < SMALL_SIDE,
        transparent,
    }
}

/// \[taste] Steps larger than this (luma ×8 units, i.e. 12 codes) are edges, left out of the test.
const JPEG_MAX_STEP: i32 = 96;

/// Integer luma (×8) of an RGBA pixel.
fn luma(p: [u8; 4]) -> i32 {
    2 * i32::from(p[0]) + 5 * i32::from(p[1]) + i32::from(p[2])
}

/// Mean step between neighbors across 8-px block boundaries over the mean step elsewhere,
/// counting only steps inside varying regions: the step and both its neighbors along the
/// line are small, and the neighbors are not zero. JPEG decoding leaves discontinuities at
/// block boundaries wherever the image varies (gradients, ringing around edges); an edge of the
/// drawing that happens to fall on the grid separates two flat areas (zero neighbor steps)
/// and is not counted. About 1 without block structure.
fn jpeg_score(px: &[[u8; 4]], w: u32, h: u32) -> (f64, f64) {
    if w < 16 || h < 16 {
        return (1.0, 0.0);
    }
    let (w, h) = (w as usize, h as usize);
    // [boundary, inside] × (sum, sum of squares, count)
    let mut acc = [[0u64; 3]; 2];
    let mut line = |values: &mut dyn Iterator<Item = i32>| {
        let v: Vec<i32> = values.collect();
        for i in 1..v.len().saturating_sub(2) {
            let (a, d, b) = (v[i] - v[i - 1], v[i + 1] - v[i], v[i + 2] - v[i + 1]);
            let small = |s: i32| s.abs() <= JPEG_MAX_STEP;
            if small(a) && small(d) && small(b) && a != 0 && b != 0 {
                let slot = &mut acc[usize::from(i % 8 != 7)];
                let step = u64::from(d.unsigned_abs());
                slot[0] += step;
                slot[1] += step * step;
                slot[2] += 1;
            }
        }
    };
    for y in 0..h {
        line(&mut (0..w).map(|x| luma(px[y * w + x])));
    }
    for x in 0..w {
        line(&mut (0..h).map(|y| luma(px[y * w + x])));
    }
    let mean = |s: [u64; 3]| if s[2] == 0 { 0.0 } else { s[0] as f64 / s[2] as f64 };
    let (on, off) = (mean(acc[0]), mean(acc[1]));
    if acc[0][2] < 64 || off <= 0.0 {
        return (1.0, 0.0);
    }
    // Standard error of each mean, for the significance of their difference.
    let var_of_mean = |s: [u64; 3], m: f64| ((s[1] as f64 / s[2] as f64 - m * m).max(0.0)) / s[2] as f64;
    let se = (var_of_mean(acc[0], on) + var_of_mean(acc[1], off)).sqrt();
    (on / off, if se > 0.0 { (on - off) / se } else { f64::INFINITY })
}
