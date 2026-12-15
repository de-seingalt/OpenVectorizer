//! Perceptual analyses of the source (docs/research/10-perception.md, docs/ALGORITHM.md §7.5):
//! **salient zones**, the small zones that pop out of their surroundings, and **smooth areas**,
//! the smooth gradients without a real edge, where a posterization would show bands. Inspection
//! only: nothing in the vectorization reads them. The benchmark (`crates/eval`) scores its
//! outputs on the same zones and the same smoothness test, from these functions.
//!
//! Everything reads an image in Oklab ×100 composited on white (the units of the benchmark's ΔE,
//! where about 2 is one just-noticeable difference) and is computed in f64 in a fixed order:
//! deterministic.

use crate::RgbaImage;
use crate::num::math::{atan2, cbrt, hypot_corrected as hypot, pow};

/// \[perception] One just-noticeable difference, Oklab ×100 (about 0.02 in Oklab units).
pub const JND: f64 = 2.0;
/// \[perception] A pixel lies in a smooth area when the spread of the smoothed source in a window
/// of radius [`SMOOTH_RADIUS`] around it is under one JND (a ramp of up to about 1 ΔE per pixel;
/// texture, such as ripples or foliage, is above).
pub const SMOOTH_SPREAD: f64 = JND;
/// \[taste] Radius of that window (px).
pub const SMOOTH_RADIUS: usize = 3;
/// \[taste] Radii of the surround windows, as shares of the image's shorter side (the
/// center-surround scales, docs/research/10-perception.md §2.1).
const SURROUND: [f64; 5] = [1.0 / 64.0, 1.0 / 32.0, 1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0];
/// \[budget] Smallest surround radius (px), for small images.
const MIN_SURROUND: usize = 3;
/// \[perception] Smallest center-surround contrast of a salient pixel: four JNDs, an obvious
/// difference.
pub const SALIENT_CONTRAST: f64 = 4.0 * JND;
/// \[perception] Smallest pop-out of a salient pixel: its distance to the surround mean in units
/// of the surround's own spread (the target–distractor contrast against the distractor spread).
const SALIENT_Z: f64 = 2.0;
/// \[perception] Floor of the surround spread: one JND (a uniform surround does not make an
/// invisible difference infinitely salient).
const SPREAD_FLOOR: f64 = JND;
/// \[taste] A salient zone with at least this many others of a similar color around it (within
/// twice the largest surround radius) is an element of a texture, not a detail of its own: the
/// group is seen as one textured region (docs/research/10-perception.md §2.2).
const TEXTURE_NEIGHBORS: usize = 5;
/// \[perception] Colors of zones closer than this (three JNDs) are similar.
pub const SIMILAR: f64 = 3.0 * JND;
/// \[taste] Smallest salient zone counted (px).
const MIN_ZONE: usize = 9;
/// \[taste] Smallest smooth area shown: this share of the image, and at least
/// [`MIN_SMOOTH_PIXELS`].
const MIN_SMOOTH_SHARE: f64 = 0.002;
/// \[taste] Smallest smooth area shown (px).
const MIN_SMOOTH_PIXELS: usize = 64;
/// \[perception] A smooth area is a gradient when its colors span at least three JNDs (the span
/// of the uniform ramp of the same variance, `√(12 σ²)`): a posterization of it would show at
/// least one band. Under it, the area is flat.
const GRADIENT_SPAN: f64 = 3.0 * JND;
/// \[perception] Chroma (Oklab ×100) under which a zone is neutral: the gray chroma of the
/// similar-color zones ([`crate::zones::GRAY_CHROMA`]).
const GRAY_CHROMA: f64 = crate::zones::GRAY_CHROMA as f64 * 100.0;
/// \[taste] Slope (ΔE per px) at the steep end of the color scale of the smooth-area map: one
/// JND per pixel, the steepest ramp that still counts as smooth.
pub const SLOPE_TOP: f64 = JND;

/// An image in Oklab ×100, composited on white.
#[derive(Debug, Clone)]
pub struct LabImage {
    pub width: usize,
    pub height: usize,
    pub px: Vec<[f64; 3]>,
}

