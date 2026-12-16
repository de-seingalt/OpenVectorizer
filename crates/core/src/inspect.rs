//! Inspection of stages A to C of a [`Session`] for the interface (docs/UI.md, step 1): what the
//! raster analysis measured, and maps of it drawn over the image. Read-only: nothing here
//! changes a vectorization, and nothing is computed unless asked for.
//!
//! A map is a [`Layer`]: a grid of bytes, one per cell of `cell` × `cell` pixels of the image it
//! was measured on, encoded as colors (RGBA), as a heat value (0 = nothing, 1..=255 spread
//! linearly, or logarithmically, from `min` to `max`), or as classes (0 = nothing).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::detect::arena::{Geometry, Kind, RasterGuide, dto_kind, path};
use crate::edges::{FLAG_CROWDED, FLAG_FALLBACK, FLAG_STROKE};
use crate::guide::GuideKind;
use crate::num::math::ln;
use crate::perception::{LabImage, SLOPE_TOP, Salient, salient_zones, smooth_areas};
use crate::raster::classify::{JPEG_SCORE, JPEG_SIGNIFICANCE};
use crate::raster::noise::{FACTOR_RANGE, TILE as NOISE_TILE};
use crate::zones::{HUE_TOLERANCE, ZoneSettings, family_color, hue_distance, zones};
use crate::{RgbaImage, Session};

/// What the raster analysis of a session measured (stages A to C).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AnalysisReport {
    /// Size of the image given to the engine.
    pub source_width: u32,
    pub source_height: u32,
    /// Size analyzed: the source, or its reduction to the pixel cap.
    pub width: u32,
    pub height: u32,
    /// Pixels analyzed at most for this source: the cap of the settings (automatic, or the
    /// voluntary reduction), and no more than the source's own pixels.
    pub pixel_cap: f64,
    /// JPEG detection (§4.1): the block-boundary step ratio and its significance (standard
    /// errors), with the thresholds both must reach.
    pub jpeg: bool,
    pub jpeg_score: f64,
    pub jpeg_significance: f64,
    pub jpeg_score_threshold: f64,
    pub jpeg_significance_threshold: f64,
    /// Pixel art: the grid and the merging of the colors of its cells.
    pub pixel_art: Option<crate::pixel::PixelReport>,
    /// Smaller side under 128 px: finer detection scale.
    pub small: bool,
    pub transparent: bool,
    /// Detection scale σ₀ (px).
    pub sigma0: f64,
    pub noise: NoiseReport,
    /// Blur `σ_b` of the edges (px), over the edge points where it was measured; `None` without
    /// such points.
    pub blur: Option<Spread>,
    /// Share of the edge points whose blur was measured.
    pub blur_measured: f64,
    pub edges: EdgeReport,
    pub busy: BusyReport,
    pub cleanup: CleanupReport,
    /// What the image is made of: main colors, soft boundaries, thin strokes (information only).
    pub features: ImageFeatures,
    /// Colorfulness of the analyzed image (Hasler and Süsstrunk), composited on white: under 15
    /// hardly colorful, above 80 very colorful.
    pub colorfulness: f64,
    /// Base shapes of stage D, by kind (segments, corners, arcs, circles, ellipses,
    /// junctions; the blobs are counted with the thin strokes).
    pub shapes: Vec<ShapeCount>,
    /// Duration of each stage of the analysis (ms), in order; sub-stages are named
    /// `stage: part`.
    pub timings: Vec<Timing>,
}

/// What an image is made of, measured on its analysis and posterization. Information only:
/// it explains why a result is heavy (many colors, shading, line work); no setting reads it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImageFeatures {
    /// Source colors of the posterization that cover at least [`COLOR_SHARE`] of the pixels
    /// each.
    pub colors: u32,
    /// Share of the region boundaries that no edge explains (posterization edges: gradients,
    /// shading, texture).
    pub soft: f64,
    /// Share of the tiles busier than the image's median (§12.2).
    pub busy: f64,
    /// Thin strokes per megapixel (§5.7): line work.
    pub strokes: f64,
}

/// \[taste] Share of the pixels a counted main color must cover (under it: anti-aliasing,
/// specks).
pub const COLOR_SHARE: f64 = 0.003;

/// How many base shapes of one kind were detected, kept by the filter, and followed by the last
/// tracing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ShapeCount {
    pub kind: GuideKind,
    pub detected: u32,
    pub kept: u32,
    pub followed: u32,
}

/// What became of a base shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ShapeStatus {
    /// Kept as a guide, and the last tracing follows it.
    Followed,
    /// Kept as a guide; the tracing did not need it (or it does not snap to this kind).
    Kept,
    /// Left out by the filter (its kind is off, or it is less significant than the minimum).
    Dropped,
}

/// A base shape of stage D, for the overlay of the pre-processing step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BaseShape {
    pub kind: GuideKind,
    /// Key point (its middle, vertex, topmost point or position; px of the analyzed image).
    pub x: f32,
    pub y: f32,
    /// −log₁₀ NFA (0 for a junction, which has no a contrario test).
    pub significance: f32,
    pub status: ShapeStatus,
    /// Length of a segment, radius of an arc, circle or rounded corner, semi-major axis of an
    /// ellipse (px); opening of a corner (degrees); number of zones that meet at a junction.
    pub size: f32,
    /// SVG path drawing it, in px of the analyzed image.
    pub d: String,
}

/// The base shapes of a session, most significant first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ShapeList {
    /// Size of the analyzed image (the coordinates of the shapes).
    pub image_width: u32,
    pub image_height: u32,
    pub shapes: Vec<BaseShape>,
    /// Shapes left out of the list beyond [`MAX_SHAPES`].
    pub omitted: u32,
}

/// A family of the similar-color zones, in the legend of their map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LegendEntry {
    /// sRGB color on the map.
    pub color: [u8; 3],
    /// Mean hue (degrees); `None` for the neutral family.
    pub hue: Option<f64>,
    /// Share of the opaque pixels.
    pub share: f64,
    pub zones: u32,
}

/// Minimum, median, 90th percentile and maximum of a quantity.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Spread {
    pub min: f64,
    pub median: f64,
    pub p90: f64,
    pub max: f64,
}

/// The noise model (§4.3), in 8-bit codes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoiseReport {
    /// Red, green, blue.
    pub channels: Vec<NoiseChannel>,
    /// Floor of the noise (codes): 2 for a JPEG, else 0.5.
    pub floor: f64,
    /// Mean noise of the alpha channel over the image (codes), when alpha varies.
    pub alpha: Option<f64>,
    /// Local factor of the noise (robust MAD ratio to the level function) over its tiles.
    pub factor: Spread,
    pub factor_tile: u32,
    pub factor_tiles: u32,
    /// Manual factor applied to the measured model (1 = as measured).
    pub scale: f64,
}

