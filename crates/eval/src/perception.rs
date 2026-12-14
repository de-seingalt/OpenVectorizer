//! Perceptual metrics of the detail triage (docs/research/10-perception.md, docs/ALGORITHM.md
//! §20.4): **gradient seams**, the output color boundaries that lie where the source has no real
//! edge (posterization bands across a smooth gradient), and **salient-zone fidelity**, how well
//! the output keeps the colors of the small zones that pop out of their surroundings.
//!
//! Both read the source (the reference) and the rendered output composited on white, in Oklab
//! ×100 (the units of [`crate::Metrics::delta_e_mean`], where about 2 is one just-noticeable
//! difference). Everything is computed in f64 in a fixed order: deterministic.

use openvectorizer_core::RgbaImage;
use openvectorizer_core::perception::{BoxStats, dist, mean_over};
pub use openvectorizer_core::perception::{JND, LabImage, SIMILAR};

/// \[perception] A step of the output is a visible boundary when the colors on either side
/// differ by at least this much (one JND).
const SEAM_VISIBLE: f64 = JND;
/// \[perception] The source has a real edge across a crack when its smoothed colors on either
/// side differ by at least this much (two JNDs) …
const SEAM_EDGE: f64 = 2.0 * JND;
/// \[perception] … or by at least this share of the output step: a source change that explains
/// most of the output step is an edge (or a steep ramp) the output follows.
const SEAM_EXPLAINED: f64 = 0.5;
/// \[perception] A salient zone is lost when the output's mean color over it is further from the
/// source's than this share of the zone's contrast with its surround (melted into it) …
const LOST_SHARE: f64 = 0.5;
/// \[perception] … or than this (five JNDs: another color, such as a red spot drawn magenta) …
const LOST_ALTERED: f64 = 5.0 * JND;
/// \[perception] … and than this floor (two JNDs).
const LOST_FLOOR: f64 = 2.0 * JND;

/// An image in Oklab ×100, composited on white, with the benchmark's own conversion
/// ([`crate::oklab`], the one of its ΔE).
pub fn lab_of(img: &RgbaImage) -> LabImage {
    let px = img
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| crate::oklab(crate::over_white(p)).map(|v| v * 100.0))
        .collect();
    LabImage { width: img.width() as usize, height: img.height() as usize, px }
}

/// The cracks (pairs of 4-neighbors) where the output has a visible boundary that the source
/// does not explain: a seam of posterization across a smooth area. Returns one flag per pixel
/// (the pixel before the crack) and the number of seam cracks.
///
/// A crack between p and q (q the next pixel along x or y) is an output boundary when its own
/// step is a local maximum across the crack (so an anti-aliased step is counted once) and the
/// colors one pixel beyond, at p − 1 and q + 1, differ by at least [`SEAM_VISIBLE`]. It is a seam
/// when the source, smoothed 3×3, differs over the same span by less than [`SEAM_EDGE`] and
/// less than [`SEAM_EXPLAINED`] of that output step, in a smooth area ([`BoxStats::smooth`]).
pub fn seams(source: &LabImage, output: &LabImage) -> (Vec<bool>, u64) {
    let (w, h) = (source.width, source.height);
    let smooth = source.smoothed();
    let stats = BoxStats::of(&smooth);
    let mut flags = vec![false; w * h];
    let mut count = 0u64;
    // (index step, length along the axis, position of a pixel along it).
    for (step, len, along) in [(1usize, w, 0usize), (w, h, 1usize)] {
        for i in 0..w * h {
            let pos = if along == 0 { i % w } else { i / w };
            if pos + 1 >= len {
                continue;
            }
            let (p, q) = (i, i + step);
            let o = &output.px;
            let d = dist(o[p], o[q]);
            let before = if pos >= 1 { dist(o[p - step], o[p]) } else { 0.0 };
            let after = if pos + 2 < len { dist(o[q], o[q + step]) } else { 0.0 };
            if !(d >= before && d > after) {
                continue;
            }
            let (a, b) = (if pos >= 1 { p - step } else { p }, if pos + 2 < len { q + step } else { q });
            let visible = dist(o[a], o[b]);
            if visible < SEAM_VISIBLE {
                continue;
            }
            let explained = dist(smooth.px[a], smooth.px[b]);
            if explained < SEAM_EDGE && explained < SEAM_EXPLAINED * visible && stats.smooth(p % w, p / w) {
                flags[p] = true;
                count += 1;
            }
        }
    }
    (flags, count)
}