/// sRGB (0..1) of an RGBA pixel composited over white.
fn over_white(p: [u8; 4]) -> [f64; 3] {
    let a = f64::from(p[3]) / 255.0;
    [0, 1, 2].map(|i| (f64::from(p[i]) / 255.0) * a + (1.0 - a))
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.040_45 { c / 12.92 } else { pow((c + 0.055) / 1.055, 2.4) }
}

/// Oklab (Björn Ottosson, 2020) with the linear toe of `crate::color` below (6/29)³, in f64: the
/// conversion of the benchmark's ΔE.
fn oklab(rgb: [f64; 3]) -> [f64; 3] {
    /// \[definition] The toe of CIELAB: the cube root is a line below DELTA³ (linear light).
    const DELTA: f64 = 6.0 / 29.0;
    let toe =
        |t: f64| if t > DELTA * DELTA * DELTA { cbrt(t) } else { t / (3.0 * DELTA * DELTA) + 4.0 / 29.0 };
    let [r, g, b] = rgb.map(srgb_to_linear);
    let l = toe(0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b);
    let m = toe(0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b);
    let s = toe(0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b);
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

impl LabImage {
    /// `img` composited on white, in Oklab ×100.
    pub fn of(img: &RgbaImage) -> Self {
        let px =
            img.data().as_chunks::<4>().0.iter().map(|p| oklab(over_white(*p)).map(|v| v * 100.0)).collect();
        LabImage { width: img.width() as usize, height: img.height() as usize, px }
    }

    /// 3×3 box mean (over the pixels inside the image).
    #[must_use]
    pub fn smoothed(&self) -> LabImage {
        let (w, h) = (self.width, self.height);
        let mut px = vec![[0.0; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut s = [0.0; 3];
                let mut n = 0.0;
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let c = self.px[yy * w + xx];
                        for k in 0..3 {
                            s[k] += c[k];
                        }
                        n += 1.0;
                    }
                }
                px[y * w + x] = s.map(|v| v / n);
            }
        }
        LabImage { width: w, height: h, px }
    }
}

/// Euclidean distance between two colors.
pub fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// Box means and spreads of an image, from summed-area tables of L, a, b and L² + a² + b².
#[derive(Debug)]
pub struct BoxStats {
    w: usize,
    h: usize,
    sums: [Vec<f64>; 4],
}

impl BoxStats {
    pub fn of(img: &LabImage) -> Self {
        let (w, h) = (img.width, img.height);
        BoxStats {
            w,
            h,
            sums: [
                integral(w, h, |i| img.px[i][0]),
                integral(w, h, |i| img.px[i][1]),
                integral(w, h, |i| img.px[i][2]),
                integral(w, h, |i| img.px[i].iter().map(|v| v * v).sum()),
            ],
        }
    }

    /// Mean color and total variance over the square of radius `r` around (x, y), clipped to the
    /// image.
    pub fn at(&self, x: usize, y: usize, r: usize) -> ([f64; 3], f64) {
        let (w, h) = (self.w, self.h);
        let (x0, x1, y0, y1) =
            (x.saturating_sub(r), (x + r + 1).min(w), y.saturating_sub(r), (y + r + 1).min(h));
        let n = ((x1 - x0) * (y1 - y0)) as f64;
        let box_sum = |t: &Vec<f64>| {
            t[y1 * (w + 1) + x1] - t[y0 * (w + 1) + x1] - t[y1 * (w + 1) + x0] + t[y0 * (w + 1) + x0]
        };
        let mean = [box_sum(&self.sums[0]) / n, box_sum(&self.sums[1]) / n, box_sum(&self.sums[2]) / n];
        let var = (box_sum(&self.sums[3]) / n - mean.iter().map(|v| v * v).sum::<f64>()).max(0.0);
        (mean, var)
    }

