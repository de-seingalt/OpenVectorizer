//! Pixel art (docs/ALGORITHM.md §4.1, docs/UI.md §3.1): an image drawn on a grid of cells, each
//! of one color. When the pre-processing finds such a grid (or the user sets one), the whole
//! chain changes:
//!
//! 1. the grid ([`grid`]): detected, set by hand, or snapped from a rough selection;
//! 2. the image is reduced to one pixel per cell ([`sample`]): each cell's color is that of its
//!    inner pixels (the most frequent one, else the median per channel), its borders left out
//!    (blur and bleeding), along the boundaries as they drift;
//! 3. near-identical colors merge into one ([`merge`]);
//! 4. the shapes are the cells of one color joined into polygons on the grid, at the image's
//!    size, their right angles rounded or not ([`shapes`]).
//!
//! The tracing of the other images (edges, base shapes, palette, repair, curves) is not used.
//! No depixelization: the outlines stay on the grid (the reshaping of diagonals of pixel-art
//! upscalers is reported as patented, §4.1 [R5 §2]).

pub mod grid;
pub mod shapes;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::color::{Lab, srgb_to_oklab};
use crate::options::{AUTO_PIXEL_COLORS, AUTO_PIXEL_SIDE, GridSpec, PixelArtMode};
use crate::palette::{ColorGroup, Palette, PaletteEdit, SourceColor};
use crate::{Options, RgbaImage};
use grid::Axis;

/// \[taste] Share of a cell left out on each side when its color is measured (blur, bleeding).
pub const MARGIN: f64 = 0.2;
/// \[taste] Share of the inner pixels the most frequent color needs to be the cell's color (else
/// the median per channel).
const MODE_SHARE: f64 = 0.5;
/// \[taste] A cell is transparent under this alpha.
const OPAQUE: u8 = 128;
/// \[taste] Acceptance of a detected grid: steps on the grid lines (share, per axis), contrast
/// between neighboring cells (upper quartile of their steps) over the spread inside them, cells
/// not flat (share).
const MIN_ON_GRID: f64 = 0.85;
/// \[taste] Least share of the grid lines carrying steps, across the drawing (see
/// [`grid::Axis::occupancy`]).
const MIN_OCCUPANCY: f64 = 0.75;
const MIN_CONTRAST: f64 = 4.0;
const MAX_NOT_FLAT: f64 = 0.15;
/// \[taste] A cell is not flat when its spread exceeds this many times the median spread, and at
/// least [`FLAT_FLOOR`] codes.
const FLAT_FACTOR: f64 = 3.0;
const FLAT_FLOOR: f64 = 10.0;
/// \[taste] Automatic merging tolerance (ΔE × 100): this many times the median spread of the
/// colors inside the cells, within the range.
const MERGE_FACTOR: f64 = 2.5;
pub const AUTO_MERGE_RANGE: (f64, f64) = (0.5, 8.0);
/// \[budget] Most source colors listed in the palette.
const MAX_SOURCES: usize = 256;

/// Pixel art in the analysis report (docs/UI.md, Pre-processing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PixelReport {
    pub grid: GridFit,
    /// Distinct colors of the cells, and output colors after the merging.
    pub cell_colors: u32,
    pub colors: u32,
    /// Merging tolerance used (ΔE × 100), and whether it is the automatic one.
    pub tolerance: f64,
    pub automatic: bool,
    /// Median spread of the colors inside the cells (ΔE × 100).
    pub spread: f64,
}

/// The grid of a pixel-art image, for the interface.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GridFit {
    /// The regular grid (px of the source image).
    pub spec: GridSpec,
    /// Cells across and down (partial cells at the edges included).
    pub columns: u32,
    pub rows: u32,
    /// Index of the first column and row from the offset (the first boundary, at or before 0,
    /// is at `offset + first · cell`).
    pub first_column: i32,
    pub first_row: i32,
    /// Share of the color steps on the grid lines (mean of both axes, 0..=1): the fit quality.
    pub quality: f64,
    /// Largest drift of a boundary from the regular grid (px).
    pub drift: f64,
    /// Set by hand (else detected).
    pub manual: bool,
}