/// The noise level function of one channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoiseChannel {
    /// Level classes measured (codes) and the noise at each (codes).
    pub levels: Vec<f64>,
    pub sigmas: Vec<f64>,
    /// Mean noise over the pixels of the image (codes, local factor and floor included).
    pub mean: f64,
}

/// The edge detection (§5).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EdgeReport {
    /// Active channels (3 colors, plus alpha).
    pub channels: u32,
    /// Local maxima above the low threshold, then the points kept by the chaining.
    pub candidates: u32,
    pub points: u32,
    pub chains: u32,
    /// Factor applied to the thresholds (measured noise of the tensor, M2) and the tiles whose
    /// local factor exceeds it (P7).
    pub threshold_scale: f64,
    pub raised_tiles: u32,
    /// Manual factor in the threshold factor (1 = none), and whether the local thresholds
    /// are on (they apply to a JPEG only).
    pub manual_factor: f64,
    pub local_thresholds: bool,
    pub t_low: f64,
    pub t_high: f64,
    /// Points flanking a thin stroke, crowded by another edge, or localized by the fallback.
    pub stroke_flanks: u32,
    pub crowded: u32,
    pub fallback: u32,
    /// Strength E = √λ+ of the points (units of noise).
    pub strength: Option<Spread>,
    /// Thin strokes (Steger, §5.7): center points and strokes; blobs (§6.5).
    pub ridge_points: u32,
    pub ridges: u32,
    pub blobs: u32,
    /// Width of the thin strokes (px), over their center points, and radius of the spots (px).
    pub stroke_width: Option<Spread>,
    pub spot_radius: Option<Spread>,
    /// Share of the pixels in tiles that the edge detection skipped as flat.
    pub skipped: f64,
}

/// Local complexity (§12.2): tiles whose edge density exceeds the image's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BusyReport {
    pub tile: u32,
    pub tiles: u32,
    pub busy_tiles: u32,
    /// Largest `κ_loc`.
    pub max: f64,
    /// Whether the tracing reads it (an engine variant, off by default).
    pub used: bool,
}

/// The clean-up (bilateral filter) before the colors are analyzed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CleanupReport {
    /// The setting used (0..=1).
    pub strength: f32,
    /// The strength of the Preparation clean-up of the linear chain (research 14 §3.4): as set
    /// (the override, or automatic), the automatic one, why, and the noise at mid gray it was
    /// decided from (8-bit codes).
    pub prepared_strength: f32,
    pub automatic_strength: f32,
    pub reason: crate::raster::cleanup::CleanupReason,
    pub noise_mid: f64,
    /// The two-level noise (research 15 §4, 8-bit codes of luma): away from the strong steps, and
    /// at the clipped levels (against black or white).
    pub noise_far: f64,
    pub noise_clipped: f64,
    /// Share of the pixels changed, and their mean and largest change (RGB distance, codes).
    pub changed: f64,
    pub mean_change: f64,
    pub max_change: f64,
}

/// Duration of one stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Timing {
    pub stage: String,
    pub ms: f64,
}

/// A map of the analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LayerKind {
    /// The image analyzed: the source reduced to the pixel cap (or by the size ratio), before
    /// the clean-up (RGBA, at its own size).
    Analyzed,
    /// The image after the clean-up.
    Cleaned,
    /// What the clean-up removed, amplified around mid gray.
    Removed,
    /// Local noise (codes): level function × local factor, floor included.
    Noise,
    /// JPEG block artifacts: ratio of the steps across each 8 × 8 block's boundaries to the
    /// steps inside it (measured on the source image).
    Blocks,
    /// Local complexity `κ_loc` by tile (0: clear).
    Busy,
    /// Local factor of the edge thresholds, where it exceeds the global one.
    Thresholds,
    /// Edge points by strength (log scale).
    Edges,
    /// Edge points by blur `σ_b`.
    Blur,
    /// Boundary points of the posterization: on a real edge (1) or a posterization edge (2);
    /// under the tracing by relevance (§9.5), a real edge simplified (3) or detail (4).
    Status,
    /// Thin-stroke center points (1) and blob outlines (2).
    Ridges,
    /// Similar-color zones: hue families, lightness and contrast left out (RGBA, with a
    /// legend).
    Zones,
    /// The image the edge detection reads (and the base shapes, thin strokes and spots that
    /// come from its edges), after its input treatments (RGBA).
    Input,
    /// Pixel art: each cell painted with its output color, at the size of the source (RGBA).
    PixelArt,
    /// Salient zones: the image in dim gray, the zones that pop out painted by hue family, the
    /// texture elements light (RGBA, with a legend and [`LayerInfo::salient`]).
    Salient,
    /// Smooth areas: the image in dim gray, the smooth gradients painted by their slope, the
    /// flat smooth areas a lighter gray (RGBA, with [`LayerInfo::smooth`]).
    Smooth,
}

/// How the bytes of a layer are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Encoding {
    Rgba,
    Heat,
    Classes,
}

/// Description of the bytes of a [`Layer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LayerInfo {
    pub kind: LayerKind,
    /// Size of the grid (cells).
    pub width: u32,
    pub height: u32,
    /// Side of a cell, in pixels of the image measured.
    pub cell: u32,
    /// Size of the image measured: the analyzed image, or the source for [`LayerKind::Blocks`].
    pub image_width: u32,
    pub image_height: u32,
    pub encoding: Encoding,
    /// Heat: values of bytes 1 and 255 (in between: linear, or linear in the logarithm).
    pub min: f64,
    pub max: f64,
    pub log: bool,
    /// Amplification of a difference drawn as colors.
    pub gain: f64,
    /// Classes: number of cells or points of each class (index 0 = class 1); heat: number of
    /// cells with a value; zones: number of zones.
    pub counts: Vec<u32>,
    /// Zones: the families of the map.
    pub legend: Vec<LegendEntry>,
    /// Salient zones: what the map shows.
    pub salient: Option<SalientReport>,
    /// Smooth areas: what the map shows.
    pub smooth: Option<SmoothReport>,
}

/// The salient zones of the analyzed image ([`crate::perception::salient_zones`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SalientReport {
    /// Zones that pop out of their surround, texture elements left out.
    pub zones: u32,
    /// Texture elements: salient zones with many similar ones around them.
    pub textures: u32,
    /// Share of the image covered by the zones.
    pub share: f64,
    /// Contrast of the zones with their surround (ΔE, Oklab ×100; about 2 is just noticeable).
    pub contrast: Option<Spread>,
}

/// The smooth areas of the analyzed image ([`crate::perception::smooth_areas`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SmoothReport {
    /// Smooth gradients, and flat smooth areas.
    pub gradients: u32,
    pub flat: u32,
    /// Shares of the image covered by each.
    pub gradient_share: f64,
    pub flat_share: f64,
    /// Mean slope of each gradient (ΔE per px).
    pub slope: Option<Spread>,
    /// Color span of each gradient (ΔE).
    pub span: Option<Spread>,
}