    /// Whether (x, y) lies in a smooth area: the spread of the image (the smoothed source) in the
    /// window of radius [`SMOOTH_RADIUS`] is under [`SMOOTH_SPREAD`].
    pub fn smooth(&self, x: usize, y: usize) -> bool {
        self.at(x, y, SMOOTH_RADIUS).1 < SMOOTH_SPREAD * SMOOTH_SPREAD
    }
}

/// Summed-area table of a per-pixel value, (w + 1) × (h + 1).
fn integral(w: usize, h: usize, f: impl Fn(usize) -> f64) -> Vec<f64> {
    let mut t = vec![0.0; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0.0;
        for x in 0..w {
            row += f(y * w + x);
            t[(y + 1) * (w + 1) + x + 1] = t[y * (w + 1) + x + 1] + row;
        }
    }
    t
}

/// The salient pixels of the source: center-surround pop-out in Oklab (docs/research/10 §2.1).
/// Each pixel (smoothed 3×3) is compared with the mean of a square surround at five scales
/// ([`SURROUND`]); it is salient at a scale when its distance to that mean is at least
/// [`SALIENT_CONTRAST`] and at least [`SALIENT_Z`] times the surround's spread (the root of its
/// total variance, floored at [`SPREAD_FLOOR`]). Returns, per pixel, the surround mean of the
/// scale where it pops out most, or `None`.
pub fn salient_pixels(source: &LabImage) -> Vec<Option<[f64; 3]>> {
    let (w, h) = (source.width, source.height);
    let s = source.smoothed();
    let stats = BoxStats::of(&s);
    let radii = radii(w, h);
    let mut out = vec![None; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = s.px[y * w + x];
            let mut best: Option<(f64, [f64; 3])> = None;
            for &r in &radii {
                let (mean, var) = stats.at(x, y, r);
                let contrast = dist(c, mean);
                let z = contrast / (var + SPREAD_FLOOR * SPREAD_FLOOR).sqrt();
                if contrast >= SALIENT_CONTRAST && z >= SALIENT_Z && best.is_none_or(|(b, _)| z > b) {
                    best = Some((z, mean));
                }
            }
            out[y * w + x] = best.map(|(_, m)| m);
        }
    }
    out
}

/// The surround radii of an image (px), increasing.
fn radii(w: usize, h: usize) -> Vec<usize> {
    let short = w.min(h) as f64;
    let mut radii: Vec<usize> =
        SURROUND.iter().map(|f| ((short * f).round() as usize).max(MIN_SURROUND)).collect();
    radii.dedup();
    radii
}

/// A salient zone of the source.
#[derive(Debug, Clone, PartialEq)]
pub struct Salient {
    /// Its pixels, increasing.
    pub pixels: Vec<usize>,
    /// Mean colors (Oklab ×100) of the source over the zone, and of its surround.
    pub source: [f64; 3],
    pub surround: [f64; 3],
    /// An element of a texture (many similar zones around it), not a detail of its own.
    pub texture: bool,
}

impl Salient {
    /// Distance between the zone's color and its surround's: how much it stands out (its
    /// priority).
    pub fn contrast(&self) -> f64 {
        dist(self.source, self.surround)
    }

    /// Hue of the zone's color (degrees, 0..360), `None` when it is neutral.
    pub fn hue(&self) -> Option<f64> {
        let [_, a, b] = self.source;
        (hypot(a, b) >= GRAY_CHROMA).then(|| atan2(b, a).to_degrees().rem_euclid(360.0))
    }
}