/// A grid along both axes.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub x: Axis,
    pub y: Axis,
    pub manual: bool,
}

impl Grid {
    pub fn fit(&self) -> GridFit {
        GridFit {
            spec: GridSpec {
                cell_width: self.x.cell as f32,
                cell_height: self.y.cell as f32,
                offset_x: self.x.offset as f32,
                offset_y: self.y.offset as f32,
            },
            columns: self.x.cells() as u32,
            rows: self.y.cells() as u32,
            first_column: self.x.first as i32,
            first_row: self.y.first as i32,
            quality: f64::midpoint(self.x.on_grid, self.y.on_grid),
            drift: self.x.drift.max(self.y.drift),
            manual: self.manual,
        }
    }
}

/// The image reduced to one pixel per cell.
#[derive(Debug, Clone)]
pub struct Cells {
    pub grid: Grid,
    /// One color per cell (RGBA; alpha 0: transparent), row by row.
    pub image: RgbaImage,
    /// Mean spread of the inner pixels around the cell's color (codes, largest channel), per
    /// cell, and in ΔE × 100 (median over the cells).
    pub spread: Vec<f32>,
    pub spread_de: f64,
}

/// Inner pixel range `[lo, hi)` of the cell between boundaries `a` and `b`, in `0..n`.
fn inner(a: f64, b: f64, n: usize) -> (usize, usize) {
    let m = MARGIN * (b - a);
    let lo = (a + m - 1e-9).ceil().max(0.0) as usize;
    let hi = ((b - m + 1e-9).floor().max(0.0) as usize).min(n);
    if hi > lo {
        (lo, hi)
    } else {
        let c = (f64::midpoint(a, b).floor().max(0.0) as usize).min(n - 1);
        (c, c + 1)
    }
}

/// Step 2: one color per cell of `grid`, measured on `image`.
///
/// # Panics
/// Never: the cell image has one pixel per cell.
pub fn sample(image: &RgbaImage, grid: Grid) -> Cells {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let px = image.data().as_chunks::<4>().0;
    let (cols, rows) = (grid.x.cells(), grid.y.cells());
    let xr: Vec<(usize, usize)> = (0..cols).map(|i| inner(grid.x.lines[i], grid.x.lines[i + 1], w)).collect();
    let yr: Vec<(usize, usize)> = (0..rows).map(|j| inner(grid.y.lines[j], grid.y.lines[j + 1], h)).collect();
    let mut data = Vec::with_capacity(cols * rows * 4);
    let mut spread = Vec::with_capacity(cols * rows);
    let mut spread_de = Vec::new();
    let mut values: Vec<u32> = Vec::new();
    for &(y0, y1) in &yr {
        for &(x0, x1) in &xr {
            values.clear();
            for y in y0..y1 {
                values.extend(px[y * w + x0..y * w + x1].iter().map(|&p| u32::from_be_bytes(p)));
            }
            let color = cell_color(&mut values);
            let mut dev = 0.0;
            let mut dev_de = 0.0;
            let lab = srgb_to_oklab([color[0], color[1], color[2]]);
            for &v in &values {
                let p = v.to_be_bytes();
                dev += f64::from((0..4).map(|c| p[c].abs_diff(color[c])).max().unwrap_or(0));
                dev_de += f64::from(lab.dist2(srgb_to_oklab([p[0], p[1], p[2]])).sqrt()) * 100.0;
            }
            let n = values.len().max(1) as f64;
            spread.push((dev / n) as f32);
            if color[3] >= OPAQUE {
                spread_de.push(dev_de / n);
            }
            let color = if color[3] < OPAQUE { [0, 0, 0, 0] } else { color };
            data.extend_from_slice(&color);
        }
    }
    spread_de.sort_unstable_by(f64::total_cmp);
    let image = RgbaImage::new(cols as u32, rows as u32, data).expect("cells");
    Cells { grid, image, spread, spread_de: spread_de.get(spread_de.len() / 2).copied().unwrap_or(0.0) }
}

