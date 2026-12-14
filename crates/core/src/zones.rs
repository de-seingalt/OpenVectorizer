//! Similar-color zones (docs/UI.md, step 1): the image cut into zones of the same hue, whatever
//! their lightness and contrast, so that shading and lighting do not split a zone. An
//! inspection filter: nothing in the vectorization reads it.
//!
//! Method: each pixel's hue and chroma in Oklab's a/b plane (lightness is left out); pixels
//! under a chroma threshold are neutral (gray, black and white are one family). The hues are
//! grouped into families by leader clustering of their histogram (the most frequent hue first;
//! a hue joins the nearest family within the tolerance, else starts one), then each pixel takes
//! the family of its hue. Zones are the 4-connected components of one family; zones smaller
//! than the minimum area join the neighbor they share the longest border with.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::RgbaImage;
use crate::color::{Lab, oklab_to_srgb, srgb_to_oklab};
use crate::num::math::{atan2, sin_cos};

/// Settings of the similar-color zones.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ZoneSettings {
    /// Largest hue difference (degrees) inside a family, 1..=180.
    pub hue_tolerance: f32,
    /// Chroma (Oklab) under which a pixel is neutral, 0..=0.3.
    pub gray_chroma: f32,
    /// Zones smaller than this (px) join a neighbor, 0..=[`MAX_MIN_AREA`].
    pub min_area: u32,
    /// The image read: the pre-processed one (default) or the original, blurred by `blur` px
    /// (0..=[`crate::options::MAX_INPUT_BLUR`]).
    pub image: crate::options::InputImage,
    pub blur: f32,
}

/// \[taste] Default hue tolerance (degrees): shading keeps the hue within it, distinct paints
/// (red, orange, yellow) are further apart.
pub const HUE_TOLERANCE: f32 = 20.0;
/// \[perception] Default chroma of a neutral pixel: under it the hue of an 8-bit color is
/// unstable (a few codes of noise turn it around).
pub const GRAY_CHROMA: f32 = 0.04;
/// \[taste] Default smallest zone (px).
pub const MIN_AREA: u32 = 64;
/// \[budget] Largest minimum area accepted (px).
pub const MAX_MIN_AREA: u32 = 100_000;
/// \[definition] Pixels at least this opaque are colored; the others are left out.
const OPAQUE: u8 = 128;
/// \[numeric] Bins of the hue histogram (one per degree).
const HUE_BINS: usize = 360;
/// \[definition] Hue bin of the neutral pixels.
const NEUTRAL: u16 = HUE_BINS as u16;
/// \[taste] Lightness and chroma of the colors that paint the families on the map, and the
/// lightness of the zone outlines.
const PAINT_L: f32 = 0.72;
const PAINT_C: f32 = 0.13;
const OUTLINE_L: f32 = 0.3;
/// \[taste] Lightness of the neutral family on the map.
const NEUTRAL_L: f32 = 0.6;

impl Default for ZoneSettings {
    fn default() -> Self {
        Self {
            hue_tolerance: HUE_TOLERANCE,
            gray_chroma: GRAY_CHROMA,
            min_area: MIN_AREA,
            image: crate::options::InputImage::Preprocessed,
            blur: 0.0,
        }
    }
}

impl ZoneSettings {
    /// The settings brought into their ranges.
    #[must_use]
    pub fn clamped(self) -> Self {
        let finite = |v: f32, d: f32| if v.is_finite() { v } else { d };
        ZoneSettings {
            hue_tolerance: finite(self.hue_tolerance, HUE_TOLERANCE).clamp(1.0, 180.0),
            gray_chroma: finite(self.gray_chroma, GRAY_CHROMA).clamp(0.0, 0.3),
            min_area: self.min_area.min(MAX_MIN_AREA),
            image: self.image,
            blur: if self.blur.is_finite() {
                self.blur.clamp(0.0, crate::options::MAX_INPUT_BLUR)
            } else {
                0.0
            },
        }
    }
}

/// A family of zones: one hue (or neutral).
#[derive(Debug, Clone, PartialEq)]
pub struct Family {
    /// Mean hue (degrees, 0..360); `None` for the neutral family.
    pub hue: Option<f64>,
    pub pixels: u32,
    pub zones: u32,
    /// Color painting the family on the map (sRGB).
    pub color: [u8; 3],
}

