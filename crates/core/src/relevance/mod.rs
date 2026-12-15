//! The guides of the Guide detection step (docs/UI.md §3.2) and their **relevance**: the guides
//! sought on the raster are global, aesthetic guides, not details. Each guide gets a score in
//! 0..=1 telling how much it carries the overall reading of the image, so that the overview
//! shows the structure of the image rather than a cloud of small details, and so that later the
//! tracing can tell the details that may go from those that must stay (docs/UI.md §3.2,
//! docs/ALGORITHM.md §7.4).
//!
//! The score is the weighted geometric mean of five factors, each in 0..=1:
//!
//! - **scale**: its length L (perimeter for a closed shape) over a share of the image's diagonal
//!   D, min(1, L / ([`SCALE_SHARE`] · D)): long lines and large circles organize the image;
//! - **contrast**: its mean color step c (Oklab), c / (c + [`CONTRAST_HALF`]): a faint boundary
//!   matters less than a strong one (1 for spots, whose step is not measured);
//! - **significance**: −log₁₀ NFA over [`SIGNIFICANCE_FULL`], at most 1 (1 for edge chains and
//!   thin strokes, which have no a contrario test: they passed the noise thresholds);
//! - **persistence**: E / (E + [`PERSISTENCE_SCALE`]), E the extent (L for an open line, L / π
//!   for a closed contour, about its diameter): what survives a blur of that size (a coarser
//!   level of the pyramid) is structure, what vanishes under it is detail;
//! - **isolation**: 1 / (1 + n / [`CLUTTER`]), n the guides of the same script whose key point is
//!   within [`NEIGHBORHOOD`] · D and that are not much larger: one of many similar small features
//!   is texture.
//!
//! Weights [`WEIGHTS`]. Deterministic: no randomness, a fixed order.

pub mod cues;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::detect::{Geometry, Kind, RasterGuide};
use crate::edges::Edges;

/// \[taste] A guide this long, as a share of the image's diagonal, has the full scale factor.
pub const SCALE_SHARE: f64 = 0.15;
/// \[perception] Color step (Oklab) at which the contrast factor is one half: a clearly visible
/// boundary.
pub const CONTRAST_HALF: f64 = 0.05;
/// \[taste] −log₁₀ NFA at which the significance factor is full.
pub const SIGNIFICANCE_FULL: f64 = 10.0;
/// \[taste] Length (px) at which the persistence factor is one half: the blur of the third level
/// of the pyramid.
pub const PERSISTENCE_SCALE: f64 = 8.0;
/// \[taste] Neighborhood of the isolation factor (share of the diagonal), and the number of
/// similar neighbors at which it is one half.
pub const NEIGHBORHOOD: f64 = 0.1;
pub const CLUTTER: f64 = 4.0;
/// \[taste] Weights of scale, contrast, significance, persistence and isolation.
pub const WEIGHTS: [f64; 5] = [0.4, 0.15, 0.15, 0.15, 0.15];
/// \[taste] Automatic minimum relevance of the guides shown per script (edges, base shapes, thin
/// strokes and spots, grid), and under the experiment `relevant_guides` of those given to the
/// tracing. Set on the distributions of the corpus: thin strokes are thin, broken and clustered,
/// and score lower than boundaries of the same importance.
pub const AUTO_MIN_RELEVANCE: [f32; 4] = [0.45, 0.45, 0.3, 0.0];
/// \[budget] Most guides listed per script, the most relevant first.
pub const MAX_PER_SCRIPT: usize = 1500;

/// A script of the Guide detection step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Script {
    /// The edge chains.
    Edges,
    /// The base shapes: segments, arcs, circles, ellipses.
    Shapes,
    /// Thin strokes and spots.
    Strokes,
    /// The pixel-art grid.
    Grid,
}

/// What a guide of the Guide detection step is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ItemKind {
    Chain,
    Segment,
    Arc,
    Circle,
    Ellipse,
    Stroke,
    Spot,
    GridLine,
}

/// The factors of a guide's relevance (each 0..=1).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Factors {
    pub scale: f32,
    pub contrast: f32,
    pub significance: f32,
    pub persistence: f32,
    pub isolation: f32,
}

/// A guide of the Guide detection step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GuideItem {
    pub script: Script,
    pub kind: ItemKind,
    /// Key point (px of the image of the set).
    pub x: f32,
    pub y: f32,
    /// Length (perimeter for a closed shape, px) and −log₁₀ NFA (0 without a test).
    pub length: f32,
    pub significance: f32,
    pub relevance: f32,
    pub factors: Factors,
    /// Used by the tracing (base shapes kept by their filter, strokes and spots; always for
    /// edges and grid lines).
    pub used: bool,
    /// Edge chains: the median blur `σ_b` (px) of the points where it was measured; `None` for
    /// the other guides and for a chain with no measured point.
    pub blur: Option<f32>,
    /// SVG path drawing it.
    pub d: String,
}