/// The color of a cell from its inner pixels (packed RGBA): the most frequent one when it holds
/// [`MODE_SHARE`] of them, else the median of each channel. Sorts `values`.
fn cell_color(values: &mut [u32]) -> [u8; 4] {
    values.sort_unstable();
    let (mut best, mut count, mut run) = (values[0], 0usize, 0usize);
    for (i, &v) in values.iter().enumerate() {
        run = if i > 0 && values[i - 1] == v { run + 1 } else { 1 };
        if run > count {
            (best, count) = (v, run);
        }
    }
    if count as f64 >= MODE_SHARE * values.len() as f64 {
        return best.to_be_bytes();
    }
    std::array::from_fn(|c| {
        let mut ch: Vec<u8> = values.iter().map(|v| v.to_be_bytes()[c]).collect();
        ch.sort_unstable();
        ch[ch.len() / 2]
    })
}

/// Whether the cells of a candidate grid look like pixel art: flat inside, contrasted between
/// neighbors (step 1's acceptance).
fn plausible(cells: &Cells) -> bool {
    let (w, h) = (cells.image.width() as usize, cells.image.height() as usize);
    if (w as f64) < grid::MIN_CELLS || (h as f64) < grid::MIN_CELLS {
        return false;
    }
    let px = cells.image.data().as_chunks::<4>().0;
    let mut spreads: Vec<f32> = cells.spread.clone();
    spreads.sort_unstable_by(f32::total_cmp);
    let median = f64::from(spreads[spreads.len() / 2]).max(0.5);
    let limit = (FLAT_FACTOR * median).max(FLAT_FLOOR);
    let not_flat =
        cells.spread.iter().filter(|&&s| f64::from(s) > limit).count() as f64 / spreads.len() as f64;
    let mut steps = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let p = px[y * w + x];
            for q in [(x + 1 < w).then(|| px[y * w + x + 1]), (y + 1 < h).then(|| px[(y + 1) * w + x])]
                .into_iter()
                .flatten()
            {
                let d = (0..4).map(|c| p[c].abs_diff(q[c])).max().unwrap_or(0);
                if d > 0 {
                    steps.push(d);
                }
            }
        }
    }
    if steps.is_empty() {
        return false;
    }
    steps.sort_unstable();
    // A high quantile: most neighbors are of one color, their steps are noise.
    let contrast = f64::from(steps[steps.len() * 3 / 4]) / median;
    not_flat <= MAX_NOT_FLAT && contrast >= MIN_CONTRAST
}

/// Step 1: the grid of `image` if it is pixel art: the candidate periods of each axis, largest
/// first, accepted when most steps fall on the lines and the cells are flat.
pub fn detect(image: &RgbaImage) -> Option<Cells> {
    let xs = grid::axis_candidates(&grid::projection(image, true), MIN_ON_GRID);
    let ys = grid::axis_candidates(&grid::projection(image, false), MIN_ON_GRID);
    for x in xs.iter().filter(|a| a.occupancy >= MIN_OCCUPANCY) {
        for y in ys.iter().filter(|a| a.occupancy >= MIN_OCCUPANCY) {
            let cells = sample(image, Grid { x: x.clone(), y: y.clone(), manual: false });
            if plausible(&cells) {
                return Some(cells);
            }
        }
    }
    None
}

/// The grid set by hand, with the drift of its boundaries measured.
pub fn manual(image: &RgbaImage, spec: GridSpec) -> Cells {
    let x = grid::fixed_axis(
        &grid::projection(image, true),
        f64::from(spec.cell_width),
        f64::from(spec.offset_x),
    );
    let y = grid::fixed_axis(
        &grid::projection(image, false),
        f64::from(spec.cell_height),
        f64::from(spec.offset_y),
    );
    sample(image, Grid { x, y, manual: true })
}