/// The zones of an image.
#[derive(Debug, Clone)]
pub struct Zones {
    pub width: u32,
    pub height: u32,
    /// Zone of each pixel, [`u32::MAX`] where the pixel is transparent.
    pub zone: Vec<u32>,
    /// Family of each zone.
    pub family_of: Vec<u16>,
    /// The families: the neutral one first, then the hues by decreasing area.
    pub families: Vec<Family>,
}

/// The color that paints a family of hue `hue` (degrees; `None`: neutral) on a map (sRGB).
pub(crate) fn family_color(hue: Option<f64>) -> [u8; 3] {
    match hue {
        None => oklab_to_srgb(Lab { l: NEUTRAL_L, a: 0.0, b: 0.0 }),
        Some(h) => {
            let (sn, cs) = sin_cos(h.to_radians());
            oklab_to_srgb(Lab { l: PAINT_L, a: PAINT_C * cs as f32, b: PAINT_C * sn as f32 })
        }
    }
}

/// Circular distance between two hues (degrees).
pub(crate) fn hue_distance(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

fn find(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        let p = parent[i as usize];
        parent[i as usize] = parent[p as usize];
        i = p;
    }
    i
}

/// Neighbors right and below of pixel `i` (the left and upper ones are found from them).
fn forward(i: usize, w: usize, n: usize) -> [Option<usize>; 2] {
    [(i % w + 1 < w).then_some(i + 1), (i + w < n).then_some(i + w)]
}