/// The salient zones of the source: 8-connected components of salient pixels of at least
/// [`MIN_ZONE`] px, a pixel joining a neighbor of a similar color, closer than [`SIMILAR`] (the
/// stripes of a multicolored object are zones of their own). The zones with at least
/// [`TEXTURE_NEIGHBORS`] similar zones around them are flagged as texture elements.
pub fn salient_zones(source: &LabImage) -> Vec<Salient> {
    let (w, h) = (source.width, source.height);
    let salient = salient_pixels(source);
    let mut seen = vec![false; w * h];
    let mut zones = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || salient[start].is_none() {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut pixels = Vec::new();
        while let Some(i) = stack.pop() {
            pixels.push(i);
            let (x, y) = (i % w, i / w);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = yy * w + xx;
                    if !seen[j] && salient[j].is_some() && dist(source.px[i], source.px[j]) < SIMILAR {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if pixels.len() < MIN_ZONE {
            continue;
        }
        pixels.sort_unstable();
        let mean = |f: &dyn Fn(usize) -> [f64; 3]| mean_over(&pixels, f);
        let src = mean(&|i| source.px[i]);
        let surround = mean(&|i| salient[i].unwrap_or_default());
        zones.push(Salient { pixels, source: src, surround, texture: false });
    }
    // Texture elements: many similar zones close together.
    let reach = 2.0 * radii(w, h).last().copied().unwrap_or(MIN_SURROUND) as f64;
    let centers: Vec<(f64, f64)> = zones
        .iter()
        .map(|z| {
            let n = z.pixels.len() as f64;
            let (sx, sy) =
                z.pixels.iter().fold((0.0, 0.0), |(sx, sy), &i| (sx + (i % w) as f64, sy + (i / w) as f64));
            (sx / n, sy / n)
        })
        .collect();
    let texture: Vec<bool> = (0..zones.len())
        .map(|a| {
            let near = (0..zones.len())
                .filter(|&b| {
                    b != a
                        && hypot(centers[a].0 - centers[b].0, centers[a].1 - centers[b].1) <= reach
                        && dist(zones[a].source, zones[b].source) < SIMILAR
                })
                .count();
            near >= TEXTURE_NEIGHBORS
        })
        .collect();
    for (z, t) in zones.iter_mut().zip(texture) {
        z.texture = t;
    }
    zones
}

/// The mean of `f` over `pixels`, summed in their order.
pub fn mean_over(pixels: &[usize], f: &dyn Fn(usize) -> [f64; 3]) -> [f64; 3] {
    let mut s = [0.0; 3];
    for &i in pixels {
        let c = f(i);
        for k in 0..3 {
            s[k] += c[k];
        }
    }
    s.map(|v| v / pixels.len() as f64)
}

/// A smooth area of the source: a 4-connected region of pixels in a smooth window.
#[derive(Debug, Clone, PartialEq)]
pub struct SmoothArea {
    /// Its pixels, increasing.
    pub pixels: Vec<usize>,
    /// Mean slope of the smoothed source over the area (ΔE per px).
    pub slope: f64,
    /// Span of its colors: that of the uniform ramp of the same total variance, `√(12 σ²)`
    /// (ΔE).
    pub span: f64,
}

impl SmoothArea {
    /// A gradient (its colors span at least [`GRADIENT_SPAN`]), not a flat area.
    pub fn gradient(&self) -> bool {
        self.span >= GRADIENT_SPAN
    }
}

/// The smooth areas of the source of at least [`MIN_SMOOTH_SHARE`] of the image and
/// [`MIN_SMOOTH_PIXELS`]: the pixels where the smoothed source spreads less than
/// [`SMOOTH_SPREAD`] within [`SMOOTH_RADIUS`] (the smoothness test of the benchmark's seams),
/// grouped into 4-connected regions, with their slope and span. Both flat areas and gradients
/// are returned ([`SmoothArea::gradient`]).
pub fn smooth_areas(source: &LabImage) -> Vec<SmoothArea> {
    let (w, h) = (source.width, source.height);
    let s = source.smoothed();
    let stats = BoxStats::of(&s);
    let smooth: Vec<bool> = (0..w * h).map(|i| stats.smooth(i % w, i / w)).collect();
    let min = ((w * h) as f64 * MIN_SMOOTH_SHARE).ceil().max(MIN_SMOOTH_PIXELS as f64) as usize;
    // Slope: central differences of the smoothed source (one-sided at the borders).
    let slope = |i: usize| {
        let (x, y) = (i % w, i / w);
        let diff = |a: usize, b: usize, span: usize| {
            if span == 0 { 0.0 } else { dist(s.px[a], s.px[b]) / span as f64 }
        };
        let (xl, xr) = (x.saturating_sub(1), (x + 1).min(w - 1));
        let (yu, yd) = (y.saturating_sub(1), (y + 1).min(h - 1));
        let gx = diff(y * w + xl, y * w + xr, xr - xl);
        let gy = diff(yu * w + x, yd * w + x, yd - yu);
        hypot(gx, gy)
    };
    let mut seen = vec![false; w * h];
    let mut areas = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || !smooth[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let mut pixels = Vec::new();
        while let Some(i) = stack.pop() {
            pixels.push(i);
            let (x, y) = (i % w, i / w);
            let next = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in next.into_iter().flatten() {
                if !seen[j] && smooth[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        if pixels.len() < min {
            continue;
        }
        pixels.sort_unstable();
        let n = pixels.len() as f64;
        let mean = mean_over(&pixels, &|i| s.px[i]);
        let var = pixels
            .iter()
            .map(|&i| {
                let d = dist(s.px[i], mean);
                d * d
            })
            .sum::<f64>()
            / n;
        let slope = pixels.iter().map(|&i| slope(i)).sum::<f64>() / n;
        areas.push(SmoothArea { pixels, slope, span: (12.0 * var).sqrt() });
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image from a function of (x, y) giving Oklab ×100.
    fn lab(w: usize, h: usize, f: impl Fn(usize, usize) -> [f64; 3]) -> LabImage {
        LabImage { width: w, height: h, px: (0..w * h).map(|i| f(i % w, i / w)).collect() }
    }

    #[test]
    fn a_ramp_is_one_smooth_gradient_and_a_flat_field_is_flat() {
        let (w, h) = (200, 60);
        // 40 → 70 in lightness over the width: 0.15 ΔE per px, a span of 30.
        let ramp = lab(w, h, |x, _| [40.0 + 30.0 * x as f64 / (w - 1) as f64, 0.0, 0.0]);
        let areas = smooth_areas(&ramp);
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].pixels.len(), w * h);
        assert!(areas[0].gradient());
        assert!((areas[0].slope - 30.0 / 199.0).abs() < 0.01, "{}", areas[0].slope);
        assert!((areas[0].span - 30.0).abs() < 1.0, "{}", areas[0].span);
        let flat = smooth_areas(&lab(w, h, |_, _| [50.0, 2.0, 3.0]));
        assert_eq!(flat.len(), 1);
        assert!(!flat[0].gradient());
    }

    #[test]
    fn an_edge_splits_smooth_areas_and_a_texture_has_none() {
        let (w, h) = (200, 100);
        let halves = lab(w, h, |x, _| if x < 100 { [30.0, 0.0, 0.0] } else { [80.0, 0.0, 0.0] });
        assert_eq!(smooth_areas(&halves).len(), 2);
        let checker = lab(w, h, |x, y| [50.0 + if (x / 5 + y / 5) % 2 == 0 { 8.0 } else { -8.0 }, 0.0, 0.0]);
        assert_eq!(smooth_areas(&checker), Vec::new());
    }

    #[test]
    fn a_vivid_spot_is_salient_with_its_hue() {
        let (w, h) = (160, 120);
        let img = lab(w, h, |x, y| {
            if (x as i64 - 80).pow(2) + (y as i64 - 60).pow(2) <= 25 {
                [60.0, 20.0, 12.0]
            } else {
                [50.0, -3.0, -10.0]
            }
        });
        let zones = salient_zones(&img);
        assert_eq!(zones.len(), 1);
        assert!(!zones[0].texture);
        assert!(zones[0].contrast() > 20.0);
        let hue = zones[0].hue().expect("a red spot has a hue");
        assert!(hue > 20.0 && hue < 40.0, "{hue}");
    }

    #[test]
    fn the_analyses_are_deterministic() {
        let img = RgbaImage::new(
            64,
            48,
            (0..64 * 48).flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 5) as u8, 90, 255]).collect(),
        )
        .expect("a 64 × 48 image");
        let lab = LabImage::of(&img);
        assert_eq!(smooth_areas(&lab), smooth_areas(&lab));
        assert_eq!(salient_zones(&lab), salient_zones(&lab));
    }
}
