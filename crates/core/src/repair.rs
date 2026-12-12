//! Stage F′: topology repair proposed by the raster guides (docs/ALGORITHM.md §8.2).
//!
//! The posterization breaks a thin stroke into dashes, loses a small dot, or keeps the
//! anti-aliasing of an edge as a band of its own color. No geometric guide can mend that once the
//! regions exist, so the label map is repaired before the regions are built:
//!
//! - **Stroke** (Steger ridge, §5.7): the pixels along its center line that lie in a gap of the
//!   stroke's region take its label, so the dashes join;
//! - **Blob** (§6.5) without a region: a round region is inserted;
//! - **Blend band**: a thin region of intermediate color along an edge between two others (an
//!   echo of the anti-aliasing or of the compression) goes to its two neighbors.
//!
//! Each change is accepted when it brings the label map closer to the source (§8.2): the source
//! pixels are compared with what the tracing will draw, the color of their label before, the
//! anti-aliased blend of the model after (the tracing places the boundaries by coverage, §9.1),
//! and the mean gain over the changed pixels must reach `ΔE_min`. Nothing here depends on the
//! settings of stages G–J, so the result stays in the cache of a session (§14.6).
//!
//! Every accepted change is a reversible **overlay** attached to its guide; the overlays are
//! applied in a fixed order (by kind, then by guide) on a copy of the label map, and replayed in
//! that order when the user turns one of their guides off.

use std::collections::BTreeMap;

use crate::RgbaImage;
use crate::color::{Lab, srgb_to_oklab};
use crate::detect::arena::{Arena, Geometry, Kind};
use crate::edges::steger::Ridges;
use crate::fit::P;
use crate::guide::{GuideKind, Guides};
use crate::palette::TRANSPARENT;

/// \[perception] Perceptual floor (Oklab distance, §5.4): the least mean gain of a change.
const DELTA_E_MIN: f32 = 0.02;
/// \[technique] Step (px) of the samples along a ridge.
const SAMPLE_STEP: f64 = 0.25;
/// \[taste] Widest stroke repaired (px): wider strokes have flat pixels of their own and stay whole.
const MAX_STROKE_WIDTH: f64 = 3.0;
/// \[taste] Largest blob inserted (radius, px).
const MAX_BLOB_RADIUS: f64 = 6.0;
/// \[budget] Largest blend region merged (pixels), and how far (px) its neighbors are looked for.
const MAX_BLEND_PIXELS: usize = 4096;
const BLEND_REACH: i64 = 2;
/// \[budget] Passes of the blend merging.
const BLEND_ROUNDS: usize = 3;

/// Kinds of overlays, in the order they are applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OverlayKind {
    Stroke,
    Blob,
    /// Not attached to a guide: always applied.
    Blend,
}

/// A reversible change of the label map, attached to a guide.
#[derive(Debug, Clone)]
pub struct Overlay {
    pub kind: OverlayKind,
    /// Key point of its guide, and the guide's path (image px).
    pub key: P,
    pub d: String,
    /// Index of the raster guide in the arena (blobs).
    pub guide: Option<usize>,
    /// Pixels (row-major index) and their new label.
    pub pixels: Vec<(u32, u16)>,
}

impl Overlay {
    fn guide_kind(&self) -> Option<GuideKind> {
        match self.kind {
            OverlayKind::Stroke => Some(GuideKind::Stroke),
            OverlayKind::Blob => Some(GuideKind::Blob),
            OverlayKind::Blend => None,
        }
    }

    /// Whether the user turned its guide off.
    pub fn disabled(&self, edits: &Guides) -> bool {
        self.guide_kind().is_some_and(|kind| edits.is_disabled(kind, self.key))
    }

    /// The guide of the overlay for the editor (strokes; blobs are guides of the arena).
    pub fn guide(&self, edits: &Guides) -> Option<crate::guide::Guide> {
        (self.kind == OverlayKind::Stroke).then(|| crate::guide::Guide {
            kind: GuideKind::Stroke,
            x: self.key.x as f32,
            y: self.key.y as f32,
            status: if self.disabled(edits) {
                crate::guide::GuideStatus::Off
            } else {
                crate::guide::GuideStatus::Followed
            },
            d: self.d.clone(),
        })
    }
}

/// What stage F′ changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepairStats {
    pub strokes: u32,
    pub blobs: u32,
    pub blends: u32,
    /// Pixels relabeled.
    pub pixels: u32,
}