/// A map: its description and its bytes (1 per cell, 4 for RGBA).
#[derive(Debug, Clone)]
pub struct Layer {
    pub info: LayerInfo,
    pub data: Vec<u8>,
}

/// \[taste] Amplification of what the clean-up removed.
const REMOVED_GAIN: f64 = 8.0;
/// \[taste] Quantile of a per-pixel quantity at the top of its heat scale (the rare extremes
/// saturate instead of flattening the rest).
const HEAT_QUANTILE: f64 = 0.99;
/// \[definition] Block side of JPEG compression.
const JPEG_BLOCK: u32 = 8;
/// \[numeric] Bins of the histogram that places [`HEAT_QUANTILE`] of the noise map.
const HISTOGRAM_BINS: usize = 4096;
/// \[taste] Block-step ratio at the top of the scale of [`LayerKind::Blocks`].
const BLOCK_RATIO_MAX: f64 = 3.0;
/// \[numeric] Fewest steps on the boundaries, and inside, for a block to have a ratio.
const BLOCK_MIN_STEPS: [u32; 2] = [4, 8];
/// \[definition] Luma steps (×8) above this are edges, left out as in the classification (§4.1).
const BLOCK_MAX_STEP: i32 = 96;
/// \[budget] Most base shapes listed for the overlay, by decreasing significance.
pub const MAX_SHAPES: usize = 5000;

fn spread(values: &mut [f64]) -> Option<Spread> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    let at = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    Some(Spread { min: values[0], median: at(0.5), p90: at(0.9), max: values[values.len() - 1] })
}

fn quantile(values: &[f32], q: f64) -> f64 {
    let mut v: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if v.is_empty() {
        return 0.0;
    }
    let k = ((v.len() - 1) as f64 * q).round() as usize;
    f64::from(*v.select_nth_unstable_by(k, f32::total_cmp).1)
}

/// Byte of `v` on a heat scale from `min` to `max` (1..=255).
fn heat(v: f64, min: f64, max: f64, log: bool) -> u8 {
    let t = if log {
        let (a, b) = (ln(min.max(1e-12)), ln(max.max(1e-12)));
        if b > a { (ln(v.max(1e-12)) - a) / (b - a) } else { 1.0 }
    } else if max > min {
        (v - min) / (max - min)
    } else {
        1.0
    };
    1 + (t.clamp(0.0, 1.0) * 254.0).round() as u8
}