/// The grid that best fits `image` around a rough one (a square drawn by the user): cell within
/// ±[`grid::SNAP_RANGE`], any phase.
pub fn snap(image: &RgbaImage, guess: GridSpec) -> GridFit {
    let x = grid::snap_axis(&grid::projection(image, true), f64::from(guess.cell_width));
    let y = grid::snap_axis(&grid::projection(image, false), f64::from(guess.cell_height));
    Grid { x, y, manual: true }.fit()
}

/// Steps 1 and 2 for `options`: the grid set by hand, else the detected one; without a grid,
/// one cell per pixel when pixel art is forced or the image is small with few colors
/// (automatic); `None`: not pixel art.
pub fn cells(image: &RgbaImage, options: &Options) -> Option<Cells> {
    let pre = &options.preprocessing;
    if pre.pixel_art == PixelArtMode::Off {
        return None;
    }
    if let Some(spec) = pre.pixel_grid {
        return Some(manual(image, spec));
    }
    if let Some(cells) = detect(image) {
        return Some(cells);
    }
    let small = image.width().max(image.height()) <= AUTO_PIXEL_SIDE && few_colors(image, AUTO_PIXEL_COLORS);
    (pre.pixel_art == PixelArtMode::On || small).then(|| every_pixel(image, pre.max_cells))
}

/// Whether `image` has at most `n` distinct opaque colors.
fn few_colors(image: &RgbaImage, n: usize) -> bool {
    let mut seen = std::collections::BTreeSet::new();
    for p in image.data().as_chunks::<4>().0.iter().filter(|p| p[3] >= OPAQUE) {
        seen.insert(*p);
        if seen.len() > n {
            return false;
        }
    }
    true
}

/// Pixel art without a grid: one cell per pixel, or, when the longest side has more than
/// `max_cells` pixels, square cells of that side / `max_cells` (the image reduced).
pub fn every_pixel(image: &RgbaImage, max_cells: u32) -> Cells {
    let side = f64::from(image.width().max(image.height()));
    let cell = (side / f64::from(max_cells.max(1))).max(1.0);
    let x = grid::Axis::even(cell, image.width() as usize);
    let y = grid::Axis::even(cell, image.height() as usize);
    sample(image, Grid { x, y, manual: false })
}

/// Pixel art after step 3: each cell's index in the palette (`u16::MAX`: transparent).
#[derive(Debug, Clone)]
pub struct PixelArt {
    pub fit: GridFit,
    pub columns: usize,
    pub rows: usize,
    pub labels: Vec<u16>,
    /// Output colors (RGBA).
    pub colors: Vec<[u8; 4]>,
    /// The palette: the colors of the cells, and the output colors they merged into.
    pub palette: Palette,
    /// The merging tolerance used (ΔE × 100), and whether it is the automatic one.
    pub tolerance: f64,
    pub automatic: bool,
}

/// \[definition] Label of a transparent cell.
pub const TRANSPARENT: u16 = u16::MAX;

impl PixelArt {
    /// The report, with the `cells` it was merged from.
    pub fn report(&self, cells: Option<&Cells>) -> PixelReport {
        PixelReport {
            grid: self.fit.clone(),
            cell_colors: self.palette.sources.len() as u32,
            colors: self.colors.len() as u32,
            tolerance: self.tolerance,
            automatic: self.automatic,
            spread: cells.map_or(0.0, |c| c.spread_de),
        }
    }

    /// The normalized image at `width` × `height`: each cell of the regular grid painted with
    /// its output color (the before/after of the pre-processing).
    ///
    /// # Panics
    /// Never: the buffer has the image's size.
    pub fn render(&self, width: u32, height: u32) -> RgbaImage {
        let s = self.fit.spec;
        let index = |v: f64, cell: f32, offset: f32, first: i32, n: usize| -> usize {
            let k = ((v - f64::from(offset)) / f64::from(cell)).floor() as i64 - i64::from(first);
            k.clamp(0, n as i64 - 1) as usize
        };
        let cols: Vec<usize> = (0..width)
            .map(|x| index(f64::from(x) + 0.5, s.cell_width, s.offset_x, self.fit.first_column, self.columns))
            .collect();
        let mut data = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            let j = index(f64::from(y) + 0.5, s.cell_height, s.offset_y, self.fit.first_row, self.rows);
            for &i in &cols {
                let l = self.labels[j * self.columns + i];
                data.extend_from_slice(&if l == TRANSPARENT {
                    [0, 0, 0, 0]
                } else {
                    self.colors[l as usize]
                });
            }
        }
        RgbaImage::new(width, height, data).expect("size")
    }
}