/// The overlays of an image, in their order.
#[derive(Debug, Clone, Default)]
pub struct Repair {
    pub overlays: Vec<Overlay>,
    pub stats: RepairStats,
}

impl Repair {
    /// Apply the overlays whose guide is not turned off to `labels`.
    pub fn apply(&self, labels: &mut [u16], edits: &Guides) {
        for o in &self.overlays {
            if !o.disabled(edits) {
                for &(i, l) in &o.pixels {
                    labels[i as usize] = l;
                }
            }
        }
    }

    /// Whether some overlay's guide is turned off by `edits`.
    pub fn any_disabled(&self, edits: &Guides) -> bool {
        self.overlays.iter().any(|o| o.disabled(edits))
    }
}

/// The source in Oklab and the palette, for the color criterion.
struct Colors<'a> {
    w: usize,
    h: usize,
    rgba: &'a [u8],
    palette: &'a [[u8; 3]],
    lab: Vec<Option<Lab>>,
}

impl Colors<'_> {
    fn src(&mut self, i: usize) -> Lab {
        if let Some(c) = self.lab[i] {
            return c;
        }
        let p = &self.rgba[i * 4..i * 4 + 3];
        let c = srgb_to_oklab([p[0], p[1], p[2]]);
        self.lab[i] = Some(c);
        c
    }

    fn color(&self, l: u16) -> [u8; 3] {
        self.palette[l as usize]
    }

    /// Gain of drawing pixel `i` (label `before`) as the blend of `ink` over `before` with
    /// coverage `alpha`, instead of plain `before`: positive when the source shows the ink.
    fn gain(&mut self, i: usize, before: u16, ink: u16, alpha: f64) -> f32 {
        let s = self.src(i);
        let (b, k) = (self.color(before), self.color(ink));
        let a = alpha.clamp(0.0, 1.0) as f32;
        let mix: [u8; 3] =
            std::array::from_fn(|c| (a * f32::from(k[c]) + (1.0 - a) * f32::from(b[c])).round() as u8);
        s.dist2(srgb_to_oklab(b)).sqrt() - s.dist2(srgb_to_oklab(mix)).sqrt()
    }
}

/// The 4-connected components of a label map: the component of each pixel, and the pixels of
/// each component (CSR).
fn components(labels: &[u16], w: usize, h: usize) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
    let mut comp = vec![u32::MAX; w * h];
    let mut start = vec![0u32];
    let mut pixels = Vec::with_capacity(w * h);
    for seed in 0..w * h {
        if comp[seed] != u32::MAX {
            continue;
        }
        let n = start.len() as u32 - 1;
        comp[seed] = n;
        let first = pixels.len();
        pixels.push(seed as u32);
        let mut k = first;
        while k < pixels.len() {
            let i = pixels[k] as usize;
            k += 1;
            for j in neighbors(i, w, h).into_iter().flatten() {
                if comp[j] == u32::MAX && labels[j] == labels[i] {
                    comp[j] = n;
                    pixels.push(j as u32);
                }
            }
        }
        start.push(pixels.len() as u32);
    }
    (comp, start, pixels)
}

/// The 4-neighbors of pixel `i` inside the image.
fn neighbors(i: usize, w: usize, h: usize) -> [Option<usize>; 4] {
    let (x, y) = (i % w, i / w);
    [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)]
}

/// A choice of ink for a stroke: its total gain, its label and the pixels it takes.
type Choice = (f32, u16, Vec<(u32, u16)>);

/// Coverage of a pixel whose center is at signed distance `d` from the center line of a stroke of
/// width `w` (overlap of the pixel's span across the stroke with the stroke).
fn stroke_coverage(d: f64, w: f64) -> f64 {
    let (lo, hi) = ((d - 0.5).max(-0.5 * w), (d + 0.5).min(0.5 * w));
    (hi - lo).max(0.0)
}

/// A pixel near a stroke: its signed distance to the center line, the stroke's width there, and
/// the position of the nearest sample along the chain (for the order of the gaps).
#[derive(Debug, Clone, Copy)]
struct Near {
    d: f64,
    w: f64,
    /// Lightness contrast of the stroke there (Oklab L).
    c: f64,
    s: u32,
    /// The center line passes through the pixel, or it joins two diagonal ones of the line.
    path: bool,
}