/// The guides of every script, most relevant first within each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GuideSet {
    /// Size of the image the coordinates are in.
    pub image_width: u32,
    pub image_height: u32,
    pub guides: Vec<GuideItem>,
    /// The automatic minimum relevance per script (edges, shapes, strokes, grid).
    pub auto_min_relevance: [f32; 4],
    /// Guides left out per script beyond [`MAX_PER_SCRIPT`] (edges, shapes, strokes, grid).
    pub omitted: [u32; 4],
}

/// A guide before its isolation is known.
struct Raw {
    item: GuideItem,
    contrast: Option<f64>,
    closed: bool,
}

fn norm(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

fn factor(v: f64) -> f32 {
    v.clamp(0.0, 1.0) as f32
}

/// The relevance of guides of one script: the factors other than isolation from their length,
/// contrast and significance; then isolation among them; then the score.
fn score(raw: Vec<Raw>, diagonal: f64) -> Vec<GuideItem> {
    let mut items: Vec<GuideItem> = raw
        .into_iter()
        .map(|r| {
            let mut item = r.item;
            let l = f64::from(item.length);
            item.factors = Factors {
                scale: factor(l / (SCALE_SHARE * diagonal)),
                contrast: r.contrast.map_or(1.0, |c| factor(c / (c + CONTRAST_HALF))),
                significance: if item.significance > 0.0 {
                    factor(f64::from(item.significance) / SIGNIFICANCE_FULL)
                } else {
                    1.0
                },
                persistence: {
                    let e = if r.closed { l / std::f64::consts::PI } else { l };
                    factor(e / (e + PERSISTENCE_SCALE))
                },
                isolation: 1.0,
            };
            item
        })
        .collect();
    // Isolation: neighbors on a grid of cells of the neighborhood's size.
    let reach = (NEIGHBORHOOD * diagonal).max(1.0);
    let cell = |x: f32| (f64::from(x) / reach).floor() as i64;
    let mut grid: std::collections::BTreeMap<(i64, i64), Vec<usize>> = std::collections::BTreeMap::new();
    for (k, it) in items.iter().enumerate() {
        grid.entry((cell(it.x), cell(it.y))).or_default().push(k);
    }
    let isolation: Vec<f32> = items
        .iter()
        .enumerate()
        .map(|(k, it)| {
            let (cx, cy) = (cell(it.x), cell(it.y));
            let mut n = 0usize;
            for gy in cy - 1..=cy + 1 {
                for gx in cx - 1..=cx + 1 {
                    for &j in grid.get(&(gx, gy)).map_or(&[][..], Vec::as_slice) {
                        let o = &items[j];
                        let d = norm(f64::from(o.x - it.x), f64::from(o.y - it.y));
                        if j != k && d <= reach && o.length <= 2.0 * it.length {
                            n += 1;
                        }
                    }
                }
            }
            factor(1.0 / (1.0 + n as f64 / CLUTTER))
        })
        .collect();
    for (it, iso) in items.iter_mut().zip(isolation) {
        it.factors.isolation = iso;
        let f = it.factors;
        let values = [f.scale, f.contrast, f.significance, f.persistence, f.isolation];
        let log: f64 =
            values.iter().zip(WEIGHTS).map(|(&v, w)| w * crate::num::math::ln(f64::from(v).max(1e-6))).sum();
        it.relevance = factor(crate::num::math::exp(log));
    }
    items
}

/// Polyline path through points `0..n` of `at`, at most about 64 vertices.
fn polyline(n: usize, closed: bool, at: impl Fn(usize) -> (f64, f64)) -> String {
    use std::fmt::Write;
    let step = (n / 64).max(1);
    let mut d = String::new();
    let mut k = 0;
    while k < n {
        let (x, y) = at(k);
        let _ = write!(d, "{}{:.1} {:.1}", if k == 0 { 'M' } else { 'L' }, x, y);
        k += step;
    }
    if !(n - 1).is_multiple_of(step) {
        let (x, y) = at(n - 1);
        let _ = write!(d, "L{x:.1} {y:.1}");
    }
    if closed {
        d.push('Z');
    }
    d
}

fn path_length(n: usize, closed: bool, at: &impl Fn(usize) -> (f64, f64)) -> f64 {
    let mut l = 0.0;
    for k in 1..n {
        let (a, b) = (at(k - 1), at(k));
        l += norm(b.0 - a.0, b.1 - a.1);
    }
    if closed && n > 2 {
        let (a, b) = (at(n - 1), at(0));
        l += norm(b.0 - a.0, b.1 - a.1);
    }
    l
}

/// Mean visible step of the edge points in `support`: √(ΔE² + Δα²), the Oklab step and the
/// opacity step together (the outline of a shape on a transparent background is an opacity step
/// over colors that are not seen).
fn support_contrast(edges: &Edges, support: &[(u32, u32)]) -> Option<f64> {
    let p = &edges.points;
    let (mut sum, mut n) = (0.0, 0usize);
    for &(a, b) in support {
        let end = (b as usize).min(p.contrast.len());
        for i in (a as usize)..end {
            let (c, alpha) = (p.contrast[i], p.alpha[i]);
            sum += f64::from(c[0] * c[0] + c[1] * c[1] + c[2] * c[2] + alpha * alpha).sqrt();
            n += 1;
        }
    }
    (n > 0).then(|| sum / n as f64)
}

/// The length (perimeter for a closed shape) of a raster guide.
pub fn guide_length(g: &RasterGuide) -> f64 {
    match &g.geometry {
        Geometry::Segment { a, b } => norm(b.0 - a.0, b.1 - a.1),
        Geometry::Circle { circle, sweep, .. } => {
            if g.kind == Kind::Circle {
                std::f64::consts::TAU * circle.r
            } else {
                circle.r * sweep.abs()
            }
        }
        Geometry::Ellipse { ellipse, sweep, .. } => {
            // Ramanujan's perimeter, in proportion to the sweep.
            let (a, b) = (ellipse.a, ellipse.b);
            let h = crate::num::sq((a - b) / (a + b));
            let full = std::f64::consts::PI * (a + b) * (1.0 + 3.0 * h / (10.0 + (4.0 - 3.0 * h).sqrt()));
            if g.kind == Kind::Ellipse { full } else { full * (sweep.abs() / std::f64::consts::TAU).min(1.0) }
        }
        Geometry::Blob { r, .. } => std::f64::consts::TAU * r,
        Geometry::Junction { .. } => 0.0,
    }
}

/// The relevance of each raster guide of `guides` (stage D, junctions 0), in their order: the
/// same score as in the Guide detection step, the base shapes and the spots each among their own.
pub fn raster_relevance(guides: &[RasterGuide], edges: &Edges, width: u32, height: u32) -> Vec<f32> {
    let diagonal = norm(f64::from(width), f64::from(height));
    let mut out = vec![0.0; guides.len()];
    for spots in [false, true] {
        let idx: Vec<usize> = (0..guides.len())
            .filter(|&k| guides[k].kind != Kind::Junction && (guides[k].kind == Kind::Blob) == spots)
            .collect();
        let raw = idx.iter().map(|&k| raster_raw(&guides[k], edges, true)).collect();
        for (k, it) in idx.iter().zip(score(raw, diagonal)) {
            out[*k] = it.relevance;
        }
    }
    out
}

fn raster_raw(g: &RasterGuide, edges: &Edges, used: bool) -> Raw {
    let (kind, script) = match g.kind {
        Kind::Segment => (ItemKind::Segment, Script::Shapes),
        Kind::Arc => (ItemKind::Arc, Script::Shapes),
        Kind::Circle => (ItemKind::Circle, Script::Shapes),
        Kind::Ellipse => (ItemKind::Ellipse, Script::Shapes),
        Kind::Blob | Kind::Junction => (ItemKind::Spot, Script::Strokes),
    };
    Raw {
        item: GuideItem {
            script,
            kind,
            x: g.key.0 as f32,
            y: g.key.1 as f32,
            length: guide_length(g) as f32,
            significance: g.significance.max(0.0) as f32,
            relevance: 0.0,
            factors: Factors::default(),
            used,
            blur: None,
            d: crate::detect::arena::path(g),
        },
        contrast: if g.kind == Kind::Blob { None } else { support_contrast(edges, &g.support) },
        closed: matches!(g.kind, Kind::Circle | Kind::Ellipse | Kind::Blob),
    }
}

/// The guides of the edge chains, the base shapes (`raw`, with whether the filter kept each),
/// the thin strokes and the spots, scored.
/// Median blur `σ_b` (px) over the points `s..s + n` whose blur was measured (`blur_raw` not NaN).
fn chain_blur(p: &crate::edges::EdgePoints, s: usize, n: usize) -> Option<f32> {
    let mut v: Vec<f32> = (s..s + n).filter(|&i| !p.blur_raw[i].is_nan()).map(|i| p.sigma_b[i]).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_unstable_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

pub fn guide_set(edges: &Edges, shapes: &[(&RasterGuide, bool)], width: u32, height: u32) -> GuideSet {
    let diagonal = norm(f64::from(width), f64::from(height));
    let p = &edges.points;
    let chains: Vec<Raw> = edges
        .chains
        .iter()
        .filter(|c| c.len >= 2)
        .map(|c| {
            let (s, n) = (c.start as usize, c.len as usize);
            let at = |k: usize| (p.x[s + k], p.y[s + k]);
            let mid = at(n / 2);
            Raw {
                item: GuideItem {
                    script: Script::Edges,
                    kind: ItemKind::Chain,
                    x: mid.0 as f32,
                    y: mid.1 as f32,
                    length: path_length(n, c.closed, &at) as f32,
                    significance: 0.0,
                    relevance: 0.0,
                    factors: Factors::default(),
                    used: true,
                    blur: chain_blur(p, s, n),
                    d: polyline(n, c.closed, at),
                },
                contrast: support_contrast(edges, &[(c.start, c.start + c.len)]),
                closed: c.closed,
            }
        })
        .collect();
    let base: Vec<Raw> = shapes
        .iter()
        .filter(|(g, _)| !matches!(g.kind, Kind::Junction | Kind::Blob))
        .map(|(g, kept)| raster_raw(g, edges, *kept))
        .collect();
    let r = &edges.ridges;
    let mut strokes: Vec<Raw> = r
        .chains
        .iter()
        .filter(|c| c.1 >= 2)
        .map(|&(s, n, closed)| {
            let (s, n) = (s as usize, n as usize);
            let at = |k: usize| (r.x[s + k], r.y[s + k]);
            let mid = at(n / 2);
            let contrast = (s..s + n).map(|i| f64::from(r.contrast[i].abs())).sum::<f64>() / n as f64;
            Raw {
                item: GuideItem {
                    script: Script::Strokes,
                    kind: ItemKind::Stroke,
                    x: mid.0 as f32,
                    y: mid.1 as f32,
                    length: path_length(n, closed, &at) as f32,
                    significance: 0.0,
                    relevance: 0.0,
                    factors: Factors::default(),
                    used: true,
                    blur: None,
                    d: polyline(n, closed, at),
                },
                contrast: Some(contrast),
                closed,
            }
        })
        .collect();
    strokes.extend(
        shapes.iter().filter(|(g, _)| g.kind == Kind::Blob).map(|(g, kept)| raster_raw(g, edges, *kept)),
    );
    let mut guides = Vec::new();
    let mut omitted = [0u32; 4];
    for (k, raw) in [chains, base, strokes].into_iter().enumerate() {
        let mut items = score(raw, diagonal);
        items.sort_by(|a, b| {
            b.relevance.total_cmp(&a.relevance).then(a.x.total_cmp(&b.x)).then(a.y.total_cmp(&b.y))
        });
        omitted[k] = items.len().saturating_sub(MAX_PER_SCRIPT) as u32;
        items.truncate(MAX_PER_SCRIPT);
        guides.extend(items);
    }
    GuideSet {
        image_width: width,
        image_height: height,
        guides,
        auto_min_relevance: AUTO_MIN_RELEVANCE,
        omitted,
    }
}

/// The guides of a pixel-art image: its grid lines (px of the source).
pub fn grid_set(
    p: &crate::pixel::PixelArt,
    cells: Option<&crate::pixel::Cells>,
    width: u32,
    height: u32,
) -> GuideSet {
    let line = |vertical: bool, v: f64| GuideItem {
        script: Script::Grid,
        kind: ItemKind::GridLine,
        x: if vertical { v as f32 } else { 0.5 * width as f32 },
        y: if vertical { 0.5 * height as f32 } else { v as f32 },
        length: if vertical { height as f32 } else { width as f32 },
        significance: 0.0,
        relevance: 1.0,
        factors: Factors { scale: 1.0, contrast: 1.0, significance: 1.0, persistence: 1.0, isolation: 1.0 },
        used: true,
        blur: None,
        d: if vertical { format!("M{v:.2} 0V{height}") } else { format!("M0 {v:.2}H{width}") },
    };
    let mut guides = Vec::new();
    // The boundaries as measured (drift included) when known, else the regular grid.
    let s = p.fit.spec;
    let regular = |first: i32, n: u32, cell: f32, offset: f32| -> Vec<f64> {
        (0..=n).map(|i| f64::from(offset) + f64::from(first + i as i32) * f64::from(cell)).collect()
    };
    let xs = cells.map_or_else(
        || regular(p.fit.first_column, p.fit.columns, s.cell_width, s.offset_x),
        |c| c.grid.x.lines.clone(),
    );
    let ys = cells.map_or_else(
        || regular(p.fit.first_row, p.fit.rows, s.cell_height, s.offset_y),
        |c| c.grid.y.lines.clone(),
    );
    guides.extend(xs.iter().filter(|&&x| x > 0.0 && x < f64::from(width)).map(|&x| line(true, x)));
    guides.extend(ys.iter().filter(|&&y| y > 0.0 && y < f64::from(height)).map(|&y| line(false, y)));
    GuideSet {
        image_width: width,
        image_height: height,
        guides,
        auto_min_relevance: AUTO_MIN_RELEVANCE,
        omitted: [0; 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::{Geom, Scene, Shape};

    fn session(image: &crate::RgbaImage) -> crate::Session {
        crate::Session::new(image, &crate::Options::default(), &mut || 0.0).expect("session")
    }

    #[test]
    fn relevance_is_bounded_deterministic_and_favors_structure() {
        // A large disc and a field of small dots: the disc's outline is structure, the dots are
        // texture.
        let mut sc = Scene::new(320, 240, [0.95, 0.95, 0.9]);
        sc.shapes.push(Shape::solid(Geom::Circle { center: (110.0, 120.0), r: 80.0 }, [0.1, 0.3, 0.7]));
        for i in 0..8 {
            for j in 0..6 {
                let c = (215.0 + 12.0 * f64::from(i), 40.0 + 30.0 * f64::from(j));
                sc.shapes.push(Shape::solid(Geom::Circle { center: c, r: 2.5 }, [0.6, 0.2, 0.1]));
            }
        }
        let image = sc.image();
        let a = session(&image).guide_set();
        assert_eq!(a, session(&image).guide_set(), "deterministic");
        assert!(a.guides.iter().all(|g| (0.0..=1.0).contains(&g.relevance)));
        let edges: Vec<&GuideItem> = a.guides.iter().filter(|g| g.script == Script::Edges).collect();
        let disc = edges.iter().filter(|g| g.x < 200.0).map(|g| g.relevance).fold(0.0f32, f32::max);
        let dots = edges.iter().filter(|g| g.x > 205.0).map(|g| g.relevance).fold(0.0f32, f32::max);
        assert!(disc >= AUTO_MIN_RELEVANCE[0] && dots < AUTO_MIN_RELEVANCE[0], "disc {disc}, dots {dots}");
        // Most relevant first, within each script; no junction is listed.
        for w in edges.windows(2) {
            assert!(w[0].relevance >= w[1].relevance);
        }
        assert!(a.guides.iter().all(|g| g.kind != ItemKind::GridLine));
        // The edge chains carry their sharpness; the other guides none.
        assert!(edges.iter().any(|g| g.blur.is_some_and(|b| (0.0..3.0).contains(&b))));
        assert!(a.guides.iter().filter(|g| g.script != Script::Edges).all(|g| g.blur.is_none()));
    }

    #[test]
    fn a_transparent_outline_is_relevant() {
        // A black disc on a transparent background: the color step at its outline is nothing,
        // the opacity step is all.
        let mut sc = Scene::new(320, 240, [0.0, 0.0, 0.0]);
        sc.background_alpha = 0.0;
        sc.shapes.push(Shape::solid(Geom::Circle { center: (160.0, 120.0), r: 80.0 }, [0.0, 0.0, 0.0]));
        let set = session(&sc.image()).guide_set();
        let best = set
            .guides
            .iter()
            .filter(|g| g.script == Script::Edges)
            .map(|g| g.relevance)
            .fold(0.0f32, f32::max);
        assert!(best >= AUTO_MIN_RELEVANCE[0], "outline {best}");
    }

    #[test]
    fn a_pixel_art_set_is_its_grid() {
        let (cells, palette) = crate::synth::pixel::sprite(10, 8, 4, 1);
        let up = crate::synth::pixel::Upscale {
            cell: (8.0, 8.0),
            offset: (0.0, 0.0),
            drift: 0.0,
            blur: 0.0,
            noise: 0.0,
        };
        let image = crate::synth::pixel::render(&cells, 10, &palette, 80, 64, up, 1);
        let set = session(&image).guide_set();
        assert_eq!((set.image_width, set.image_height), (80, 64));
        // 9 inner vertical and 7 inner horizontal lines.
        assert_eq!(set.guides.len(), 16);
        assert!(set.guides.iter().all(|g| g.kind == ItemKind::GridLine && g.script == Script::Grid));
    }
}