/// The similar-color zones of `image`.
#[allow(clippy::too_many_lines)] // hue families, components, merges, numbering
pub fn zones(image: &RgbaImage, settings: &ZoneSettings) -> Zones {
    let s = settings.clamped();
    let (w, h) = (image.width() as usize, image.height() as usize);
    let n = w * h;
    let px = image.data().as_chunks::<4>().0;
    // Hue bin of each opaque pixel (`NEUTRAL`, or u16::MAX = transparent).
    let mut memo: std::collections::BTreeMap<[u8; 3], u16> = std::collections::BTreeMap::new();
    let mut histogram = [0u32; HUE_BINS];
    let bins: Vec<u16> = px
        .iter()
        .map(|p| {
            if p[3] < OPAQUE {
                return u16::MAX;
            }
            let bin = *memo.entry([p[0], p[1], p[2]]).or_insert_with(|| {
                let lab = srgb_to_oklab([p[0], p[1], p[2]]);
                let (a, b) = (f64::from(lab.a), f64::from(lab.b));
                if (a * a + b * b).sqrt() < f64::from(s.gray_chroma) {
                    NEUTRAL
                } else {
                    let hue = atan2(b, a).to_degrees().rem_euclid(360.0);
                    ((hue / 360.0 * HUE_BINS as f64) as usize).min(HUE_BINS - 1) as u16
                }
            });
            if bin != NEUTRAL {
                histogram[bin as usize] += 1;
            }
            bin
        })
        .collect();
    // Leader clustering of the hues, the most frequent first.
    let center_of = |b: usize| (b as f64 + 0.5) * 360.0 / HUE_BINS as f64;
    let mut order: Vec<usize> = (0..HUE_BINS).filter(|&b| histogram[b] > 0).collect();
    order.sort_by(|&a, &b| histogram[b].cmp(&histogram[a]).then(a.cmp(&b)));
    let tol = f64::from(s.hue_tolerance);
    let mut leaders: Vec<f64> = Vec::new();
    for &b in &order {
        let c = center_of(b);
        if !leaders.iter().any(|&l| hue_distance(l, c) <= tol) {
            leaders.push(c);
        }
    }
    // Each hue to its nearest leader; family 0 is the neutral one.
    let mut family_of_bin = [0u16; HUE_BINS + 1];
    for (b, slot) in family_of_bin.iter_mut().take(HUE_BINS).enumerate() {
        let c = center_of(b);
        let nearest = leaders
            .iter()
            .enumerate()
            .min_by(|x, y| hue_distance(*x.1, c).total_cmp(&hue_distance(*y.1, c)).then(x.0.cmp(&y.0)));
        *slot = nearest.map_or(0, |(k, _)| k as u16 + 1);
    }
    let family = |i: usize| -> Option<u16> {
        let b = bins[i];
        (b != u16::MAX).then(|| family_of_bin[b as usize])
    };
    // Connected components of one family.
    let mut parent: Vec<u32> = (0..n as u32).collect();
    for i in 0..n {
        let Some(f) = family(i) else { continue };
        for j in forward(i, w, n).into_iter().flatten() {
            if family(j) == Some(f) {
                let (a, b) = (find(&mut parent, i as u32), find(&mut parent, j as u32));
                if a != b {
                    parent[a.max(b) as usize] = a.min(b);
                }
            }
        }
    }
    let mut comp = vec![u32::MAX; n];
    let mut size: Vec<u32> = Vec::new();
    let mut comp_family: Vec<u16> = Vec::new();
    let mut index = vec![u32::MAX; n];
    for (i, c) in comp.iter_mut().enumerate() {
        let Some(f) = family(i) else { continue };
        let r = find(&mut parent, i as u32) as usize;
        if index[r] == u32::MAX {
            index[r] = size.len() as u32;
            size.push(0);
            comp_family.push(f);
        }
        *c = index[r];
        size[index[r] as usize] += 1;
    }
    drop(index);
    // Pixels of each component (CSR), for the merges.
    let m = size.len();
    let mut start = vec![0u32; m + 1];
    for &c in &comp {
        if c != u32::MAX {
            start[c as usize + 1] += 1;
        }
    }
    for k in 0..m {
        start[k + 1] += start[k];
    }
    let mut fill = start.clone();
    let mut members = vec![0u32; start[m] as usize];
    for (i, &c) in comp.iter().enumerate() {
        if c != u32::MAX {
            members[fill[c as usize] as usize] = i as u32;
            fill[c as usize] += 1;
        }
    }
    drop(fill);
    // Small components join the neighbor they share the longest border with, the smallest first.
    let mut merged: Vec<u32> = (0..m as u32).collect();
    let mut area = size.clone();
    let mut small: Vec<u32> = (0..m as u32).filter(|&c| size[c as usize] < s.min_area).collect();
    small.sort_by_key(|&c| (size[c as usize], c));
    let mut border: Vec<(u32, u32)> = Vec::new();
    for c in small {
        let root = find(&mut merged, c);
        if area[root as usize] >= s.min_area {
            continue;
        }
        border.clear();
        for &i in &members[start[c as usize] as usize..start[c as usize + 1] as usize] {
            let i = i as usize;
            let around = [
                (!i.is_multiple_of(w)).then(|| i - 1),
                (i >= w).then(|| i - w),
                (i % w + 1 < w).then_some(i + 1),
                (i + w < n).then_some(i + w),
            ];
            for j in around.into_iter().flatten() {
                if comp[j] == u32::MAX {
                    continue;
                }
                let other = find(&mut merged, comp[j]);
                if other != root {
                    match border.iter_mut().find(|b| b.0 == other) {
                        Some(b) => b.1 += 1,
                        None => border.push((other, 1)),
                    }
                }
            }
        }
        if let Some(&(target, _)) = border.iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))) {
            merged[root as usize] = target;
            area[target as usize] += area[root as usize];
        }
    }
    // Zones numbered in raster order of their first pixel.
    let mut number = vec![u32::MAX; m];
    let mut zone = vec![u32::MAX; n];
    let mut family_of: Vec<u16> = Vec::new();
    for i in 0..n {
        if comp[i] == u32::MAX {
            continue;
        }
        let r = find(&mut merged, comp[i]) as usize;
        if number[r] == u32::MAX {
            number[r] = family_of.len() as u32;
            family_of.push(comp_family[r]);
        }
        zone[i] = number[r];
    }
    // The families: mean hue (circular, weighted by the pixels), area and zones.
    let k = leaders.len() + 1;
    let mut sums = vec![(0.0f64, 0.0f64); k];
    let mut pixels = vec![0u32; k];
    let mut count = vec![0u32; k];
    for &f in &family_of {
        count[f as usize] += 1;
    }
    for &z in &zone {
        if z != u32::MAX {
            pixels[family_of[z as usize] as usize] += 1;
        }
    }
    for (b, &c) in histogram.iter().enumerate() {
        let (sn, cs) = sin_cos(center_of(b).to_radians());
        let f = family_of_bin[b] as usize;
        sums[f].0 += f64::from(c) * cs;
        sums[f].1 += f64::from(c) * sn;
    }
    let mut families: Vec<(usize, Family)> = (0..k)
        .map(|f| {
            let hue = (f > 0).then(|| atan2(sums[f].1, sums[f].0).to_degrees().rem_euclid(360.0));
            let color = family_color(hue);
            (f, Family { hue, pixels: pixels[f], zones: count[f], color })
        })
        .filter(|(f, fam)| *f == 0 || fam.pixels > 0)
        .collect();
    families[1..].sort_by(|a, b| b.1.pixels.cmp(&a.1.pixels).then(a.0.cmp(&b.0)));
    let mut renumber = vec![0u16; k];
    for (new, (old, _)) in families.iter().enumerate() {
        renumber[*old] = new as u16;
    }
    for f in &mut family_of {
        *f = renumber[*f as usize];
    }
    Zones {
        width: w as u32,
        height: h as u32,
        zone,
        family_of,
        families: families.into_iter().map(|(_, f)| f).collect(),
    }
}