/// Propose the overlays of stage F′ on `labels` (the posterized map of `image`, colors
/// `palette`), from the thin strokes and the blobs of the raster. The overlays are applied to
/// `labels` on the way.
pub fn repair(
    image: &RgbaImage,
    labels: &mut [u16],
    palette: &[[u8; 3]],
    ridges: &Ridges,
    arena: &Arena,
) -> Repair {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut colors = Colors { w, h, rgba: image.data(), palette, lab: vec![None; w * h] };
    let mut out = Repair::default();
    for &(start, len, _) in &ridges.chains {
        let range = start as usize..(start + len) as usize;
        if let Some(o) = stroke(&mut colors, labels, ridges, range) {
            out.stats.strokes += 1;
            out.stats.pixels += o.pixels.len() as u32;
            for &(i, l) in &o.pixels {
                labels[i as usize] = l;
            }
            out.overlays.push(o);
        }
    }
    for (k, g) in arena.guides.iter().enumerate() {
        if let (Kind::Blob, Geometry::Blob { c, r }) = (g.kind, &g.geometry)
            && let Some(mut o) = blob(&mut colors, labels, P::new(c.0, c.1), *r)
        {
            o.key = P::new(g.key.0, g.key.1);
            o.guide = Some(k);
            out.stats.blobs += 1;
            out.stats.pixels += o.pixels.len() as u32;
            for &(i, l) in &o.pixels {
                labels[i as usize] = l;
            }
            out.overlays.push(o);
        }
    }
    // Nested bands (the rings of a blurred edge) go one after the other, from the outside.
    for _ in 0..BLEND_ROUNDS {
        let found = blends(&mut colors, labels);
        if found.is_empty() {
            break;
        }
        for o in found {
            out.stats.blends += 1;
            out.stats.pixels += o.pixels.len() as u32;
            for &(i, l) in &o.pixels {
                labels[i as usize] = l;
            }
            out.overlays.push(o);
        }
    }
    out
}

/// Thin regions of intermediate color between two others (anti-aliasing or compression echoes
/// taken for a color, §8.2): each pixel goes to the neighbor it is closer to, where the blend
/// of the two neighbors explains the source better than the region's own color. A thin region
/// of a real color (a gray rule between black and white) matches its source and stays.
fn blends(colors: &mut Colors, labels: &[u16]) -> Vec<Overlay> {
    let (w, h) = (colors.w, colors.h);
    let (comp, start, pixels) = components(labels, w, h);
    // Thin regions: every pixel is on the region's boundary (at most 2 px across).
    let thin: Vec<bool> = (0..start.len() - 1)
        .map(|c| {
            pixels[start[c] as usize..start[c + 1] as usize].iter().all(|&i| {
                neighbors(i as usize, w, h).iter().any(|j| j.is_some_and(|j| comp[j] as usize != c))
            })
        })
        .collect();
    let mut out = Vec::new();
    let mut around: Vec<u16> = Vec::new();
    for c in 0..start.len() - 1 {
        let members = &pixels[start[c] as usize..start[c + 1] as usize];
        let k = labels[members[0] as usize];
        if k == TRANSPARENT || members.len() > MAX_BLEND_PIXELS || !thin[c] {
            continue;
        }
        let mut changes = Vec::with_capacity(members.len());
        let mut gain = 0.0f32;
        let mut sides: Vec<u16> = Vec::new();
        let mut ok = true;
        for &i in members {
            let i = i as usize;
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            around.clear();
            for yy in (y - BLEND_REACH).max(0)..=(y + BLEND_REACH).min(h as i64 - 1) {
                for xx in (x - BLEND_REACH).max(0)..=(x + BLEND_REACH).min(w as i64 - 1) {
                    // Only into regions that are not thin themselves: the bands of a
                    // gradient do not merge into each other.
                    let j = (yy * w as i64 + xx) as usize;
                    let l = labels[j];
                    if l != k && !thin[comp[j] as usize] && !around.contains(&l) {
                        around.push(l);
                    }
                }
            }
            around.sort_unstable();
            if around.is_empty() || around.contains(&TRANSPARENT) {
                ok = false;
                break;
            }
            // The blend of two neighbors (or one neighbor alone) nearest to the source.
            let src = colors.src(i);
            let mut best: Option<(f32, u16)> = None;
            for (ai, &a) in around.iter().enumerate() {
                for &b in &around[ai..] {
                    let (t, mix) =
                        blend(colors.palette[a as usize], colors.palette[b as usize], colors.rgba, i);
                    let e = src.dist2(srgb_to_oklab(mix)).sqrt();
                    let to = if t >= 0.5 { a } else { b };
                    if best.is_none_or(|(be, bl)| e.total_cmp(&be).then(to.cmp(&bl)).is_lt()) {
                        best = Some((e, to));
                    }
                }
            }
            let Some((e, to)) = best else {
                ok = false;
                break;
            };
            gain += src.dist2(srgb_to_oklab(colors.palette[k as usize])).sqrt() - e;
            if !sides.contains(&to) {
                sides.push(to);
            }
            changes.push((i as u32, to));
        }
        // Between two regions at least: a thin region inside a single one is a stroke or a dot.
        let distinct = {
            let mut all: Vec<u16> = Vec::new();
            for &i in members {
                for j in neighbors(i as usize, w, h).into_iter().flatten() {
                    if comp[j] as usize != c && !all.contains(&labels[j]) {
                        all.push(labels[j]);
                    }
                }
            }
            all.len()
        };
        if !ok || distinct < 2 || gain < DELTA_E_MIN * members.len() as f32 {
            continue;
        }
        let i = members[0] as usize;
        out.push(Overlay {
            kind: OverlayKind::Blend,
            key: P::new((i % w) as f64 + 0.5, (i / w) as f64 + 0.5),
            d: String::new(),
            guide: None,
            pixels: changes,
        });
    }
    out
}