/// A salient zone of the source and how the output kept it.
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub pixels: Vec<usize>,
    /// Mean colors (Oklab ×100) of the source and the output over the zone, and of the source's
    /// surround.
    pub source: [f64; 3],
    pub output: [f64; 3],
    pub surround: [f64; 3],
    pub lost: bool,
}

impl Zone {
    /// Distance between the zone's source color and its surround's.
    pub fn contrast(&self) -> f64 {
        dist(self.source, self.surround)
    }

    /// Distance between the output's mean color over the zone and the source's.
    pub fn error(&self) -> f64 {
        dist(self.output, self.source)
    }
}

/// The salient zones of the source ([`openvectorizer_core::perception::salient_zones`]), less
/// the texture elements, and how `output` kept them: a zone is lost when the output's mean color
/// over it is further from the source's than [`LOST_SHARE`] of the zone's contrast or than
/// [`LOST_ALTERED`], and than [`LOST_FLOOR`].
pub fn salient_zones(source: &LabImage, output: &LabImage) -> Vec<Zone> {
    openvectorizer_core::perception::salient_zones(source)
        .into_iter()
        .filter(|z| !z.texture)
        .map(|z| {
            let out = mean_over(&z.pixels, &|i| output.px[i]);
            let mut zone =
                Zone { pixels: z.pixels, source: z.source, output: out, surround: z.surround, lost: false };
            zone.lost = zone.error() > LOST_FLOOR.max((LOST_SHARE * zone.contrast()).min(LOST_ALTERED));
            zone
        })
        .collect()
}

/// The triage metrics of one (source, output) pair.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Triage {
    /// Seam cracks per megapixel of the source.
    pub seam_per_mp: f64,
    pub zones: u32,
    pub lost: u32,
    /// Per-pixel ΔE (Oklab ×100) over the pixels of the salient zones: mean and 95th percentile.
    pub delta_e_mean: f64,
    pub delta_e_p95: f64,
}

/// \[definition] Colorfulness under which an image counts as without color: the bottom of the
/// "slightly colorful" class of Hasler and Süsstrunk (2003), whose "not colorful" class is 0.
pub const COLORFUL: f64 = 15.0;

/// Colorfulness of an image composited on white (Hasler and Süsstrunk 2003): the engine's own
/// measurement ([`openvectorizer_core::raster::colorfulness`]), shared so that the benchmark and
/// the interface report the same number. A lower value on the output is a duller image.
pub fn colorfulness(img: &RgbaImage) -> f64 {
    openvectorizer_core::raster::colorfulness::colorfulness(img)
}

/// Seams and salient zones of `output` against `source`, with a map: the source dimmed to gray,
/// seams in red, salient zones kept in green and lost in magenta.
pub fn triage(source: &LabImage, output: &LabImage, des: &[f64]) -> (Triage, Vec<Zone>, Vec<bool>) {
    let (seam_flags, seam_count) = seams(source, output);
    let zones = salient_zones(source, output);
    let mut errors: Vec<f64> = zones.iter().flat_map(|z| z.pixels.iter().map(|&i| des[i])).collect();
    let n = errors.len();
    let (mean, p95) = if n == 0 {
        (0.0, 0.0)
    } else {
        let mean = errors.iter().sum::<f64>() / n as f64;
        errors.sort_by(f64::total_cmp);
        (mean, errors[((n as f64 * 0.95) as usize).min(n - 1)])
    };
    let area = (source.width * source.height).max(1) as f64;
    let t = Triage {
        seam_per_mp: seam_count as f64 / area * 1e6,
        zones: zones.len() as u32,
        lost: zones.iter().filter(|z| z.lost).count() as u32,
        delta_e_mean: mean,
        delta_e_p95: p95,
    };
    (t, zones, seam_flags)
}