impl Session {
    /// What the raster analysis measured. Reads the session; the per-pixel means cost one pass
    /// over the image.
    pub fn analysis_report(&self) -> AnalysisReport {
        let a = &self.analysis;
        let image = &self.image;
        let (w, h) = (image.width(), image.height());
        let (source_width, source_height) = self.reduction.map_or((w, h), |r| (r.width, r.height));
        let noise_report = self.noise_report();
        let pts = &self.edges.points;
        // (Measured points only: the others carry 0, which reads as sharp.)
        let mut blur: Vec<f64> = pts
            .sigma_b
            .iter()
            .zip(&pts.blur_raw)
            .filter(|(s, raw)| !raw.is_nan() && s.is_finite())
            .map(|(&s, _)| f64::from(s))
            .collect();
        let blur_measured = blur.len() as f64 / pts.len().max(1) as f64;
        let mut strength: Vec<f64> = pts.strength.iter().map(|&s| f64::from(s)).collect();
        let flagged = |f: u8| pts.flags.iter().filter(|&&g| g & f != 0).count() as u32;
        let s = &self.edges.stats;
        let edges = EdgeReport {
            channels: s.channels,
            candidates: s.candidates,
            points: pts.len() as u32,
            chains: self.edges.chains.len() as u32,
            threshold_scale: s.threshold_scale,
            raised_tiles: s.raised_tiles,
            manual_factor: f64::from(f32::from_bits(self.key.raster.edge_threshold)),
            local_thresholds: self.key.raster.local_thresholds,
            t_low: s.t_low,
            t_high: s.t_high,
            stroke_flanks: flagged(FLAG_STROKE),
            crowded: flagged(FLAG_CROWDED),
            fallback: flagged(FLAG_FALLBACK),
            strength: spread(&mut strength),
            ridge_points: self.edges.ridges.len() as u32,
            ridges: self.edges.ridges.chains.len() as u32,
            blobs: self.detections.arena.count(Kind::Blob),
            stroke_width: spread(
                &mut self
                    .edges
                    .ridges
                    .width
                    .iter()
                    .map(|&w| f64::from(w))
                    .filter(|w| w.is_finite())
                    .collect::<Vec<_>>(),
            ),
            spot_radius: spread(
                &mut self
                    .detections
                    .arena
                    .guides
                    .iter()
                    .filter_map(|g| match g.geometry {
                        Geometry::Blob { r, .. } if g.kind == Kind::Blob => Some(r),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
            ),
            skipped: s.skipped,
        };
        let (bw, bh, kappa) = self.busy.tiles();
        let busy = BusyReport {
            tile: crate::edges::busy::TILE,
            tiles: bw * bh,
            busy_tiles: kappa.iter().filter(|&&k| k > 0.0).count() as u32,
            max: kappa.iter().fold(0.0f64, |m, &k| m.max(f64::from(k))),
            used: crate::options::Experimental::default().busy,
        };
        let cleanup = self.cleanup_report();
        AnalysisReport {
            source_width,
            source_height,
            width: w,
            height: h,
            pixel_cap: self.key.raster.pixel_cap as f64,
            jpeg: a.info.jpeg,
            jpeg_score: a.info.jpeg_score,
            jpeg_significance: if a.info.jpeg_significance.is_finite() {
                a.info.jpeg_significance
            } else {
                1e9
            },
            jpeg_score_threshold: JPEG_SCORE,
            jpeg_significance_threshold: JPEG_SIGNIFICANCE,
            pixel_art: self.pixel_art().map(|p| p.report(self.pixel_cells())),
            small: a.info.small,
            transparent: a.info.transparent,
            sigma0: a.sigma0,
            noise: noise_report,
            blur: spread(&mut blur),
            blur_measured,
            edges,
            busy,
            cleanup,
            shapes: self.shape_counts(),
            features: self.image_features(),
            colorfulness: crate::raster::colorfulness::colorfulness(image),
            timings: self.timings.iter().map(|&(k, ms)| Timing { stage: k.to_owned(), ms }).collect(),
        }
    }

    fn noise_report(&self) -> NoiseReport {
        let noise = &self.analysis.noise;
        let image = &self.image;
        let (w, h) = (image.width(), image.height());
        let codes = |v: f64| v * 255.0;
        // Mean noise per channel over the pixels: the level function at each code, by table.
        let tables: Vec<[f64; 256]> =
            noise.channels.iter().map(|f| std::array::from_fn(|c| f.model(c as f64 / 255.0))).collect();
        let mut sums = [0.0f64; 3];
        let mut alpha_sum = 0.0;
        let px = image.data().as_chunks::<4>().0;
        for y in 0..h {
            for x in 0..w {
                let p = px[(y * w + x) as usize];
                let k = noise.factor(f64::from(x) + 0.5, f64::from(y) + 0.5);
                for c in 0..3 {
                    sums[c] += (tables[c][p[c] as usize] * k).max(noise.channels[c].floor);
                }
                if let Some(f) = &noise.alpha {
                    alpha_sum += f.sigma(f64::from(p[3]) / 255.0, k);
                }
            }
        }
        let n = f64::from(w) * f64::from(h);
        let channels = noise
            .channels
            .iter()
            .zip(sums)
            .map(|(f, sum)| {
                let known: Vec<(f64, f64)> = f
                    .centers
                    .iter()
                    .zip(&f.sigmas)
                    .filter(|(c, _)| !c.is_nan())
                    .map(|(&c, &s)| (c, s))
                    .collect();
                NoiseChannel {
                    levels: known.iter().map(|k| codes(k.0)).collect(),
                    sigmas: known.iter().map(|k| codes(k.1)).collect(),
                    mean: codes(sum / n),
                }
            })
            .collect();
        let (tw, th, factors) = noise.tile_factors();
        let mut factor_values: Vec<f64> = factors.iter().map(|&f| f64::from(f)).collect();
        let unit = Spread { min: 1.0, median: 1.0, p90: 1.0, max: 1.0 };
        NoiseReport {
            channels,
            floor: codes(noise.channels[0].floor),
            alpha: noise.alpha.as_ref().map(|_| codes(alpha_sum / n)),
            factor: spread(&mut factor_values).unwrap_or(unit),
            factor_tile: NOISE_TILE,
            factor_tiles: tw * th,
            scale: f64::from(f32::from_bits(self.key.raster.noise_scale)),
        }
    }

    /// The base shapes of stage D, each with its index in the session's arena when the filter
    /// kept it, then the junctions (placed after the filter). Blobs are left out.
    fn shape_guides(&self) -> Vec<(&RasterGuide, Option<usize>)> {
        let kept = &self.detections.arena.guides;
        let same = |a: &RasterGuide, b: &RasterGuide| {
            a.kind == b.kind
                && a.key.0.to_bits() == b.key.0.to_bits()
                && a.key.1.to_bits() == b.key.1.to_bits()
                && a.significance.to_bits() == b.significance.to_bits()
        };
        // The filter keeps the order: walk both lists together.
        let mut out = Vec::new();
        let mut k = 0;
        for g in self.raw_detections.arena.guides.iter().filter(|g| g.kind != Kind::Blob) {
            while k < kept.len() && kept[k].kind == Kind::Blob {
                k += 1;
            }
            if k < kept.len() && same(&kept[k], g) {
                out.push((g, Some(k)));
                k += 1;
            } else {
                out.push((g, None));
            }
        }
        out.extend(
            kept.iter().enumerate().filter(|(_, g)| g.kind == Kind::Junction).map(|(i, g)| (g, Some(i))),
        );
        out
    }

    /// What the image is made of (information for the pre-processing summary: no setting
    /// reads it).
    pub fn image_features(&self) -> ImageFeatures {
        let sources = &self.quantized.info.sources;
        let total: u64 = sources.iter().map(|c| u64::from(c.pixels)).sum();
        let colors =
            sources.iter().filter(|c| f64::from(c.pixels) >= COLOR_SHARE * total as f64).count() as u32;
        let status = self.boundary_status();
        let soft = status.iter().filter(|s| !s.2).count() as f64 / status.len().max(1) as f64;
        let (bw, bh, kappa) = self.busy.tiles();
        let busy = kappa.iter().filter(|&&k| k > 0.0).count() as f64 / f64::from((bw * bh).max(1));
        let mp = f64::from(self.image.width()) * f64::from(self.image.height()) / 1e6;
        ImageFeatures { colors, soft, busy, strokes: self.edges.ridges.chains.len() as f64 / mp.max(1e-6) }
    }

    fn shape_counts(&self) -> Vec<ShapeCount> {
        let kinds =
            [GuideKind::Segment, GuideKind::Arc, GuideKind::Circle, GuideKind::Ellipse, GuideKind::Junction];
        let mut counts: Vec<ShapeCount> =
            kinds.iter().map(|&kind| ShapeCount { kind, detected: 0, kept: 0, followed: 0 }).collect();
        let followed = self.followed.borrow();
        for (g, index) in self.shape_guides() {
            let kind = dto_kind(g.kind);
            let Some(c) = counts.iter_mut().find(|c| c.kind == kind) else { continue };
            c.detected += 1;
            if let Some(i) = index {
                c.kept += 1;
                if followed.binary_search(&i).is_ok() {
                    c.followed += 1;
                }
            }
        }
        counts
    }

    /// The base shapes of stage D for the overlay (docs/UI.md, step 1): kept ones (followed or
    /// not by the last tracing) and those the filter left out, most significant first, at most
    /// [`MAX_SHAPES`]. Blobs are left to the thin strokes and spots.
    pub fn base_shapes(&self) -> ShapeList {
        let followed = self.followed.borrow();
        let mut all = self.shape_guides();
        let total = all.len();
        all.sort_by(|a, b| b.0.significance.total_cmp(&a.0.significance));
        all.truncate(MAX_SHAPES);
        let shapes = all
            .into_iter()
            .map(|(g, index)| {
                let status = match index {
                    Some(i) if followed.binary_search(&i).is_ok() => ShapeStatus::Followed,
                    Some(_) => ShapeStatus::Kept,
                    None => ShapeStatus::Dropped,
                };
                BaseShape {
                    kind: dto_kind(g.kind),
                    x: g.key.0 as f32,
                    y: g.key.1 as f32,
                    significance: g.significance as f32,
                    status,
                    size: shape_size(g) as f32,
                    d: path(g),
                }
            })
            .collect::<Vec<_>>();
        ShapeList {
            image_width: self.image.width(),
            image_height: self.image.height(),
            omitted: (total - shapes.len()) as u32,
            shapes,
        }
    }

    /// The map of the similar-color zones of the cleaned image (an inspection filter: the
    /// vectorization does not read it).
    /// The image the zones read with `settings`.
    fn zone_input(&self, settings: &ZoneSettings) -> RgbaImage {
        let base = match settings.image {
            crate::options::InputImage::Preprocessed => self.prepared(),
            crate::options::InputImage::Original => &self.image,
        };
        if settings.blur > 0.0 {
            crate::raster::gauss::blur_image(base, f64::from(settings.blur))
        } else {
            base.clone()
        }
    }

    /// The image the edge detection read (docs/UI.md §3.2): the prepared image, blurred as its
    /// input settings say.
    pub fn edge_input(&self) -> RgbaImage {
        let r = &self.key.raster;
        let base = self.prepared();
        let blur = f32::from_bits(r.edge_blur);
        if blur > 0.0 { crate::raster::gauss::blur_image(base, f64::from(blur)) } else { base.clone() }
    }

    /// The edge chains, their relevance cues and the size of the image they are in (the
    /// measurements of research 13, `openvectorizer relevance`).
    pub fn relevance_inputs(&self) -> (&crate::edges::Edges, &crate::relevance::cues::Cues, (u32, u32)) {
        (&self.edges, &self.cues, (self.image.width(), self.image.height()))
    }

    /// The guides of the Guide detection step with their relevance (docs/UI.md §3.2): edge
    /// chains, base shapes (no junctions), thin strokes and spots; for pixel art, its grid.
    pub fn guide_set(&self) -> crate::relevance::GuideSet {
        if let Some(p) = self.pixel_art() {
            let (w, h) = self.source_size();
            return crate::relevance::grid_set(p, self.pixel_cells(), w, h);
        }
        let mut shapes: Vec<(&RasterGuide, bool)> =
            self.shape_guides().into_iter().map(|(g, kept)| (g, kept.is_some())).collect();
        shapes.extend(
            self.raw_detections.arena.guides.iter().filter(|g| g.kind == Kind::Blob).map(|g| (g, true)),
        );
        crate::relevance::guide_set(&self.edges, &self.cues, &shapes, self.image.width(), self.image.height())
    }

    pub fn zone_layer(&self, settings: &ZoneSettings) -> Layer {
        let input = self.zone_input(settings);
        let z = zones(&input, settings);
        let (w, h) = (z.width, z.height);
        let opaque: u32 = z.families.iter().map(|f| f.pixels).sum();
        let legend = z
            .families
            .iter()
            .filter(|f| f.pixels > 0)
            .map(|f| LegendEntry {
                color: f.color,
                hue: f.hue,
                share: f64::from(f.pixels) / f64::from(opaque.max(1)),
                zones: f.zones,
            })
            .collect();
        Layer {
            info: LayerInfo {
                kind: LayerKind::Zones,
                width: w,
                height: h,
                cell: 1,
                image_width: w,
                image_height: h,
                encoding: Encoding::Rgba,
                min: 0.0,
                max: 0.0,
                log: false,
                gain: 1.0,
                counts: vec![z.family_of.len() as u32],
                legend,
                salient: None,
                smooth: None,
            },
            data: z.paint(),
        }
    }

    fn cleanup_report(&self) -> CleanupReport {
        let strength = f32::from_bits(self.key.denoise);
        let sig = &self.signature;
        let empty = CleanupReport {
            strength,
            prepared_strength: self.clean_strength[0],
            automatic_strength: self.clean_strength[1],
            reason: sig.base().1,
            noise_mid: sig.noise_mid,
            noise_far: sig.two_level.far,
            noise_clipped: sig.two_level.clip,
            changed: 0.0,
            mean_change: 0.0,
            max_change: 0.0,
        };
        // The Preparation clean-up (the palette's smoothing is a later step).
        let Some(cleaned) = self.preparation_output() else {
            return empty;
        };
        let (mut changed, mut sum, mut max) = (0u64, 0.0f64, 0.0f64);
        let pairs = self.image.data().as_chunks::<4>().0.iter().zip(cleaned.data().as_chunks::<4>().0);
        for (a, b) in pairs {
            let d = rgb_distance(*a, *b);
            if d > 0.0 {
                changed += 1;
                sum += d;
                max = max.max(d);
            }
        }
        let n = f64::from(self.image.width()) * f64::from(self.image.height());
        CleanupReport {
            changed: changed as f64 / n,
            mean_change: if changed > 0 { sum / changed as f64 } else { 0.0 },
            max_change: max,
            ..empty
        }
    }

    /// The map `kind` of the analysis. [`LayerKind::Blocks`] is measured on the source image,
    /// which the session does not keep: see [`block_layer`] (here, on the analyzed image).
    pub fn layer(&self, kind: LayerKind) -> Layer {
        let image = &self.image;
        let (w, h) = (image.width(), image.height());
        let info = |encoding, width, height, cell| LayerInfo {
            kind,
            width,
            height,
            cell,
            image_width: w,
            image_height: h,
            encoding,
            min: 0.0,
            max: 0.0,
            log: false,
            gain: 1.0,
            counts: Vec::new(),
            legend: Vec::new(),
            salient: None,
            smooth: None,
        };
        match kind {
            LayerKind::Input => {
                Layer { info: info(Encoding::Rgba, w, h, 1), data: self.edge_input().data().to_vec() }
            }
            LayerKind::PixelArt => {
                let (sw, sh) = self.source_size();
                let data = self.pixel_art().map_or_else(Vec::new, |p| p.render(sw, sh).data().to_vec());
                let (gw, gh) = if data.is_empty() { (0, 0) } else { (sw, sh) };
                Layer {
                    info: LayerInfo { image_width: sw, image_height: sh, ..info(Encoding::Rgba, gw, gh, 1) },
                    data,
                }
            }
            LayerKind::Analyzed => Layer { info: info(Encoding::Rgba, w, h, 1), data: image.data().to_vec() },
            LayerKind::Cleaned => Layer {
                info: info(Encoding::Rgba, w, h, 1),
                data: self.preparation_output().unwrap_or(image).data().to_vec(),
            },
            LayerKind::Removed => {
                let data = match self.preparation_output() {
                    Some(c) => removed(image, c),
                    None => {
                        image.data().as_chunks::<4>().0.iter().flat_map(|p| [128, 128, 128, p[3]]).collect()
                    }
                };
                Layer { info: LayerInfo { gain: REMOVED_GAIN, ..info(Encoding::Rgba, w, h, 1) }, data }
            }
            LayerKind::Noise => self.noise_layer(&info(Encoding::Heat, w, h, 1)),
            LayerKind::Blocks => block_layer(image),
            LayerKind::Busy => {
                let (tw, th, kappa) = self.busy.tiles();
                let max = kappa.iter().fold(1.0f64, |m, &k| m.max(f64::from(k)));
                let data: Vec<u8> = kappa
                    .iter()
                    .map(|&k| if k > 0.0 { heat(f64::from(k), 0.0, max, false) } else { 0 })
                    .collect();
                let busy = data.iter().filter(|&&b| b > 0).count() as u32;
                let cell = crate::edges::busy::TILE;
                Layer {
                    info: LayerInfo { max, counts: vec![busy], ..info(Encoding::Heat, tw, th, cell) },
                    data,
                }
            }
            LayerKind::Thresholds => {
                let local = &self.edges.local;
                let (tw, th, tiles) = local.tiles();
                let global = local.global;
                let max = tiles.iter().fold(global, |m, &t| m.max(f64::from(t)));
                let data: Vec<u8> = tiles
                    .iter()
                    .map(|&t| if f64::from(t) > global { heat(f64::from(t), global, max, true) } else { 0 })
                    .collect();
                let raised = data.iter().filter(|&&b| b > 0).count() as u32;
                let cell = crate::edges::thresholds::LOCAL_TILE;
                let i = info(Encoding::Heat, tw, th, cell);
                Layer { info: LayerInfo { min: global, max, log: true, counts: vec![raised], ..i }, data }
            }
            LayerKind::Edges | LayerKind::Blur => self.point_layer(kind, &info(Encoding::Heat, w, h, 1)),
            LayerKind::Status => {
                let mut data = vec![0u8; (w * h) as usize];
                let classes = self.boundary_classes();
                let mut counts = vec![0u32; if classes.iter().any(|c| c.2 > 2) { 4 } else { 2 }];
                // The more precise class shows where points of several classes meet.
                let rank = |c: u8| [0u8, 4, 1, 3, 2][usize::from(c)];
                for (x, y, class) in classes {
                    counts[usize::from(class - 1)] += 1;
                    if let Some(i) = cell_index(x, y, w, h)
                        && rank(class) > rank(data[i])
                    {
                        data[i] = class;
                    }
                }
                Layer { info: LayerInfo { counts, ..info(Encoding::Classes, w, h, 1) }, data }
            }
            LayerKind::Ridges => self.ridge_layer(&info(Encoding::Classes, w, h, 1)),
            LayerKind::Zones => self.zone_layer(&ZoneSettings::default()),
            LayerKind::Salient | LayerKind::Smooth => {
                perception_layer(kind, info(Encoding::Rgba, w, h, 1), self.prepared())
            }
        }
    }

    /// The output of the Preparation's clean-up, when it changed anything: the prepared image.
    fn preparation_output(&self) -> Option<&RgbaImage> {
        self.prepared.as_ref()
    }

    fn ridge_layer(&self, info: &LayerInfo) -> Layer {
        let (w, h) = (info.image_width, info.image_height);
        let mut data = vec![0u8; (w * h) as usize];
        let mut counts = vec![0u32; 2];
        for g in &self.detections.arena.guides {
            if let Geometry::Blob { c, r } = g.geometry {
                counts[1] += 1;
                let steps = ((2.0 * std::f64::consts::PI * r).ceil() as usize).clamp(8, 4096) * 2;
                for k in 0..steps {
                    let t = k as f64 / steps as f64;
                    let (s, co) = crate::num::math::sin_cos(2.0 * std::f64::consts::PI * t);
                    if let Some(i) = cell_index(c.0 + r * co, c.1 + r * s, w, h) {
                        data[i] = 2;
                    }
                }
            }
        }
        let ridges = &self.edges.ridges;
        for (&x, &y) in ridges.x.iter().zip(&ridges.y) {
            counts[0] += 1;
            if let Some(i) = cell_index(x, y, w, h) {
                data[i] = 1;
            }
        }
        Layer { info: LayerInfo { counts, ..info.clone() }, data }
    }

    fn noise_layer(&self, info: &LayerInfo) -> Layer {
        let noise = &self.analysis.noise;
        let image = &self.image;
        let w = image.width();
        let tables: Vec<[f64; 256]> = noise
            .channels
            .iter()
            .map(|f| std::array::from_fn(|c| f.model(c as f64 / 255.0) * 255.0))
            .collect();
        let floors: Vec<f64> = noise.channels.iter().map(|f| f.floor * 255.0).collect();
        let px = image.data().as_chunks::<4>().0;
        let transparent = self.analysis.info.transparent;
        // The noise at each pixel, computed twice (cheap: tables and a bilinear factor) rather
        // than kept: the WASM memory never shrinks. First pass: a histogram for the top of the
        // scale; second: the bytes.
        let at = |i: usize| -> Option<f64> {
            let p = px[i];
            if transparent && p[3] == 0 {
                return None;
            }
            let (x, y) = ((i % w as usize) as f64 + 0.5, (i / w as usize) as f64 + 0.5);
            let k = noise.factor(x, y);
            Some((0..3).map(|c| (tables[c][p[c] as usize] * k).max(floors[c])).sum::<f64>() / 3.0)
        };
        let top = tables.iter().flatten().fold(0.0f64, |m, &v| m.max(v)) * f64::from(FACTOR_RANGE.1);
        let top = top.max(floors.iter().fold(0.0f64, |m, &f| m.max(f))) + 1e-9;
        let mut histogram = vec![0u32; HISTOGRAM_BINS];
        let mut n = 0u64;
        for i in 0..px.len() {
            if let Some(v) = at(i) {
                histogram[((v / top * HISTOGRAM_BINS as f64) as usize).min(HISTOGRAM_BINS - 1)] += 1;
                n += 1;
            }
        }
        let rank = (n as f64 * HEAT_QUANTILE) as u64;
        let (mut seen, mut bin) = (0u64, 0);
        while bin + 1 < HISTOGRAM_BINS && seen + u64::from(histogram[bin]) <= rank {
            seen += u64::from(histogram[bin]);
            bin += 1;
        }
        let max = ((bin + 1) as f64 / HISTOGRAM_BINS as f64 * top).max(floors[0] * 2.0);
        let data: Vec<u8> = (0..px.len()).map(|i| at(i).map_or(0, |v| heat(v, 0.0, max, false))).collect();
        let counts = vec![data.iter().filter(|&&b| b > 0).count() as u32];
        Layer { info: LayerInfo { max, counts, ..info.clone() }, data }
    }

    fn point_layer(&self, kind: LayerKind, info: &LayerInfo) -> Layer {
        let pts = &self.edges.points;
        let (w, h) = (info.image_width, info.image_height);
        let source = if kind == LayerKind::Edges { &pts.strength } else { &pts.sigma_b };
        let values = source.as_slice();
        let (min, max, log) = if kind == LayerKind::Edges {
            let min = values
                .iter()
                .map(|&v| f64::from(v))
                .filter(|v| v.is_finite() && *v > 0.0)
                .fold(f64::INFINITY, f64::min);
            let min = if min.is_finite() { min } else { 1.0 };
            (min, quantile(values, HEAT_QUANTILE).max(min * 2.0), true)
        } else {
            (0.0, quantile(values, HEAT_QUANTILE).max(1.0), false)
        };
        let mut data = vec![0u8; (w * h) as usize];
        let mut count = 0;
        for ((&x, &y), &v) in pts.x.iter().zip(&pts.y).zip(values) {
            let v = f64::from(v);
            if !v.is_finite() {
                continue;
            }
            if let Some(i) = cell_index(x, y, w, h) {
                count += 1;
                data[i] = data[i].max(heat(v, min, max, log));
            }
        }
        Layer { info: LayerInfo { min, max, log, counts: vec![count], ..info.clone() }, data }
    }
}

/// The size of a base shape shown in its description (see [`BaseShape::size`]).
fn shape_size(g: &RasterGuide) -> f64 {
    match &g.geometry {
        Geometry::Segment { a, b } => (crate::num::sq(b.0 - a.0) + crate::num::sq(b.1 - a.1)).sqrt(),
        Geometry::Junction { order, .. } => f64::from(*order),
        Geometry::Circle { circle, .. } => circle.r,
        Geometry::Ellipse { ellipse, .. } => ellipse.a.max(ellipse.b),
        Geometry::Blob { r, .. } => *r,
    }
}

/// Index of the pixel holding the point (x, y) of SVG coordinates.
fn cell_index(x: f64, y: f64, w: u32, h: u32) -> Option<usize> {
    let (fx, fy) = (x.floor(), y.floor());
    (fx >= 0.0 && fy >= 0.0 && fx < f64::from(w) && fy < f64::from(h))
        .then(|| fy as usize * w as usize + fx as usize)
}

fn rgb_distance(a: [u8; 4], b: [u8; 4]) -> f64 {
    let d = |c: usize| f64::from(a[c]) - f64::from(b[c]);
    (d(0) * d(0) + d(1) * d(1) + d(2) * d(2)).sqrt()
}

/// `image − cleaned`, amplified by [`REMOVED_GAIN`] around mid gray.
fn removed(image: &RgbaImage, cleaned: &RgbaImage) -> Vec<u8> {
    let pairs = image.data().as_chunks::<4>().0.iter().zip(cleaned.data().as_chunks::<4>().0);
    pairs
        .flat_map(|(a, b)| {
            let c = |k: usize| {
                (128.0 + REMOVED_GAIN * (f64::from(a[k]) - f64::from(b[k]))).clamp(0.0, 255.0) as u8
            };
            [c(0), c(1), c(2), a[3]]
        })
        .collect()
}

/// Integer luma (×8), as in the classification.
fn luma(p: [u8; 4]) -> i32 {
    2 * i32::from(p[0]) + 5 * i32::from(p[1]) + i32::from(p[2])
}

/// [`LayerKind::Blocks`] of `image`: for each 8 × 8 block, the mean step across its right and
/// bottom boundaries over the mean step inside it, counting the steps as the classification
/// does (§4.1: small steps whose neighbors along the line are small and not zero). About 1
/// without block structure; byte 0 where too few steps were counted.
pub fn block_layer(image: &RgbaImage) -> Layer {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let px = image.data().as_chunks::<4>().0;
    let b = JPEG_BLOCK as usize;
    let (bw, bh) = (w.div_ceil(b), h.div_ceil(b));
    // Per block: [boundary, inside] × (sum of steps, count).
    let mut acc = vec![[[0u64; 2]; 2]; bw * bh];
    let small = |s: i32| s.abs() <= BLOCK_MAX_STEP;
    // Steps between positions i and i + 1 along a line of `n` values, with `at(i)` the value
    // and `block(i)` the block of position i.
    let mut line = |n: usize, at: &dyn Fn(usize) -> i32, block: &dyn Fn(usize) -> usize| {
        for i in 1..n.saturating_sub(2) {
            let (a, d, c) = (at(i) - at(i - 1), at(i + 1) - at(i), at(i + 2) - at(i + 1));
            if small(a) && small(d) && small(c) && a != 0 && c != 0 {
                let slot = &mut acc[block(i)][usize::from(i % b != b - 1)];
                slot[0] += u64::from(d.unsigned_abs());
                slot[1] += 1;
            }
        }
    };
    for y in 0..h {
        line(w, &|x| luma(px[y * w + x]), &|x| (y / b) * bw + x / b);
    }
    for x in 0..w {
        line(h, &|y| luma(px[y * w + x]), &|y| (y / b) * bw + x / b);
    }
    let max = BLOCK_RATIO_MAX;
    let mut count = 0;
    let data: Vec<u8> = acc
        .iter()
        .map(|[on, off]| {
            if on[1] < u64::from(BLOCK_MIN_STEPS[0]) || off[1] < u64::from(BLOCK_MIN_STEPS[1]) || off[0] == 0
            {
                return 0;
            }
            count += 1;
            let ratio = (on[0] as f64 / on[1] as f64) / (off[0] as f64 / off[1] as f64);
            heat(ratio, 1.0, max, false)
        })
        .collect();
    Layer {
        info: LayerInfo {
            kind: LayerKind::Blocks,
            width: bw as u32,
            height: bh as u32,
            cell: JPEG_BLOCK,
            image_width: w as u32,
            image_height: h as u32,
            encoding: Encoding::Heat,
            min: 1.0,
            max,
            log: false,
            gain: 1.0,
            counts: vec![count],
            legend: Vec::new(),
            salient: None,
            smooth: None,
        },
        data,
    }
}

/// \[taste] Colors of the perception maps: the texture elements, the flat smooth areas, and the
/// shallow and steep ends of the gradient scale (sRGB).
const TEXTURE_COLOR: [u8; 3] = [232, 232, 232];
const FLAT_COLOR: [u8; 3] = [200, 200, 190];
const SHALLOW_COLOR: [u8; 3] = [120, 220, 230];
const STEEP_COLOR: [u8; 3] = [60, 40, 200];

/// The maps of the salient zones and the smooth areas of `image`, described by `info`.
fn perception_layer(kind: LayerKind, info: LayerInfo, image: &RgbaImage) -> Layer {
    if kind == LayerKind::Salient {
        let (data, legend, report) = salient_map(image);
        Layer { info: LayerInfo { legend, salient: Some(report), ..info }, data }
    } else {
        let (data, report) = smooth_map(image);
        Layer { info: LayerInfo { min: 0.0, max: SLOPE_TOP, smooth: Some(report), ..info }, data }
    }
}

/// The background of a perception map: the image's lightness in a compressed dim gray (RGBA).
fn dim_gray(lab: &LabImage) -> Vec<[u8; 4]> {
    lab.px
        .iter()
        .map(|c| {
            let g = (c[0].clamp(0.0, 100.0) * 1.2 + 40.0) as u8;
            [g, g, g, 255]
        })
        .collect()
}

/// The map, legend and report of the salient zones of `image`: the zones grouped into hue
/// families (leader clustering, the zones by decreasing contrast, within the similar-color zones'
/// hue tolerance; the neutral ones together).
fn salient_map(image: &RgbaImage) -> (Vec<u8>, Vec<LegendEntry>, SalientReport) {
    let lab = LabImage::of(image);
    let n = (lab.width * lab.height).max(1) as f64;
    let mut zones = salient_zones(&lab);
    let textures = zones.iter().filter(|z| z.texture).count() as u32;
    let mut out = dim_gray(&lab);
    for z in zones.iter().filter(|z| z.texture) {
        for &i in &z.pixels {
            out[i] = [TEXTURE_COLOR[0], TEXTURE_COLOR[1], TEXTURE_COLOR[2], 255];
        }
    }
    zones.retain(|z| !z.texture);
    zones.sort_by(|a, b| b.contrast().total_cmp(&a.contrast()).then(a.pixels[0].cmp(&b.pixels[0])));
    // (Leader hue, pixels, zones) per family; the neutral one has no hue.
    let mut families: Vec<(Option<f64>, usize, u32)> = Vec::new();
    for z in &zones {
        let hue = z.hue();
        let f = families.iter().position(|(h, _, _)| match (h, hue) {
            (None, None) => true,
            (Some(a), Some(b)) => hue_distance(*a, b) <= f64::from(HUE_TOLERANCE),
            _ => false,
        });
        let f = f.unwrap_or_else(|| {
            families.push((hue, 0, 0));
            families.len() - 1
        });
        families[f].1 += z.pixels.len();
        families[f].2 += 1;
        let c = family_color(families[f].0);
        for &i in &z.pixels {
            out[i] = [c[0], c[1], c[2], 255];
        }
    }
    let legend = families
        .iter()
        .map(|&(hue, pixels, zones)| LegendEntry {
            color: family_color(hue),
            hue,
            share: pixels as f64 / n,
            zones,
        })
        .collect();
    let covered: usize = zones.iter().map(|z| z.pixels.len()).sum();
    let mut contrast: Vec<f64> = zones.iter().map(Salient::contrast).collect();
    let report = SalientReport {
        zones: zones.len() as u32,
        textures,
        share: covered as f64 / n,
        contrast: spread(&mut contrast),
    };
    (out.concat(), legend, report)
}

/// The map and report of the smooth areas of `image`.
fn smooth_map(image: &RgbaImage) -> (Vec<u8>, SmoothReport) {
    let lab = LabImage::of(image);
    let n = (lab.width * lab.height).max(1) as f64;
    let areas = smooth_areas(&lab);
    let mut out = dim_gray(&lab);
    let (mut slope, mut span) = (Vec::new(), Vec::new());
    let (mut gradient_px, mut flat_px, mut flat) = (0usize, 0usize, 0u32);
    for a in &areas {
        let c = if a.gradient() {
            slope.push(a.slope);
            span.push(a.span);
            gradient_px += a.pixels.len();
            let t = (a.slope / SLOPE_TOP).clamp(0.0, 1.0);
            [0, 1, 2].map(|k| {
                (f64::from(SHALLOW_COLOR[k]) * (1.0 - t) + f64::from(STEEP_COLOR[k]) * t).round() as u8
            })
        } else {
            flat += 1;
            flat_px += a.pixels.len();
            FLAT_COLOR
        };
        for &i in &a.pixels {
            out[i] = [c[0], c[1], c[2], 255];
        }
    }
    let report = SmoothReport {
        gradients: slope.len() as u32,
        flat,
        gradient_share: gradient_px as f64 / n,
        flat_share: flat_px as f64 / n,
        slope: spread(&mut slope),
        span: spread(&mut span),
    };
    (out.concat(), report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Options;

    /// A 96 × 64 image: a dark disc on a light gradient, with a little deterministic noise.
    fn scene() -> RgbaImage {
        let (w, h) = (96u32, 64u32);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        let mut seed = 12345u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let n = ((seed >> 16) % 7) as i32 - 3;
                let (dx, dy) = (f64::from(x) - 40.0, f64::from(y) - 30.0);
                let inside = dx * dx + dy * dy < 300.0;
                let base = if inside { 40 } else { 150 + (x as i32) };
                let v = (base + n).clamp(0, 255) as u8;
                data.extend_from_slice(&[v, v / 2 + 60, 255 - v, 255]);
            }
        }
        RgbaImage::new(w, h, data).expect("valid buffer")
    }

    #[test]
    fn the_report_describes_the_session() {
        let image = scene();
        let session = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
        let r = session.analysis_report();
        assert_eq!((r.width, r.height, r.source_width, r.source_height), (96, 64, 96, 64));
        assert!(r.small && !r.transparent && !r.jpeg);
        assert_eq!(r.noise.channels.len(), 3);
        assert!(r.noise.channels.iter().all(|c| c.mean >= r.noise.floor && c.levels.len() == c.sigmas.len()));
        assert!(r.edges.points > 0 && r.blur.is_some() && r.blur_measured > 0.0);
        // Noise of ±3 codes, not compressed: the palette smooths it, the Preparation does not.
        assert!(r.cleanup.strength > 0.0 && r.cleanup.prepared_strength == 0.0 && r.cleanup.changed == 0.0);
        assert!(r.timings.iter().any(|t| t.stage == "edges"));
    }

    #[test]
    fn every_layer_fits_its_grid_and_inspection_changes_nothing() {
        let image = scene();
        let options = Options::default();
        let session = Session::new(&image, &options, &mut || 0.0).expect("session");
        let before = session.trace(&options, false, &mut || 0.0).expect("trace").0.svg;
        for kind in [
            LayerKind::Analyzed,
            LayerKind::Cleaned,
            LayerKind::Removed,
            LayerKind::Noise,
            LayerKind::Blocks,
            LayerKind::Busy,
            LayerKind::Thresholds,
            LayerKind::Edges,
            LayerKind::Blur,
            LayerKind::Status,
            LayerKind::Ridges,
            LayerKind::Salient,
            LayerKind::Smooth,
        ] {
            let l = session.layer(kind);
            let bytes = if l.info.encoding == Encoding::Rgba { 4 } else { 1 };
            assert_eq!(l.data.len(), (l.info.width * l.info.height * bytes) as usize, "{kind:?}");
            assert!(l.info.width * l.info.cell >= l.info.image_width || l.info.width == 0, "{kind:?}");
        }
        let edges = session.layer(LayerKind::Edges);
        assert!(edges.data.iter().any(|&b| b > 0));
        let status = session.layer(LayerKind::Status);
        assert!(status.info.counts[0] > 0, "the disc's outline is a real edge");
        // The disc is wider than the largest surround window (a quarter of the 64 px side): a
        // region, not a zone that pops out. The gradient outside it is smooth.
        let salient = session.layer(LayerKind::Salient).info.salient.expect("a salient report");
        assert_eq!((salient.zones, salient.share), (0, 0.0));
        let smooth = session.layer(LayerKind::Smooth).info.smooth.expect("a smooth report");
        assert!(smooth.gradients >= 1 && smooth.gradient_share > 0.3, "{smooth:?}");
        assert_eq!(session.trace(&options, false, &mut || 0.0).expect("trace").0.svg, before);
    }

    #[test]
    fn block_steps_show_on_a_block_grid() {
        // A ramp of 1 code per pixel inside each 8 × 8 block, and of 5 codes across its edges.
        let (w, h) = (64u32, 64u32);
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = (60 + 12 * (x / 8) + x % 8 + 12 * (y / 8) + y % 8) as u8;
                data.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let layer = block_layer(&RgbaImage::new(w, h, data).expect("valid buffer"));
        assert_eq!((layer.info.width, layer.info.height), (8, 8));
        assert!(layer.info.counts[0] > 0);
        assert!(layer.data.iter().filter(|&&b| b > 0).all(|&b| b > 128), "{:?}", layer.data);
    }
}