/// The blend `t·a + (1 − t)·b` (gamma sRGB, as anti-aliasing mixes) nearest to the source pixel
/// `i`, `t` in [0, 1].
fn blend(a: [u8; 3], b: [u8; 3], rgba: &[u8], i: usize) -> (f64, [u8; 3]) {
    let p: [f64; 3] = std::array::from_fn(|c| f64::from(rgba[i * 4 + c]));
    let d: [f64; 3] = std::array::from_fn(|c| f64::from(a[c]) - f64::from(b[c]));
    let len2: f64 = d.iter().map(|v| v * v).sum();
    let t = if len2 > 0.0 {
        ((0..3).map(|c| (p[c] - f64::from(b[c])) * d[c]).sum::<f64>() / len2).clamp(0.0, 1.0)
    } else {
        1.0
    };
    (t, std::array::from_fn(|c| (f64::from(b[c]) + t * d[c]).round() as u8))
}

/// The pixels near the center line `pts` (points and widths, lightness `contrast`) of a stroke in
/// an image of `w` × `h` pixels, by row-major index, and the 4-connected pixels the line passes
/// through, with the index of their sample along it.
fn trace_stroke(
    pts: &[(P, f64)],
    contrast: &[f64],
    w: i64,
    h: i64,
) -> (BTreeMap<u32, Near>, Vec<(u32, u32)>) {
    let mut near: BTreeMap<u32, Near> = BTreeMap::new();
    let mut path: Vec<(u32, u32)> = Vec::new();
    let mut s = 0u32;
    for k in 1..pts.len() {
        let ((a, wa), (b, wb)) = (pts[k - 1], pts[k]);
        let v = b - a;
        let len = v.len();
        if len <= 0.0 || len > 3.0 {
            continue;
        }
        let n = P::new(-v.y / len, v.x / len);
        let steps = (len / SAMPLE_STEP).ceil().max(1.0) as usize;
        for j in 0..=steps {
            let t = j as f64 / steps as f64;
            let q = a + v * t;
            let ww = wa + (wb - wa) * t;
            let cc = contrast[k - 1] + (contrast[k] - contrast[k - 1]) * t;
            let reach = 0.5 * ww + 1.0;
            let (x0, x1) = ((q.x - reach).floor() as i64, (q.x + reach).floor() as i64);
            let (y0, y1) = ((q.y - reach).floor() as i64, (q.y + reach).floor() as i64);
            for y in y0.max(0)..=y1.min(h - 1) {
                for x in x0.max(0)..=x1.min(w - 1) {
                    let c = P::new(x as f64 + 0.5, y as f64 + 0.5) - q;
                    let along = c.x * v.x / len + c.y * v.y / len;
                    if along.abs() > 0.5 * SAMPLE_STEP + 1e-9 && j != 0 && j != steps {
                        continue;
                    }
                    let d = c.x * n.x + c.y * n.y;
                    if d.abs() > reach {
                        continue;
                    }
                    let i = (y * w + x) as u32;
                    let e = near.entry(i).or_insert(Near { d, w: ww, c: cc, s, path: false });
                    if d.abs() < e.d.abs() {
                        *e = Near { d, w: ww, c: cc, s, path: e.path };
                    }
                }
            }
            // The pixel the line passes through, joined to the previous one by a side.
            let (px, py) = (q.x.floor() as i64, q.y.floor() as i64);
            if (0..w).contains(&px) && (0..h).contains(&py) {
                let i = (py * w + px) as u32;
                if path.last().map(|p| p.0) != Some(i) {
                    if let Some(&(last, _)) = path.last() {
                        let (lx, ly) = (i64::from(last) % w, i64::from(last) / w);
                        if (lx - px).abs() == 1 && (ly - py).abs() == 1 {
                            // Diagonal step: the corner pixel nearer to the line.
                            let c1 = (py * w + lx) as u32;
                            let c2 = (ly * w + px) as u32;
                            let d1 = near.get(&c1).map_or(f64::INFINITY, |e| e.d.abs());
                            let d2 = near.get(&c2).map_or(f64::INFINITY, |e| e.d.abs());
                            path.push((if d1 <= d2 { c1 } else { c2 }, s));
                        }
                    }
                    path.push((i, s));
                }
            }
            s += 1;
        }
    }
    for &(i, _) in &path {
        if let Some(e) = near.get_mut(&i) {
            e.path = true;
        }
    }
    (near, path)
}