impl Zones {
    /// The map: each zone painted with its family's color, its outline darker, transparent
    /// pixels clear (RGBA).
    pub fn paint(&self) -> Vec<u8> {
        let (w, n) = (self.width as usize, self.zone.len());
        let outline: Vec<[u8; 3]> = self
            .families
            .iter()
            .map(|f| match f.hue {
                None => oklab_to_srgb(Lab { l: OUTLINE_L, a: 0.0, b: 0.0 }),
                Some(h) => {
                    let (sn, cs) = sin_cos(h.to_radians());
                    oklab_to_srgb(Lab { l: OUTLINE_L, a: PAINT_C * cs as f32, b: PAINT_C * sn as f32 })
                }
            })
            .collect();
        let mut out = vec![0u8; n * 4];
        for i in 0..n {
            let z = self.zone[i];
            if z == u32::MAX {
                continue;
            }
            let f = self.family_of[z as usize] as usize;
            let edge = forward(i, w, n).into_iter().flatten().any(|j| self.zone[j] != z);
            let c = if edge { outline[f] } else { self.families[f].color };
            out[i * 4..i * 4 + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A red disc shaded from dark to light on a blue background shaded the other way, with a
    /// gray bar.
    fn scene() -> RgbaImage {
        let (w, h) = (80u32, 60u32);
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let t = f64::from(x) / f64::from(w);
                let (dx, dy) = (f64::from(x) - 30.0, f64::from(y) - 30.0);
                let p = if dx * dx + dy * dy < 400.0 {
                    let k = 0.4 + 0.6 * t;
                    [(230.0 * k) as u8, (30.0 * k) as u8, (40.0 * k) as u8]
                } else if x >= 70 {
                    [128, 128, 128]
                } else {
                    let k = 1.0 - 0.5 * t;
                    [(40.0 * k) as u8, (80.0 * k) as u8, (220.0 * k) as u8]
                };
                data.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        RgbaImage::new(w, h, data).expect("valid buffer")
    }

    #[test]
    fn shading_does_not_split_a_zone() {
        let z = zones(&scene(), &ZoneSettings::default());
        // The red disc, the blue background and the gray bar.
        assert_eq!(z.family_of.len(), 3, "{:?}", z.families);
        assert_eq!(z.families.len(), 3);
        assert!(z.families[0].hue.is_none() && z.families[0].pixels == 10 * 60);
        let disc = z.zone[30 * 80 + 30];
        assert_eq!(z.zone[30 * 80 + 15], disc, "dark and light parts of the disc");
        assert_eq!(z.paint().len(), 80 * 60 * 4);
    }

    #[test]
    fn small_zones_join_a_neighbor() {
        let mut image = scene();
        let (w, _) = (image.width() as usize, 0);
        // A 2 × 2 green speck in the background.
        let data = image.data().to_vec();
        let mut data = data;
        for (x, y) in [(60, 10), (61, 10), (60, 11), (61, 11)] {
            data[(y * w + x) * 4..(y * w + x) * 4 + 3].copy_from_slice(&[20, 200, 40]);
        }
        image = RgbaImage::new(image.width(), image.height(), data).expect("valid buffer");
        let kept = zones(&image, &ZoneSettings { min_area: 0, ..ZoneSettings::default() });
        assert_eq!(kept.family_of.len(), 4);
        let merged = zones(&image, &ZoneSettings::default());
        assert_eq!(merged.family_of.len(), 3);
        assert_eq!(merged.zone[10 * w + 60], merged.zone[5 * w + 60]);
    }
}