/// Step 3: the colors of the cells merged into the output colors. Colors within `tolerance` (ΔE
/// × 100; `None`: from the spread inside the cells) of a more frequent one join it (leader
/// clustering); then, while there are more than `max_colors` (0: no limit), the two closest merge.
/// A manual regrouping (`edit`) whose key matches replaces the automatic one.
///
/// # Panics
/// Never: every color found is listed.
#[allow(clippy::too_many_lines)] // the steps of one clustering, in order
pub fn merge(
    cells: &Cells,
    tolerance: Option<f32>,
    factor: f64,
    max_colors: u32,
    edit: Option<&PaletteEdit>,
) -> PixelArt {
    let px = cells.image.data().as_chunks::<4>().0;
    let automatic = tolerance.is_none();
    let tolerance = tolerance.map_or_else(
        || {
            let auto = (MERGE_FACTOR * cells.spread_de).clamp(AUTO_MERGE_RANGE.0, AUTO_MERGE_RANGE.1);
            (auto * factor).min(f64::from(crate::options::MAX_PIXEL_MERGE))
        },
        f64::from,
    );
    // Distinct opaque colors, most frequent first.
    let mut counts: Vec<([u8; 4], u32)> = Vec::new();
    {
        let mut sorted: Vec<u32> =
            px.iter().filter(|p| p[3] >= OPAQUE).map(|&p| u32::from_be_bytes(p)).collect();
        sorted.sort_unstable();
        for v in sorted {
            match counts.last_mut() {
                Some(last) if u32::from_be_bytes(last.0) == v => last.1 += 1,
                _ => counts.push((v.to_be_bytes(), 1)),
            }
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let labs: Vec<Lab> = counts.iter().map(|c| srgb_to_oklab([c.0[0], c.0[1], c.0[2]])).collect();
    let limit = (tolerance / 100.0) as f32;
    // Leader clustering: group of each distinct color.
    let mut leaders: Vec<usize> = Vec::new();
    let mut group: Vec<usize> = Vec::with_capacity(counts.len());
    for (i, lab) in labs.iter().enumerate() {
        let near = leaders
            .iter()
            .enumerate()
            .map(|(g, &l)| (g, labs[l].dist2(*lab)))
            .filter(|&(_, d)| d <= limit * limit)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((g, _)) = near {
            group.push(g);
        } else {
            group.push(leaders.len());
            leaders.push(i);
        }
    }
    let mut groups = leaders.len();
    // At most `max_colors`: merge the two closest groups (by their leaders), the smaller into
    // the larger.
    if max_colors > 0 {
        let weight = |g: usize, group: &[usize]| -> u32 {
            group.iter().zip(&counts).filter(|(x, _)| **x == g).map(|(_, c)| c.1).sum()
        };
        while groups > max_colors as usize {
            let alive: Vec<usize> = (0..leaders.len()).filter(|g| group.contains(g)).collect();
            let mut best = (f32::INFINITY, 0, 0);
            for (i, &a) in alive.iter().enumerate() {
                for &b in &alive[i + 1..] {
                    let d = labs[leaders[a]].dist2(labs[leaders[b]]);
                    if d < best.0 {
                        best = (d, a, b);
                    }
                }
            }
            let (_, a, b) = best;
            let (keep, gone) = if weight(a, &group) >= weight(b, &group) { (a, b) } else { (b, a) };
            for g in &mut group {
                if *g == gone {
                    *g = keep;
                }
            }
            groups -= 1;
        }
    }
    let sources_kept = counts.len().min(MAX_SOURCES);
    let key = fingerprint(&counts[..sources_kept]);
    let mut custom: Vec<Option<[u8; 3]>> = Vec::new();
    if let Some(e) = edit.filter(|e| e.key == key && e.groups.len() == sources_kept) {
        // The user's groups, renumbered in order of appearance; the colors left out of the
        // listed sources keep their automatic group, mapped to that of its leader.
        let mut ids: Vec<u32> = Vec::new();
        for (i, &g) in e.groups.iter().enumerate() {
            let k = ids.iter().position(|&x| x == g).unwrap_or_else(|| {
                ids.push(g);
                custom.push(e.colors.get(g as usize).cloned().flatten().and_then(|c| parse_hex(&c)));
                ids.len() - 1
            });
            group[i] = k + 1_000_000;
        }
        for i in sources_kept..counts.len() {
            let leader = leaders[group[i]];
            group[i] = group[leader.min(sources_kept - 1)];
        }
        for g in &mut group {
            *g -= 1_000_000;
        }
    }
    // Renumber the groups in order of first appearance (most frequent source first).
    let mut order: Vec<usize> = Vec::new();
    for &g in &group {
        if !order.contains(&g) {
            order.push(g);
        }
    }
    let index: Vec<usize> =
        group.iter().map(|g| order.iter().position(|o| o == g).expect("listed")).collect();
    // Each group's color: the weighted median of its members per channel (exact for one member),
    // unless the user chose one.
    let colors: Vec<[u8; 4]> = (0..order.len())
        .map(|g| {
            let members: Vec<&([u8; 4], u32)> =
                counts.iter().zip(&index).filter(|(_, x)| **x == g).map(|(c, _)| c).collect();
            if let Some(Some(c)) = custom.get(order[g]).filter(|_| !custom.is_empty()) {
                return [c[0], c[1], c[2], 255];
            }
            std::array::from_fn(|ch| weighted_median(members.iter().map(|m| (m.0[ch], m.1))))
        })
        .collect();
    let lookup = |p: [u8; 4]| -> u16 {
        if p[3] < OPAQUE {
            return TRANSPARENT;
        }
        let i = counts.binary_search_by(|c| c.0.cmp(&p)).ok();
        // `counts` is sorted by frequency: search linearly when not found by order.
        let i = i.filter(|&i| counts[i].0 == p).or_else(|| counts.iter().position(|c| c.0 == p));
        i.map_or(TRANSPARENT, |i| index[i] as u16)
    };
    let labels: Vec<u16> = px.iter().map(|&p| lookup(p)).collect();
    let hex = |c: [u8; 4]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let mut pixels = vec![0u32; colors.len()];
    for &l in &labels {
        if l != TRANSPARENT {
            pixels[l as usize] += 1;
        }
    }
    let palette = Palette {
        key,
        sources: counts[..sources_kept]
            .iter()
            .zip(&index)
            .map(|(c, &g)| SourceColor { color: hex(c.0), pixels: c.1, group: g as u32 })
            .collect(),
        groups: colors
            .iter()
            .enumerate()
            .map(|(g, &c)| ColorGroup {
                color: hex(c),
                pixels: pixels[g],
                custom: custom.get(order[g]).is_some_and(Option::is_some),
            })
            .collect(),
    };
    PixelArt {
        fit: cells.grid.fit(),
        columns: cells.image.width() as usize,
        rows: cells.image.height() as usize,
        labels,
        colors,
        palette,
        tolerance,
        automatic,
    }
}

fn weighted_median(values: impl Iterator<Item = (u8, u32)>) -> u8 {
    let mut v: Vec<(u8, u32)> = values.collect();
    v.sort_unstable();
    let total: u64 = v.iter().map(|x| u64::from(x.1)).sum();
    let mut seen = 0u64;
    for (value, n) in &v {
        seen += u64::from(*n);
        if 2 * seen >= total {
            return *value;
        }
    }
    v.last().map_or(0, |x| x.0)
}

fn fingerprint(colors: &[([u8; 4], u32)]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for c in colors {
        for &b in &c.0[..3] {
            h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    }
    h
}

fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

#[cfg(test)]
mod tests;