/// The overlay of one ridge chain: the gaps of its stroke filled where the source shows it.
fn stroke(
    colors: &mut Colors,
    labels: &[u16],
    ridges: &Ridges,
    range: std::ops::Range<usize>,
) -> Option<Overlay> {
    let pts: Vec<(P, f64)> =
        range.clone().map(|i| (P::new(ridges.x[i], ridges.y[i]), f64::from(ridges.width[i]))).collect();
    let contrast: Vec<f64> = range.clone().map(|i| f64::from(ridges.contrast[i])).collect();
    if pts.len() < 2 {
        return None;
    }
    let mut widths: Vec<f64> = pts.iter().map(|p| p.1).collect();
    widths.sort_by(f64::total_cmp);
    if widths[widths.len() / 2] > MAX_STROKE_WIDTH {
        return None;
    }
    let (near, path) = trace_stroke(&pts, &contrast, colors.w as i64, colors.h as i64);
    // The stroke's label: the one along the center line whose color explains the source best.
    let mut candidates: Vec<u16> =
        path.iter().map(|&(i, _)| labels[i as usize]).filter(|&l| l != TRANSPARENT).collect();
    candidates.sort_unstable();
    candidates.dedup();
    let changed =
        |ink: u16, e: &Near, l: u16| l != TRANSPARENT && l != ink && (e.path || e.d.abs() <= 0.5 * e.w);
    let palette_len = colors.palette.len() as u16;
    // Gain of giving the label `ink` to the pixels `gap`.
    let mut gain_of = |ink: u16, gap: &[u32]| -> f32 {
        gap.iter()
            .map(|&j| {
                let e = near[&j];
                let before = labels[j as usize];
                // The ink a faint stroke holds: its measured lightness contrast over that of
                // the ink on this side gives its width at full ink.
                let jump = f64::from(
                    (srgb_to_oklab(colors.color(ink)).l - srgb_to_oklab(colors.color(before)).l).abs(),
                );
                let w = if jump > f64::from(DELTA_E_MIN) { e.w * (e.c.abs() / jump).min(1.0) } else { e.w };
                colors.gain(j as usize, before, ink, stroke_coverage(e.d, w))
            })
            .sum()
    };
    let mut best: Option<Choice> = None;
    for &ink in &candidates {
        // Gaps: runs of the center line without the label, between two pixels with it.
        let mut pixels = Vec::new();
        let mut total = 0.0f32;
        let mut last_ink: Option<usize> = None;
        for (k, &(i, _)) in path.iter().enumerate() {
            if labels[i as usize] != ink {
                continue;
            }
            if let Some(a) = last_ink.filter(|&a| a + 1 < k) {
                let (sa, sb) = (path[a].1, path[k].1);
                let gap: Vec<u32> = near
                    .iter()
                    .filter(|&(&j, e)| e.s > sa && e.s < sb && changed(ink, e, labels[j as usize]))
                    .map(|(&j, _)| j)
                    .collect();
                let gain = gain_of(ink, &gap);
                if !gap.is_empty() && gain >= DELTA_E_MIN * gap.len() as f32 {
                    total += gain;
                    pixels.extend(gap.iter().map(|&j| (j, ink)));
                }
            }
            last_ink = Some(k);
        }
        if !pixels.is_empty() && best.as_ref().is_none_or(|b| total > b.0) {
            best = Some((total, ink, pixels));
        }
    }
    // A stroke without a region of its own (lost by the posterization, or left as a few specks):
    // drawn along its whole length, with the palette color that explains the source best.
    let mut counts: Vec<(usize, u16)> = candidates
        .iter()
        .map(|&l| (path.iter().filter(|&&(i, _)| labels[i as usize] == l).count(), l))
        .collect();
    counts.sort_unstable_by(|a, b| b.cmp(a));
    if counts.first().is_some_and(|&(n, _)| 4 * n >= 3 * path.len()) {
        let side = counts[0].1;
        for ink in (0..palette_len).filter(|&k| k != side) {
            let all: Vec<u32> =
                near.iter().filter(|&(&j, e)| changed(ink, e, labels[j as usize])).map(|(&j, _)| j).collect();
            if !all.is_empty() {
                let gain = gain_of(ink, &all);
                if gain >= DELTA_E_MIN * all.len() as f32 && best.as_ref().is_none_or(|b| gain > b.0) {
                    best = Some((gain, ink, all.iter().map(|&j| (j, ink)).collect()));
                }
            }
        }
    }
    let (_, _, mut pixels) = best?;
    pixels.sort_unstable();
    pixels.dedup();
    let mid = pts[pts.len() / 2].0;
    let mut d = String::from("M");
    for (k, (p, _)) in pts.iter().enumerate() {
        if k > 0 {
            d.push('L');
        }
        let _ = std::fmt::Write::write_fmt(&mut d, format_args!("{:.2} {:.2}", p.x, p.y));
    }
    Some(Overlay { kind: OverlayKind::Stroke, key: mid, d, guide: None, pixels })
}

