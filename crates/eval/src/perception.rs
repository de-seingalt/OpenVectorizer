//! Perceptual metrics of the detail triage (docs/research/10-perception.md, docs/ALGORITHM.md
//! §20.4): **gradient seams**, the output color boundaries that lie where the source has no real
//! edge (posterization bands across a smooth gradient), and **salient-zone fidelity**, how well
//! the output keeps the colors of the small zones that pop out of their surroundings.
//!
//! Both read the source (the reference) and the rendered output composited on white, in Oklab
//! ×100 (the units of [`crate::Metrics::delta_e_mean`], where about 2 is one just-noticeable
//! difference). Everything is computed in f64 in a fixed order: deterministic.

use openvectorizer_core::RgbaImage;

/// \[perception] One just-noticeable difference, Oklab ×100 (about 0.02 in Oklab units).
pub const JND: f64 = 2.0;
/// \[perception] A step of the output is a visible boundary when the colors on either side
/// differ by at least this much (one JND).
const SEAM_VISIBLE: f64 = JND;
/// \[perception] The source has a real edge across a crack when its smoothed colors on either
/// side differ by at least this much (two JNDs) …
const SEAM_EDGE: f64 = 2.0 * JND;
/// \[perception] … or by at least this share of the output step: a source change that explains
/// most of the output step is an edge (or a steep ramp) the output follows.
const SEAM_EXPLAINED: f64 = 0.5;
/// \[perception] A seam lies in a smooth area: the spread of the smoothed source in a window of
/// radius [`SMOOTH_RADIUS`] around it is under one JND (a ramp of up to about 1 ΔE per pixel;
/// texture, such as ripples or foliage, is above).
const SMOOTH_SPREAD: f64 = JND;
/// \[taste] Radius of that window (px).
const SMOOTH_RADIUS: usize = 3;
/// \[taste] Radii of the surround windows, as shares of the image's shorter side (the
/// center-surround scales, docs/research/10-perception.md §2.1).
const SURROUND: [f64; 5] = [1.0 / 64.0, 1.0 / 32.0, 1.0 / 16.0, 1.0 / 8.0, 1.0 / 4.0];
/// \[budget] Smallest surround radius (px), for small images.
const MIN_SURROUND: usize = 3;
/// \[perception] Smallest center-surround contrast of a salient pixel: four JNDs, an obvious
/// difference.
const SALIENT_CONTRAST: f64 = 4.0 * JND;
/// \[perception] Smallest pop-out of a salient pixel: its distance to the surround mean in units
/// of the surround's own spread (the target–distractor contrast against the distractor spread).
const SALIENT_Z: f64 = 2.0;
/// \[perception] Floor of the surround spread: one JND (a uniform surround does not make an
/// invisible difference infinitely salient).
const SPREAD_FLOOR: f64 = JND;
/// \[taste] A salient zone with at least this many others of a similar color around it (within
/// twice the largest surround radius) is an element of a texture, not a detail of its own: the group
/// is seen as one textured region (docs/research/10-perception.md §2.2).
const TEXTURE_NEIGHBORS: usize = 5;
/// \[perception] Colors of zones closer than this (three JNDs) are similar.
const SIMILAR: f64 = 3.0 * JND;
/// \[taste] Smallest salient zone counted (px).
const MIN_ZONE: usize = 9;
/// \[perception] A salient zone is lost when the output's mean color over it is further from the
/// source's than this share of the zone's contrast with its surround (melted into it) …
const LOST_SHARE: f64 = 0.5;
/// \[perception] … or than this (five JNDs: another color, such as a red spot drawn magenta) …
const LOST_ALTERED: f64 = 5.0 * JND;
/// \[perception] … and than this floor (two JNDs).
const LOST_FLOOR: f64 = 2.0 * JND;

/// An image in Oklab ×100, composited on white.
#[derive(Debug, Clone)]
pub struct LabImage {
    pub width: usize,
    pub height: usize,
    pub px: Vec<[f64; 3]>,
}