/// The map of [`triage`]: RGBA, the source's lightness as a dim gray, seams red, salient zones
/// green when kept and magenta when lost.
pub fn triage_map(source: &LabImage, zones: &[Zone], seams: &[bool]) -> Vec<u8> {
    let mut out: Vec<[u8; 4]> = source
        .px
        .iter()
        .map(|c| {
            let g = (c[0].clamp(0.0, 100.0) * 1.2 + 60.0) as u8;
            [g, g, g, 255]
        })
        .collect();
    for z in zones {
        let color = if z.lost { [230, 0, 230, 255] } else { [0, 200, 60, 255] };
        for &i in &z.pixels {
            out[i] = color;
        }
    }
    for (o, &s) in out.iter_mut().zip(seams) {
        if s {
            *o = [255, 30, 0, 255];
        }
    }
    out.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image from a function of (x, y) giving Oklab ×100.
    fn lab(w: usize, h: usize, f: impl Fn(usize, usize) -> [f64; 3]) -> LabImage {
        LabImage { width: w, height: h, px: (0..w * h).map(|i| f(i % w, i / w)).collect() }
    }

    /// A smooth horizontal ramp of lightness, 40 → 70 over the width.
    fn ramp(x: usize, w: usize) -> f64 {
        40.0 + 30.0 * x as f64 / (w - 1) as f64
    }

    #[test]
    fn posterized_ramp_has_seams_and_smooth_output_has_none() {
        let (w, h) = (200, 50);
        let source = lab(w, h, |x, _| [ramp(x, w), 0.0, 0.0]);
        // Five flat bands: four visible steps of 6, each a full column of cracks.
        let bands = lab(w, h, |x, _| [40.0 + 6.0 * (x * 5 / w) as f64 + 3.0, 0.0, 0.0]);
        let (_, n) = seams(&source, &bands);
        assert_eq!(n, 4 * h as u64);
        let (_, n) = seams(&source, &source);
        assert_eq!(n, 0, "a faithful ramp has no seam");
    }

    #[test]
    fn real_edge_is_not_a_seam() {
        let (w, h) = (100, 40);
        let source = lab(w, h, |x, _| if x < 50 { [30.0, 0.0, 0.0] } else { [80.0, 10.0, 0.0] });
        // Same edge, output slightly off in color and anti-aliased over two pixels.
        let output = lab(w, h, |x, _| match x {
            0..49 => [31.0, 0.0, 0.0],
            49 => [45.0, 3.0, 0.0],
            50 => [65.0, 7.0, 0.0],
            _ => [79.0, 10.0, 0.0],
        });
        let (_, n) = seams(&source, &output);
        assert_eq!(n, 0);
    }

    #[test]
    fn anti_aliased_band_step_counts_once() {
        let (w, h) = (100, 10);
        let source = lab(w, h, |x, _| [ramp(x, w), 0.0, 0.0]);
        let output = lab(w, h, |x, _| match x {
            0..50 => [48.0, 0.0, 0.0],
            50 => [51.0, 0.0, 0.0],
            _ => [54.0, 0.0, 0.0],
        });
        let (_, n) = seams(&source, &output);
        assert_eq!(n, h as u64);
    }

    /// A shallow blue ramp with small spots: three yellow (one hue), one orange, one red.
    /// A spot: center x, y, radius, color.
    type Spot = (usize, usize, usize, [f64; 3]);

    fn spots_scene(w: usize, h: usize) -> (LabImage, Vec<Spot>) {
        let yellow = [90.0, -2.0, 17.0];
        let spots = vec![
            (40, 40, 3, yellow),
            (120, 60, 5, yellow),
            (200, 150, 8, yellow),
            (80, 160, 4, [70.0, 12.0, 14.0]),
            (220, 50, 6, [63.0, 22.0, 12.0]),
        ];
        let s = spots.clone();
        let img = lab(w, h, move |x, y| {
            for &(cx, cy, r, c) in &s {
                if (x as i64 - cx as i64).pow(2) + (y as i64 - cy as i64).pow(2) <= (r * r) as i64 {
                    return c;
                }
            }
            [45.0 + 20.0 * y as f64 / h as f64, -5.0, -10.0 - 3.0 * x as f64 / w as f64]
        });
        (img, spots)
    }

    #[test]
    fn small_vivid_spots_are_salient_and_the_gradient_is_not() {
        let (w, h) = (256, 200);
        let (source, spots) = spots_scene(w, h);
        let zones = salient_zones(&source, &source);
        assert_eq!(
            zones.len(),
            spots.len(),
            "{:?}",
            zones.iter().map(|z| z.pixels.len()).collect::<Vec<_>>()
        );
        for &(cx, cy, _, _) in &spots {
            assert!(zones.iter().any(|z| z.pixels.contains(&(cy * w + cx))), "spot at {cx},{cy}");
        }
        assert!(zones.iter().all(|z| !z.lost));
    }

    #[test]
    fn a_spot_melted_into_its_surround_is_lost() {
        let (w, h) = (256, 200);
        let (source, spots) = spots_scene(w, h);
        // The output drops the largest yellow spot (painted with the background) and dulls the
        // red one halfway to gray.
        let (bx, by, br, _) = spots[2];
        let (rx, ry, rr, _) = spots[4];
        let output = lab(w, h, |x, y| {
            let i = y * w + x;
            let inside = |cx: usize, cy: usize, r: usize| {
                (x as i64 - cx as i64).pow(2) + (y as i64 - cy as i64).pow(2) <= (r * r) as i64
            };
            if inside(bx, by, br) {
                [45.0 + 20.0 * y as f64 / h as f64, -5.0, -10.0]
            } else if inside(rx, ry, rr) {
                [55.0, 4.0, -2.0]
            } else {
                source.px[i]
            }
        });
        let zones = salient_zones(&source, &output);
        let lost: Vec<usize> = zones.iter().filter(|z| z.lost).map(|z| z.pixels[0]).collect();
        assert_eq!(lost.len(), 2, "{zones:?}");
    }

    #[test]
    fn a_spot_drawn_in_another_hue_is_lost() {
        let (w, h) = (256, 200);
        let (source, spots) = spots_scene(w, h);
        // The red spot drawn magenta: still far from its surround, but another color.
        let (rx, ry, rr, _) = spots[4];
        let output = lab(w, h, |x, y| {
            if (x as i64 - rx as i64).pow(2) + (y as i64 - ry as i64).pow(2) <= (rr * rr) as i64 {
                [60.0, 24.0, -4.0]
            } else {
                source.px[y * w + x]
            }
        });
        let zones = salient_zones(&source, &output);
        assert_eq!(zones.iter().filter(|z| z.lost).count(), 1);
    }

    #[test]
    fn stripes_of_a_multicolored_object_are_zones_of_their_own() {
        // A 30 × 40 object of red and yellow stripes on a sky ramp, drawn in one brown by the
        // output: its mean color is about kept, but each stripe is lost.
        let (w, h) = (300, 240);
        let inside = |x: usize, y: usize| (130..160).contains(&x) && (100..140).contains(&y);
        let stripe =
            |y: usize| if (y / 8).is_multiple_of(2) { [62.0, 20.0, 12.0] } else { [88.0, -2.0, 17.0] };
        let source = lab(w, h, |x, y| {
            if inside(x, y) { stripe(y) } else { [60.0 + 10.0 * y as f64 / h as f64, -3.0, -12.0] }
        });
        let output = lab(w, h, |x, y| if inside(x, y) { [75.0, 9.0, 14.0] } else { source.px[y * w + x] });
        let zones = salient_zones(&source, &output);
        assert!(zones.len() >= 4, "{}", zones.len());
        assert!(zones.iter().all(|z| z.lost));
    }

    #[test]
    fn edges_of_large_regions_are_not_salient() {
        // Two halves of very different colors: contrast but no pop-out.
        let (w, h) = (200, 200);
        let source = lab(w, h, |x, _| if x < 100 { [30.0, 0.0, -10.0] } else { [80.0, 5.0, 15.0] });
        assert_eq!(salient_zones(&source, &source).len(), 0);
    }

    #[test]
    fn texture_hides_a_weak_spot_but_not_a_vivid_one() {
        let (w, h) = (200, 200);
        // A checker of ±6 lightness (spread 6), a weak spot (+8) and a vivid one.
        let source = lab(w, h, |x, y| {
            let d = |cx: i64, cy: i64| (x as i64 - cx).pow(2) + (y as i64 - cy).pow(2);
            if d(60, 60) <= 25 {
                [58.0, 0.0, 0.0]
            } else if d(140, 140) <= 25 {
                [75.0, 5.0, 30.0]
            } else {
                [50.0 + if (x / 4 + y / 4).is_multiple_of(2) { 6.0 } else { -6.0 }, 0.0, 0.0]
            }
        });
        let zones = salient_zones(&source, &source);
        assert!(zones.iter().any(|z| z.pixels.contains(&(140 * w + 140))));
        assert!(!zones.iter().any(|z| z.pixels.contains(&(60 * w + 60))));
    }

    #[test]
    fn many_similar_specks_are_texture() {
        // A grid of 49 identical bright specks on a flat field: a texture, no salient zone; one
        // red speck among them still pops out.
        let (w, h) = (200, 200);
        let source = lab(w, h, |x, y| {
            let (gx, gy) = (x % 25, y % 25);
            if (10..14).contains(&gx) && (10..14).contains(&gy) {
                if x / 25 == 3 && y / 25 == 3 { [60.0, 25.0, 15.0] } else { [80.0, 0.0, 0.0] }
            } else {
                [50.0, 0.0, 0.0]
            }
        });
        let zones = salient_zones(&source, &source);
        assert_eq!(zones.len(), 1, "{:?}", zones.iter().map(|z| z.pixels[0]).collect::<Vec<_>>());
        assert!(zones[0].pixels.contains(&(87 * w + 87)));
    }

    #[test]
    fn colorfulness_falls_when_colors_are_dulled() {
        let vivid: Vec<u8> = (0..64 * 64)
            .flat_map(|i| if i % 2 == 0 { [230, 30, 40, 255] } else { [30, 90, 220, 255] })
            .collect();
        let dull: Vec<u8> = (0..64 * 64)
            .flat_map(|i| if i % 2 == 0 { [150, 90, 95, 255] } else { [90, 105, 150, 255] })
            .collect();
        let gray = vec![128u8; 64 * 64 * 4];
        let m = |d: Vec<u8>| colorfulness(&RgbaImage::new(64, 64, d).expect("image"));
        let (v, d, g) = (m(vivid), m(dull), m(gray));
        assert!(v > 2.0 * d && d > COLORFUL, "{v} {d}");
        assert!(g < 1e-9, "{g}");
    }

    /// A synthetic scene of the benchmark, rendered (testdata/synthetic).
    fn scene(name: &str) -> RgbaImage {
        let path = format!("{}/../../testdata/synthetic/{name}.svg", env!("CARGO_MANIFEST_DIR"));
        let svg = std::fs::read_to_string(&path).expect("a synthetic scene");
        let size = |attr: &str| -> u32 {
            let at = svg.find(&format!("{attr}=\"")).expect("a size") + attr.len() + 2;
            svg[at..].split('"').next().and_then(|v| v.parse().ok()).expect("a number")
        };
        crate::render_svg(&svg, size("width"), size("height")).expect("rendered")
    }

    /// The engine's analyses on scenes 08 to 10 (docs/ALGORITHM.md §7.5): the spots are salient
    /// zones, each with the hue of its paint; the backgrounds are smooth gradients.
    #[test]
    fn synthetic_spots_are_salient_and_their_ramps_smooth() {
        use openvectorizer_core::perception::{salient_zones, smooth_areas};
        // (Scene, spots, the largest gradient's share of the image at least.)
        for (name, spots, share) in [
            ("08-water-gradient-spots", 7, 0.9),
            ("09-radial-gradient-spots", 6, 0.9),
            ("10-sky-shared-hue", 6, 0.6),
        ] {
            let img = scene(name);
            let lab = LabImage::of(&img);
            let zones: Vec<_> = salient_zones(&lab).into_iter().filter(|z| !z.texture).collect();
            assert_eq!(zones.len(), spots, "{name}");
            assert!(zones.iter().all(|z| z.hue().is_some()), "{name}: the spots are colored");
            let areas = smooth_areas(&lab);
            let n = (lab.width * lab.height) as f64;
            let largest = areas.iter().filter(|a| a.gradient()).map(|a| a.pixels.len()).max().unwrap_or(0);
            assert!(largest as f64 >= share * n, "{name}: largest gradient {:.2}", largest as f64 / n);
            eprintln!(
                "{name}: {} zones, gradient {:.2}, {} areas",
                zones.len(),
                largest as f64 / n,
                areas.len()
            );
        }
    }

    #[test]
    fn triage_is_deterministic() {
        let (source, _) = spots_scene(128, 100);
        let des = vec![0.0; 128 * 100];
        let a = triage(&source, &source, &des);
        let b = triage(&source, &source, &des);
        assert_eq!(a.0, b.0);
    }
}