/// Coverage of a pixel whose center is at distance `d` from the center of a disc of radius `r`.
fn disc_coverage(d: f64, r: f64) -> f64 {
    (r - d + 0.5).clamp(0.0, 1.0)
}

/// The overlay of a blob: a round region where the source shows a spot that has none.
fn blob(colors: &mut Colors, labels: &[u16], c: P, r: f64) -> Option<Overlay> {
    if r > MAX_BLOB_RADIUS {
        return None;
    }
    let (w, h) = (colors.w as i64, colors.h as i64);
    let reach = r + 0.5;
    let mut inside: Vec<(u32, f64)> = Vec::new();
    for y in ((c.y - reach).floor() as i64).max(0)..=((c.y + reach).floor() as i64).min(h - 1) {
        for x in ((c.x - reach).floor() as i64).max(0)..=((c.x + reach).floor() as i64).min(w - 1) {
            let d = (P::new(x as f64 + 0.5, y as f64 + 0.5) - c).len();
            if d <= r {
                inside.push(((y * w + x) as u32, d));
            }
        }
    }
    if inside.is_empty() {
        return None;
    }
    let mut present: Vec<u16> = inside.iter().map(|&(i, _)| labels[i as usize]).collect();
    if present.contains(&TRANSPARENT) {
        return None;
    }
    present.sort_unstable();
    present.dedup();
    // A spot that already has a region of its own (some label inside that is not around) is left.
    let ring = |k: u16| {
        let mut n = 0;
        let rr = r + 1.5;
        for a in 0..16 {
            let (s, co) = crate::num::math::sin_cos(f64::from(a) * std::f64::consts::PI / 8.0);
            let (x, y) = ((c.x + rr * co).floor() as i64, (c.y + rr * s).floor() as i64);
            if (0..w).contains(&x) && (0..h).contains(&y) && labels[(y * w + x) as usize] == k {
                n += 1;
            }
        }
        n
    };
    let around: Vec<u16> = present.iter().copied().filter(|&k| ring(k) >= 4).collect();
    if present.len() > around.len() || around.len() != 1 {
        return None;
    }
    let bg = around[0];
    let mut best: Option<(f32, u16)> = None;
    for ink in 0..colors.palette.len() as u16 {
        if ink == bg {
            continue;
        }
        let gain: f32 =
            inside.iter().map(|&(i, d)| colors.gain(i as usize, bg, ink, disc_coverage(d, r))).sum();
        if best.is_none_or(|b| gain > b.0) {
            best = Some((gain, ink));
        }
    }
    let (gain, ink) = best?;
    if gain < DELTA_E_MIN * inside.len() as f32 {
        return None;
    }
    Some(Overlay {
        kind: OverlayKind::Blob,
        key: c,
        d: crate::guide::ellipse(c, r, r, 0.0),
        guide: None,
        pixels: inside.iter().map(|&(i, _)| (i, ink)).collect(),
    })
}