impl LabImage {
    pub fn of(img: &RgbaImage) -> Self {
        let px = img
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| crate::oklab(crate::over_white(p)).map(|v| v * 100.0))
            .collect();
        LabImage { width: img.width() as usize, height: img.height() as usize, px }
    }

    /// 3×3 box mean (over the pixels inside the image).
    fn smoothed(&self) -> LabImage {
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

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The cracks (pairs of 4-neighbors) where the output has a visible boundary that the source
/// does not explain: a seam of posterization across a smooth area. Returns one flag per pixel
/// (the pixel before the crack) and the number of seam cracks.
///
/// A crack between p and q (q the next pixel along x or y) is an output boundary when its own
/// step is a local maximum across the crack (so an anti-aliased step is counted once) and the
/// colors one pixel beyond, at p − 1 and q + 1, differ by at least [`SEAM_VISIBLE`]. It is a seam
/// when the source, smoothed 3×3, differs over the same span by less than [`SEAM_EDGE`] and
/// less than [`SEAM_EXPLAINED`] of that output step, in a smooth area (the spread of the smoothed
/// source around p under [`SMOOTH_SPREAD`]).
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
            if explained < SEAM_EDGE
                && explained < SEAM_EXPLAINED * visible
                && stats.at(p % w, p / w, SMOOTH_RADIUS).1 < SMOOTH_SPREAD * SMOOTH_SPREAD
            {
                flags[p] = true;
                count += 1;
            }
        }
    }
    (flags, count)
}

/// Box means and spreads of an image, from summed-area tables of L, a, b and L² + a² + b².
struct BoxStats {
    w: usize,
    h: usize,
    sums: [Vec<f64>; 4],
}

impl BoxStats {
    fn of(img: &LabImage) -> Self {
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
    fn at(&self, x: usize, y: usize, r: usize) -> ([f64; 3], f64) {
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

/// The salient zones (8-connected components of salient pixels of at least [`MIN_ZONE`] px, a
/// pixel joining a neighbor of a similar color, closer than [`SIMILAR`]: the stripes of a
/// multicolored object are zones of their own; less the elements of textures: [`TEXTURE_NEIGHBORS`]) and how `output` kept them: a zone is
/// lost when the output's mean color over it is further from the source's than [`LOST_SHARE`] of
/// the zone's contrast or than [`LOST_ALTERED`], and than [`LOST_FLOOR`].
pub fn salient_zones(source: &LabImage, output: &LabImage) -> Vec<Zone> {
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
        let mean = |f: &dyn Fn(usize) -> [f64; 3]| {
            let mut s = [0.0; 3];
            for &i in &pixels {
                let c = f(i);
                for k in 0..3 {
                    s[k] += c[k];
                }
            }
            s.map(|v| v / pixels.len() as f64)
        };
        let src = mean(&|i| source.px[i]);
        let out = mean(&|i| output.px[i]);
        let surround = mean(&|i| salient[i].unwrap_or_default());
        let mut zone = Zone { pixels, source: src, output: out, surround, lost: false };
        zone.lost = zone.error() > LOST_FLOOR.max((LOST_SHARE * zone.contrast()).min(LOST_ALTERED));
        zones.push(zone);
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
                        && (centers[a].0 - centers[b].0).hypot(centers[a].1 - centers[b].1) <= reach
                        && dist(zones[a].source, zones[b].source) < SIMILAR
                })
                .count();
            near >= TEXTURE_NEIGHBORS
        })
        .collect();
    let mut it = texture.iter();
    zones.retain(|_| !*it.next().unwrap_or(&false));
    zones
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

/// Colorfulness of an image composited on white (Hasler and Süsstrunk 2003, "Measuring
/// colourfulness in natural images", SPIE 5007): with `rg = R − G` and `yb = (R + G) / 2 − B` on
/// sRGB 0..255, `M = √(σ_rg² + σ_yb²) + 0.3 √(μ_rg² + μ_yb²)`. It follows the colorfulness people
/// rate (correlation about 0.95 in their study): a lower M on the output is a duller image.
pub fn colorfulness(img: &RgbaImage) -> f64 {
    let (mut s, mut s2) = ([0.0f64; 2], [0.0f64; 2]);
    let mut n = 0.0;
    for p in img.data().as_chunks::<4>().0 {
        let [r, g, b] = crate::over_white(p).map(|v| v * 255.0);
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
    (var[0] + var[1]).sqrt() + 0.3 * mean[0].hypot(mean[1])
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

    #[test]
    fn triage_is_deterministic() {
        let (source, _) = spots_scene(128, 100);
        let des = vec![0.0; 128 * 100];
        let a = triage(&source, &source, &des);
        let b = triage(&source, &source, &des);
        assert_eq!(a.0, b.0);
    }
}