/// A small region that may merge with its neighbor under the perception scale (§3.5 point 3).
#[derive(Debug, Clone)]
struct SmallZone {
    /// Its pixels and the label of the neighbor it shares the longest boundary with.
    pixels: Vec<u32>,
    into: u16,
    /// Its thickness 2 × area / perimeter, and the diagonal and thickness of that neighbor.
    thickness: f64,
    diag: f64,
    neighbor_thickness: f64,
}

/// The small regions of a label map that the Scale setting may merge (§3.5 point 3): thin ones
/// between two regions at least. A region inside a single other one (a dot, the eye of a
/// letter), or that holds a stroke or a blob of the raster, is a distinct object and stays.
#[derive(Debug, Clone, Default)]
pub struct SmallZones {
    zones: Vec<SmallZone>,
}

/// \[perception] Thickest region considered (px): the perception scale is at most [`TAU_ABS`].
const MAX_SMALL_THICKNESS: f64 = crate::trace::criterion::TAU_ABS;

impl SmallZones {
    /// The candidates of `labels` (width `w`); `ridges` and `arena` mark the distinct objects.
    pub fn new(labels: &[u16], w: usize, ridges: &Ridges, arena: &Arena) -> Self {
        let h = labels.len() / w.max(1);
        let (comp, start, pixels) = components(labels, w, h);
        let n = start.len() - 1;
        // Area, perimeter (crack edges, the frame included) and bounding box of each region.
        let mut perimeter = vec![0u32; n];
        let mut lo = vec![(u32::MAX, u32::MAX); n];
        let mut hi = vec![(0u32, 0u32); n];
        for i in 0..w * h {
            let c = comp[i] as usize;
            let (x, y) = ((i % w) as u32, (i / w) as u32);
            lo[c] = (lo[c].0.min(x), lo[c].1.min(y));
            hi[c] = (hi[c].0.max(x + 1), hi[c].1.max(y + 1));
            perimeter[c] +=
                neighbors(i, w, h).iter().filter(|j| j.is_none_or(|j| comp[j] as usize != c)).count() as u32;
        }
        let area_of = |c: usize| f64::from(start[c + 1] - start[c]);
        let thickness = |c: usize| 2.0 * area_of(c) / f64::from(perimeter[c].max(1));
        let mut marked = vec![false; n];
        let mut mark = |x: f64, y: f64| {
            if x >= 0.0 && y >= 0.0 && (x as usize) < w && (y as usize) < h {
                marked[comp[y as usize * w + x as usize] as usize] = true;
            }
        };
        for k in 0..ridges.len() {
            mark(ridges.x[k], ridges.y[k]);
        }
        for g in &arena.guides {
            if let Geometry::Blob { c, .. } = g.geometry {
                mark(c.0, c.1);
            }
        }
        let mut zones = Vec::new();
        let mut contacts: Vec<(u32, u32)> = Vec::new();
        for c in 0..n {
            let members = &pixels[start[c] as usize..start[c + 1] as usize];
            let label = labels[members[0] as usize];
            if label == TRANSPARENT || marked[c] || thickness(c) > MAX_SMALL_THICKNESS {
                continue;
            }
            contacts.clear();
            let mut frame = false;
            for &i in members {
                for j in neighbors(i as usize, w, h) {
                    match j {
                        None => frame = true,
                        Some(j) if comp[j] as usize != c => {
                            let o = comp[j];
                            match contacts.iter_mut().find(|(k, _)| *k == o) {
                                Some((_, m)) => *m += 1,
                                None => contacts.push((o, 1)),
                            }
                        }
                        Some(_) => {}
                    }
                }
            }
            // Inside a single region: a distinct object.
            let distinct_labels = {
                let mut l: Vec<u16> = contacts
                    .iter()
                    .map(|&(o, _)| labels[pixels[start[o as usize] as usize] as usize])
                    .collect();
                l.sort_unstable();
                l.dedup();
                l
            };
            if (distinct_labels.len() < 2 && !frame) || distinct_labels.contains(&TRANSPARENT) {
                continue;
            }
            let Some(&(o, _)) = contacts.iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0))) else {
                continue;
            };
            let o = o as usize;
            let (dx, dy) = (f64::from(hi[o].0 - lo[o].0), f64::from(hi[o].1 - lo[o].1));
            zones.push(SmallZone {
                pixels: members.to_vec(),
                into: labels[pixels[start[o] as usize] as usize],
                thickness: thickness(c),
                diag: (dx * dx + dy * dy).sqrt(),
                neighbor_thickness: thickness(o),
            });
        }
        SmallZones { zones }
    }

    /// The merges for the Scale setting `scale`: the pixels of each
    /// region thinner than the perception scale of its main neighbor, with that neighbor's label.
    pub fn merges(&self, scale: f64) -> Vec<(u32, u16)> {
        let mut out = Vec::new();
        for z in &self.zones {
            let tau = crate::trace::criterion::tau_perc(scale, z.diag, z.neighbor_thickness);
            if z.thickness <= tau {
                out.extend(z.pixels.iter().map(|&i| (i, z.into)));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::guide::{GuideKey, GuideKind, GuideStatus};
    use crate::synth::svg::parse;
    use crate::synth::{Geom, Scene, Shape};
    use crate::{Options, Session, vectorize};

    /// A dark stroke of 0.75 px on light paper, with a thick one that puts its color in the
    /// palette.
    fn faint_stroke() -> crate::RgbaImage {
        let ink = [0.15, 0.12, 0.2];
        Scene::new(160, 100, [0.96, 0.95, 0.9])
            .with(Shape::solid(Geom::Stroke { from: (20.3, 30.2), to: (140.6, 52.7), width: 0.75 }, ink))
            .with(Shape::solid(Geom::Stroke { from: (20.0, 80.0), to: (140.0, 80.0), width: 6.0 }, ink))
            .image()
    }

    /// The filled paths whose outline stays within 2 px of the thin stroke, and how far along it
    /// they reach (px).
    fn along_thin(svg: &str) -> (usize, f64) {
        let doc = parse(svg).expect("svg");
        let (a, b): ((f64, f64), (f64, f64)) = ((20.3, 30.2), (140.6, 52.7));
        let len = ((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1)).sqrt();
        let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        let mut n = 0;
        let mut reach = 0.0f64;
        for p in doc.paths.iter().filter(|p| p.stroke.is_none()) {
            let pts: Vec<_> = p.contours.iter().flatten().collect();
            let near = pts.iter().all(|q| (-(q.0 - a.0) * uy + (q.1 - a.1) * ux).abs() <= 2.0);
            if near && !pts.is_empty() {
                n += 1;
                let t: Vec<f64> = pts.iter().map(|q| (q.0 - a.0) * ux + (q.1 - a.1) * uy).collect();
                let lo = t.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = t.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                reach = reach.max(hi - lo);
            }
        }
        (n, reach)
    }

    #[test]
    fn a_stroke_lost_by_the_posterization_is_drawn_whole_and_its_guide_turns_it_off() {
        let image = faint_stroke();
        let mut off = crate::options::legacy();
        off.experimental.repair = false;
        let without = along_thin(&vectorize(&image, &off).expect("vectorize").svg);
        let out = vectorize(&image, &crate::options::legacy()).expect("vectorize");
        let with = along_thin(&out.svg);
        eprintln!("thin stroke: without F′ {without:?}, with {with:?}");
        assert!(with.0 == 1 && with.1 > 110.0, "with F′: {with:?} (without: {without:?})");
        assert!(without.1 < 0.5 * with.1, "without F′ already whole: {without:?}");
        // Its guide, followed; turned off, the stroke goes and the session agrees.
        let g = out
            .guides
            .iter()
            .find(|g| g.kind == GuideKind::Stroke && g.status == GuideStatus::Followed)
            .expect("a followed stroke guide");
        let edit = Options {
            disabled_guides: vec![GuideKey { kind: GuideKind::Stroke, x: g.x, y: g.y }],
            ..crate::options::legacy()
        };
        let disabled = vectorize(&image, &edit).expect("vectorize");
        assert!(disabled.guides.iter().any(|g| g.kind == GuideKind::Stroke && g.status == GuideStatus::Off));
        assert!(along_thin(&disabled.svg).1 < 0.5 * with.1);
        let session = Session::new(&image, &crate::options::legacy(), &mut || 0.0).expect("session");
        assert!(session.reusable(&edit));
        assert_eq!(session.trace(&edit, false, &mut || 0.0).expect("trace").0.svg, disabled.svg);
        assert_eq!(
            session.trace(&crate::options::legacy(), false, &mut || 0.0).expect("trace").0.svg,
            out.svg
        );
    }
}
