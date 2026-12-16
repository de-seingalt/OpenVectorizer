use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use crate::Error;
use crate::guide::GuideKey;
use crate::num::math::{exp, ln, pow};
use crate::palette::PaletteEdit;

/// \[budget] Largest number of pixels analyzed (docs/ALGORITHM.md §12.5): above, the image is
/// reduced. The largest cap whose peak memory is not far beyond 1 GB on an 11.7 MP photo (1.8 GB
/// native at 4 Mi px, 3.1 GB at 8 Mi px; docs/research/08-detail-slider.md §8.4).
pub const PIXEL_CAP: u64 = 4 << 20;

/// \[budget] HQ off: on images analyzed above this many pixels, the costly stages of the former
/// Fast mode are dropped (free ellipses, symmetries, repeats, erf localization; §12.5): no
/// measurable quality on the benchmark (docs/research/08-detail-slider.md §6).
pub const BUDGET_PIXELS: u64 = 1 << 20;

/// The settings that the Detail slider drives at one position (docs/ALGORITHM.md §20,
/// docs/research/08-detail-slider.md §4 and §8). `k0`, `merge` and `tolerance` are the former
/// single Detail measured apart, in its units: the initial number of colors of the palette, the
/// merging of close colors and the tracing tolerance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Driven {
    pub k0: f32,
    pub merge: f32,
    pub tolerance: f32,
    pub min_area_px: f32,
    pub denoise: f32,
    pub scale: f32,
    pub smoothness: f32,
    pub geometry: f32,
}

const fn anchor(
    at: f32,
    [merge, min_area_px, k0, tolerance]: [f32; 4],
    [denoise, scale, smoothness]: [f32; 3],
) -> (f32, Driven) {
    (at, Driven { k0, merge, tolerance, min_area_px, denoise, scale, smoothness, geometry: 0.25 })
}

/// \[calibration] The anchors of the Detail slider: position, then (merge, minimum area, k0,
/// tolerance) and (clean-up, scale, smoothness); geometry 0.25 everywhere. Measured on the
/// benchmark as the fidelity/size front (docs/research/08-detail-slider.md §4, §8.3); A6′ at 60 %
/// is the default.
const SLIDER: [(f32, Driven); 10] = [
    anchor(0.0, [-1.0, 48.0, 0.0, 0.2], [1.0, 0.75, 0.25]),
    anchor(0.1, [-0.5, 32.0, 0.0, 0.2], [1.0, 0.75, 0.25]),
    anchor(0.2, [0.0, 24.0, 0.0, 0.2], [1.0, 0.75, 0.25]),
    anchor(0.3, [0.4, 16.0, 0.2, 0.2], [1.0, 0.75, 0.25]),
    anchor(0.4, [0.8, 12.0, 0.2, 0.4], [1.0, 0.75, 0.25]),
    anchor(0.5, [1.25, 6.0, 0.2, 0.4], [1.0, 0.5, 0.25]),
    anchor(0.6, [1.25, 4.5, 0.2, 0.4], [0.7, 0.3, 0.25]),
    anchor(0.7, [1.25, 3.0, 0.4, 0.6], [0.7, 0.3, 0.25]),
    anchor(0.8, [1.25, 2.0, 0.4, 1.0], [0.7, 0.15, 0.1]),
    anchor(1.0, [1.25, 1.0, 1.0, 1.25], [0.5, 0.15, 0.1]),
];

impl Driven {
    /// The settings at `detail` (0..=1): linear between the anchors, geometric for the minimum
    /// area (each step removes about the same share of the small shapes).
    pub fn at(detail: f32) -> Driven {
        let d = detail.clamp(0.0, 1.0);
        let i = SLIDER.iter().rposition(|(p, _)| *p <= d).unwrap_or(0).min(SLIDER.len() - 2);
        let ((pa, a), (pb, b)) = (SLIDER[i], SLIDER[i + 1]);
        let t = (d - pa) / (pb - pa);
        if t <= 0.0 {
            return a;
        }
        if t >= 1.0 {
            return b;
        }
        let lerp = |x: f32, y: f32| x + (y - x) * t;
        Driven {
            k0: lerp(a.k0, b.k0),
            merge: lerp(a.merge, b.merge),
            tolerance: lerp(a.tolerance, b.tolerance),
            min_area_px: {
                let (la, lb) = (ln(f64::from(a.min_area_px)), ln(f64::from(b.min_area_px)));
                exp(la + (lb - la) * f64::from(t)) as f32
            },
            denoise: lerp(a.denoise, b.denoise),
            scale: lerp(a.scale, b.scale),
            smoothness: lerp(a.smoothness, b.smoothness),
            geometry: lerp(a.geometry, b.geometry),
        }
    }
}

/// How color regions are layered in the SVG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Stacking {
    /// Shapes are piled on top of each other (smaller file, easy to edit).
    #[default]
    Stacked,
    /// Each region has holes cut for the shapes above it (no overlap).
    Cutout,
}

/// How corners are decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CornerMode {
    /// Sharp when the traced boundary reaches the theoretical apex (small gap) and the turn
    /// exceeds the angle set by `smoothness`.
    #[default]
    Automatic,
    /// Every corner candidate is sharp.
    Sharp,
    /// Every corner is rounded.
    Round,
}

/// A manual change to one corner, found again at each tracing by its apex position.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CornerEdit {
    /// Apex of the corner (image px). The edit applies to the nearest corner within
    /// [`CORNER_EDIT_REACH`] px, and is ignored when there is none.
    pub x: f32,
    pub y: f32,
    pub sharp: bool,
    /// Radius in px of a rounded corner (clamped to what fits); `None` = the global setting.
    pub radius: Option<f32>,
}

/// \[taste] How far (px) an edit looks for its corner.
pub const CORNER_EDIT_REACH: f32 = 1.5;
/// \[budget] Upper bound on the number of corner edits (keeps matching cheap).
const MAX_CORNER_EDITS: usize = 20_000;

/// Corner settings (the "Corners" tool).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Corners {
    pub mode: CornerMode,
    /// When set, exactly this many corners are sharp: those closest to their apex.
    pub sharp_count: Option<u32>,
    /// Radius of rounded corners: −1 = sharp, 0 = best fit, 1 = largest radius.
    pub radius: f32,
    /// Per-corner changes, applied over the global setting.
    pub edits: Vec<CornerEdit>,
}

impl Default for Corners {
    fn default() -> Self {
        Self { mode: CornerMode::Automatic, sharp_count: None, radius: 0.0, edits: Vec::new() }
    }
}

/// The kinds of base shapes (stage D, docs/ALGORITHM.md §6) the pipeline may use as guides.
#[allow(clippy::struct_excessive_bools)] // one switch per kind of shape
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ShapeKinds {
    pub segment: bool,
    pub arc: bool,
    pub circle: bool,
    pub ellipse: bool,
    pub junction: bool,
}

impl Default for ShapeKinds {
    fn default() -> Self {
        Self { segment: true, arc: true, circle: true, ellipse: true, junction: true }
    }
}

/// Base shapes measured on the raster (stage D): lines, arcs, circles, ellipses and junctions, the guides that the tracing snaps to when they fit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BaseShapes {
    /// Off: the detectors of lines and conics do not run and no junction is placed;
    /// the tracing follows only the patterns it finds on the boundaries.
    pub enabled: bool,
    /// Smallest significance (−log₁₀ NFA, 0..=[`MAX_MIN_SIGNIFICANCE`]) of a shape kept as a
    /// guide; 0 keeps every meaningful one. Junctions carry no NFA and are not filtered by it.
    pub min_significance: f32,
    /// Kinds kept as guides.
    pub kinds: ShapeKinds,
}

impl Default for BaseShapes {
    fn default() -> Self {
        Self { enabled: true, min_significance: 0.0, kinds: ShapeKinds::default() }
    }
}

/// \[taste] Highest minimum significance offered for the base shapes (−log₁₀ NFA).
pub const MAX_MIN_SIGNIFICANCE: f32 = 50.0;
/// \[taste] Range of the manual factors on the measured noise and on the edge thresholds.
pub const FACTOR_RANGE: (f32, f32) = (0.25, 4.0);

/// A pixel-art grid set by hand (docs/UI.md, Pre-processing): cells of `cell_width` ×
/// `cell_height` px (not necessarily whole numbers), one of whose corners is at
/// (`offset_x`, `offset_y`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GridSpec {
    pub cell_width: f32,
    pub cell_height: f32,
    pub offset_x: f32,
    pub offset_y: f32,
}

/// \[taste] Smallest and largest cell of a pixel-art grid (px).
pub const GRID_CELL_RANGE: (f32, f32) = (2.0, 256.0);
/// \[taste] Largest tolerance of the merging of near-identical pixel-art colors (Oklab ΔE × 100).
pub const MAX_PIXEL_MERGE: f32 = 30.0;

/// \[taste] Pixel art on automatic: an image whose longest side is at most this (px) is pixel
/// art even without a grid, one cell per pixel (icons, sprites, favicons).
pub const AUTO_PIXEL_SIDE: u32 = 64;
/// \[taste] Pixel art on automatic, without a grid: a small image is pixel art only with at most
/// this many distinct opaque colors (a small antialiased icon has hundreds: measured on the
/// benchmark, docs/research/08-detail-slider.md §8.5).
pub const AUTO_PIXEL_COLORS: usize = 64;
/// \[taste] Pixel art without a grid: most cells on the longest side (a larger image is reduced
/// first: its cells grow).
pub const DEFAULT_MAX_CELLS: u32 = 256;
/// \[budget] Range of [`Preprocessing::max_cells`].
pub const MAX_CELLS_RANGE: (u32, u32) = (16, 1024);
/// \[taste] Pixel art: Detail scales the automatic merging tolerance of the cell colors by
/// 2^(this × (default Detail − Detail)): ×2.8 at 0, ×0.5 at 1, unchanged at the default.
pub const PIXEL_MERGE_SLOPE: f32 = 2.5;
/// \[taste] Pixel art: automatic Rounding at Detail 0, falling linearly to 0 at the default.
pub const ROUNDING_AT_ZERO: f32 = 0.5;
/// \[definition] The default position of the Detail slider.
pub const DEFAULT_DETAIL: f32 = 0.6;

/// Pixel art (docs/ALGORITHM.md §4.1): found automatically, forced or never.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PixelArtMode {
    /// When a grid is found, or the image is small ([`AUTO_PIXEL_SIDE`]) with few colors
    /// ([`AUTO_PIXEL_COLORS`]).
    #[default]
    Auto,
    /// Always: the grid found, else one cell per pixel (up to [`Preprocessing::max_cells`]).
    On,
    /// Never, even with a grid set by hand.
    Off,
}

impl<'de> Deserialize<'de> for PixelArtMode {
    /// Also reads the switch of older settings: `true` (look for a grid) is automatic.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        enum Named {
            Auto,
            On,
            Off,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Switch(bool),
            Named(Named),
        }
        Ok(match Repr::deserialize(d)? {
            Repr::Switch(true) | Repr::Named(Named::Auto) => PixelArtMode::Auto,
            Repr::Named(Named::On) => PixelArtMode::On,
            Repr::Switch(false) | Repr::Named(Named::Off) => PixelArtMode::Off,
        })
    }
}

/// Pre-processing (docs/UI.md §3.1): the analyses that set thresholds and the treatments of the
/// raster before the vectorization reads it. `None` is the engine's automatic choice, and every
/// default is automatic: the inspection report gives the values the engine resolved.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Preprocessing {
    /// Input classification (§4.1): decoded JPEG (higher noise floor, local thresholds,
    /// compression echoes dropped from the edges). `None`: as detected.
    pub jpeg: Option<bool>,
    /// Factor on the measured noise model (§4.3), in [`FACTOR_RANGE`]; `None`: as measured (1).
    pub noise_scale: Option<f32>,
    /// Pixel art (§4.1): automatic, forced or never (off: not even with a grid set by hand).
    pub pixel_art: PixelArtMode,
    /// Pixel art without a grid: most cells on the longest side ([`MAX_CELLS_RANGE`]).
    pub max_cells: u32,
    /// A grid set by hand: the image is pixel art with this grid. `None`: as detected.
    pub pixel_grid: Option<GridSpec>,
    /// Tolerance (Oklab ΔE × 100, 0..=[`MAX_PIXEL_MERGE`]) under which the colors of pixel-art
    /// cells merge into one; `None`: from the spread of the colors inside the cells.
    pub pixel_merge: Option<f32>,
    /// Strength of the Preparation clean-up (0 = off, 1 = strongest), set by hand; `None`:
    /// automatic, from the image's signature and Detail (`raster::cleanup`,
    /// docs/research/14-linear-chain.md §3.4). Pixel art is never cleaned.
    pub clean_strength: Option<f32>,
}

impl Default for Preprocessing {
    fn default() -> Self {
        Self {
            jpeg: None,
            noise_scale: None,
            pixel_art: PixelArtMode::Auto,
            max_cells: DEFAULT_MAX_CELLS,
            pixel_grid: None,
            pixel_merge: None,
            clean_strength: None,
        }
    }
}

impl Preprocessing {
    /// # Errors
    /// Returns [`Error::InvalidOption`] for out-of-range values.
    fn validate(&self) -> Result<(), Error> {
        if !self.pixel_merge.is_none_or(|m| (0.0..=MAX_PIXEL_MERGE).contains(&m)) {
            return Err(Error::InvalidOption(format!(
                "preprocessing.pixelMerge must be in 0..={MAX_PIXEL_MERGE}"
            )));
        }
        if !self.clean_strength.is_none_or(|s| (0.0..=1.0).contains(&s)) {
            return Err(Error::InvalidOption("preprocessing.cleanStrength must be in 0..=1".into()));
        }
        if let Some(g) = self.pixel_grid {
            let cell = GRID_CELL_RANGE.0..=GRID_CELL_RANGE.1;
            let ok = cell.contains(&g.cell_width)
                && cell.contains(&g.cell_height)
                && g.offset_x.is_finite()
                && g.offset_y.is_finite();
            if !ok {
                return Err(Error::InvalidOption(format!("invalid pixel grid {g:?}")));
            }
        }
        let (lo, hi) = MAX_CELLS_RANGE;
        let cells = self.max_cells;
        if !(lo..=hi).contains(&cells) {
            return Err(Error::InvalidOption(format!(
                "preprocessing.maxCells must be in {lo}..={hi}, got {cells}"
            )));
        }
        Ok(())
    }

    /// The factor on the noise model, resolved.
    pub fn noise_factor(&self) -> f32 {
        self.noise_scale.unwrap_or(1.0)
    }
}

/// Which image a script of the guide detection reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum InputImage {
    /// The image as given (reduced to the pixel cap when above it).
    #[default]
    Original,
    /// The output of the pre-processing: the image after the clean-up.
    Preprocessed,
}

/// The treatment of the prepared image before a script of the guide detection reads it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ScriptInput {
    /// Gaussian blur σ (px, 0..=[`MAX_INPUT_BLUR`]); 0: none.
    pub blur: f32,
}

/// \[taste] Strongest blur offered on the input of a script (px).
pub const MAX_INPUT_BLUR: f32 = 4.0;

/// The edge detection (§5): its input and thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EdgeDetection {
    /// The image the edges are found on (the thin strokes, spots and base shapes, which read
    /// the edges, follow it). The noise model of the pre-processing sets the thresholds.
    pub input: ScriptInput,
    /// Factor on the edge thresholds (§5.4), in [`FACTOR_RANGE`]; `None`: as calibrated (1).
    /// Lower finds fainter edges.
    pub threshold: Option<f32>,
    /// Raise the edge thresholds locally from the noise of a JPEG's tiles (P7; JPEG only).
    pub local_thresholds: bool,
}

impl Default for EdgeDetection {
    fn default() -> Self {
        Self { input: ScriptInput::default(), threshold: None, local_thresholds: true }
    }
}

impl EdgeDetection {
    /// The factor on the edge thresholds, resolved.
    pub fn threshold_factor(&self) -> f32 {
        self.threshold.unwrap_or(1.0)
    }
}

/// The guide detection (docs/UI.md §3.2): the scripts that find, on the raster, the guides the
/// vectorization follows. Each script reads its own input and outputs vector objects.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Detection {
    pub edges: EdgeDetection,
    /// Thin strokes (ridges, §5.7) and spots (blobs, §6.5), which the repair of stage F′ reads.
    pub strokes: bool,
    pub shapes: BaseShapes,
}

impl Default for Detection {
    fn default() -> Self {
        Self { edges: EdgeDetection::default(), strokes: true, shapes: BaseShapes::default() }
    }
}

/// User-facing vectorization options. Keep this small: every field is a UI control.
/// Values outside their documented range are rejected by [`Options::validated`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Options {
    /// 0.0 = coarse, 1.0 = maximum detail: drives the settings left on automatic (`None`) by
    /// the table of [`Driven::at`]; a value set by hand always wins.
    pub detail: f32,
    /// 0.0 = keep every corner sharp, 1.0 = round everything. `None`: from Detail.
    pub smoothness: Option<f32>,
    /// Discard shapes smaller than this many pixels (0..=128). A fractional part merges that share
    /// of the shapes of the whole size, those closest in color to their neighbor. `None`: from
    /// Detail.
    pub min_area_px: Option<f32>,
    pub stacking: Stacking,
    /// Maximum number of colors: 0 = automatic, otherwise 2..=64.
    pub max_colors: u32,
    /// Manual regrouping of the colors (palette editor). Ignored when it was made for other
    /// source colors (its key no longer matches).
    pub palette_edit: Option<PaletteEdit>,
    pub corners: Corners,
    /// How strongly geometric patterns are enforced: 0 = plain tracing; higher values accept
    /// larger deviations for tangent arcs between straight parts (fillets, equal radii),
    /// circles, ellipses and symmetries of isolated shapes. `None`: from Detail.
    pub geometry: Option<f32>,
    /// Extra geometric tolerance in proportion to size (0 = none, 1 = 2 % of the size): large
    /// shapes drawn a little imprecisely are still recognized. `None`: from Detail.
    pub scale: Option<f32>,
    /// Guides the user turned off (found again by kind and position).
    #[serde(with = "crate::guide::keys")]
    #[ts(as = "Vec<GuideKey>")]
    pub disabled_guides: Vec<GuideKey>,
    /// Candidate guides the user asked the tracing to follow anyway.
    #[serde(with = "crate::guide::keys")]
    #[ts(as = "Vec<GuideKey>")]
    pub forced_guides: Vec<GuideKey>,
    /// Hide the seams between neighboring shapes (thin lines where anti-aliasing lets the
    /// background show through) with a stroke under the later shape.
    pub fill_gaps: bool,
    /// Clean-up of compression artifacts and noise before the colors are analyzed (0 = off,
    /// 1 = strongest), edges are kept. `None`: from Detail.
    pub denoise: Option<f32>,
    /// Pre-processing: switches and overrides of the raster analysis and treatments.
    pub preprocessing: Preprocessing,
    /// Guide detection: the scripts that find the guides, with their inputs.
    pub detection: Detection,
    /// Pixel art only: rounding of the right angles of the grid's shapes (0 = square, 1 = an
    /// isolated cell becomes a circle).
    /// `None`: from Detail (0 from the default up, [`ROUNDING_AT_ZERO`] at 0).
    pub rounding: Option<f32>,
    /// High quality: every stage on every image. Off: above [`BUDGET_PIXELS`] analyzed pixels, the
    /// costly stages of the former Fast mode are dropped (time).
    pub hq: bool,
    /// Largest number of pixels analyzed; 0 = [`PIXEL_CAP`]. Above, the whole vectorization runs
    /// on the image reduced by area resampling, and the SVG is scaled back to the image's size.
    pub max_pixels: u32,
    /// Voluntary reduction (docs/UI.md §9.3): the side of the analyzed image as a share of the
    /// source's (0 < r ≤ 1). `None`: automatic (the pixel cap). Set, it replaces the default cap
    /// ([`PIXEL_CAP`]: 1 is the full size); an explicit `max_pixels` and the memory safety net
    /// (§14.5) still lower it, and it never goes below [`MIN_PIXEL_CAP`]. Pixel art ignores it.
    pub size_ratio: Option<f32>,
    /// Engine variants under measurement (docs/ALGORITHM.md §16): not a user setting, not sent
    /// to the UI; set by the command-line tools.
    #[serde(skip)]
    #[ts(skip)]
    pub experimental: Experimental,
}

/// Engine variants that are measured against each other before one is adopted. The variants
/// adopted since P5a are the engine itself (docs/ALGORITHM.md §16, P8); what remains is turned off
/// by HQ off on large images (§12.5), by the tests, or still under measurement.
#[allow(clippy::struct_excessive_bools)] // independent switches, each measured on its own
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Experimental {
    /// Free elliptic arcs in the segmentation (§10.1, P5b).
    pub ellipses: bool,
    /// The erf fit among the localizers of the edges (§5).
    pub erf: bool,
    /// Stage I on whole outlines: repeated shapes drawn once (`<use>`), symmetries (§11, P6a).
    pub repeats: bool,
    pub symmetries: bool,
    /// Stage F′: topology repair by the thin strokes and blobs of the raster (§8.2, P6b).
    pub repair: bool,
    /// Geometric primitives cost more where the image is busy (§12.2, M10, P7). Off: the edge
    /// density takes striped logos and small lettering for texture (benchmark ΔE +0.035).
    pub busy: bool,
    /// Only the relevant raster guides (base shapes, spots) go to the repair and the tracing
    /// (`relevance`, docs/UI.md §3.2): measured, not adopted.
    pub relevant_guides: bool,
    /// The edges of a cleaned image read the calibration tables of cleaned images (research 14 §8
    /// item 5); off: those of the images as they are.
    pub cleaned_tables: bool,
    /// The edges of a cleaned image read the noise the clean-up left, predicted from its strength
    /// (research 14 §8 item 6); off (default): the noise before it.
    pub residual_noise: bool,
    /// The parts of Detail measured apart (docs/research/08-detail-slider.md), in the units of the
    /// former single Detail: the initial number of colors of the palette, the merging of close
    /// colors and the tracing tolerance; `None`: from the slider's table ([`Driven`]).
    pub detail_k0: Option<f32>,
    pub detail_merge: Option<f32>,
    pub detail_tolerance: Option<f32>,
    /// The factor of the clean-up's strength in place of Detail's (research 14 §8 item 8): an image
    /// whose base is 0 stays uncleaned; `None`: from Detail.
    pub clean_factor: Option<f32>,
    /// The tracing by relevance class (docs/ALGORITHM.md §9.5, research 13 §6), and its numbers
    /// when set: the minimum relevance of a kept piece, the detail limit as a share of it, the
    /// loosening factor of the simplified boundaries and the area factor of the merge of the small
    /// regions bounded by detail (`None`: [`RELEVANCE_TRACE`]).
    pub relevance_trace: bool,
    pub relevance_min: Option<f32>,
    pub relevance_split: Option<f32>,
    pub relevance_loosen: Option<f32>,
    pub relevance_merge: Option<f32>,
    /// The clean-up's noise rule reads the two-level noise (research 15 §4, §7 item 2) instead of
    /// the noise at mid gray.
    pub two_level_noise: bool,
    /// The noise at mid gray, vetoed where the two-level noise reads none (research 15 §7 item 2).
    pub two_level_veto: bool,
    /// The base strength of an image cleaned for its noise alone grows with its noise at mid
    /// gray up to `FULL_NOISE_CODES` (research 14 §9; off: the single strength).
    pub graded_noise: bool,
    /// Added to the palette's automatic smoothing of an image whose noise the veto rejected (its
    /// antialiasing read as grain; research 15 §7 item 3).
    pub vetoed_smoothing: Option<f32>,
    /// The thin-structure guard of the vector stages (research 15 §7 item 4): a region on a
    /// significant thin stroke is not removed by the minimum area.
    pub stroke_guard: bool,
    /// Under `relevance_trace`, an edge chain along a significant thin stroke is kept out of the
    /// detail class (a hatching cue from the guard; research 15 §7 item 5).
    pub stroke_hatching: bool,
}

/// \[calibration] The values of the tracing by relevance (research 13 §7.2): minimum relevance, detail
/// limit as a share of it, loosening of the simplified class, area factor of the detail merge.
/// Swept on the photographs of the benchmark: the detail class makes the gain (a limit at the
/// minimum itself, no simplified class but the guard's), the loosening only costs error (1: none),
/// the merge is best at 4 × the smallest shape.
pub const RELEVANCE_TRACE: [f32; 4] = [0.35, 1.0, 1.0, 4.0];

impl Default for Experimental {
    fn default() -> Self {
        Self {
            ellipses: true,
            erf: true,
            repeats: true,
            symmetries: true,
            repair: true,
            busy: false,
            relevant_guides: false,
            cleaned_tables: true,
            residual_noise: false,
            detail_k0: None,
            detail_merge: None,
            detail_tolerance: None,
            clean_factor: None,
            relevance_trace: false,
            relevance_min: None,
            relevance_split: None,
            relevance_loosen: None,
            relevance_merge: None,
            two_level_noise: false,
            two_level_veto: false,
            graded_noise: false,
            vetoed_smoothing: None,
            stroke_guard: false,
            stroke_hatching: false,
        }
    }
}

/// \[budget] Range of the parts of Detail measured apart ([`Experimental::detail_k0`]): beyond
/// 0..=1 on both sides, to see whether the scale should extend.
const DETAIL_PART_RANGE: (f32, f32) = (-1.0, 1.5);

impl Experimental {
    /// Set one variant from `name=value` (command-line tools).
    ///
    /// # Errors
    /// Returns a message for an unknown name or value.
    pub fn set(&mut self, spec: &str) -> Result<(), String> {
        let (name, value) = spec.split_once('=').unwrap_or((spec, "true"));
        if let Some((slot, range)) = match name {
            "relevance_min" => Some((&mut self.relevance_min, (0.0, 1.0))),
            "relevance_split" => Some((&mut self.relevance_split, (0.0, 1.0))),
            "relevance_loosen" => Some((&mut self.relevance_loosen, (1.0, 16.0))),
            "relevance_merge" => Some((&mut self.relevance_merge, (0.0, 64.0))),
            "vetoed_smoothing" => Some((&mut self.vetoed_smoothing, (0.0, 1.0))),
            _ => None,
        } {
            let v: f32 = value.parse().map_err(|_| format!("{name}: expected a number, got {value}"))?;
            if !(range.0..=range.1).contains(&v) {
                return Err(format!("{name}: expected {}..={}, got {v}", range.0, range.1));
            }
            *slot = Some(v);
            return Ok(());
        }
        if let Some(slot) = match name {
            "detail_k0" => Some(&mut self.detail_k0),
            "detail_merge" => Some(&mut self.detail_merge),
            "detail_tolerance" => Some(&mut self.detail_tolerance),
            "clean_factor" => Some(&mut self.clean_factor),
            _ => None,
        } {
            let v: f32 = value.parse().map_err(|_| format!("{name}: expected a number, got {value}"))?;
            let (lo, hi) = DETAIL_PART_RANGE;
            if !(lo..=hi).contains(&v) {
                return Err(format!("{name}: expected {lo}..={hi}, got {v}"));
            }
            *slot = Some(v);
            return Ok(());
        }
        let flag = match value {
            "true" | "1" | "on" => true,
            "false" | "0" | "off" => false,
            _ => return Err(format!("{name}: expected true or false, got {value}")),
        };
        match name {
            "ellipses" => self.ellipses = flag,
            "erf" => self.erf = flag,
            "repeats" => self.repeats = flag,
            "symmetries" => self.symmetries = flag,
            "repair" => self.repair = flag,
            "busy" => self.busy = flag,
            "relevant_guides" => self.relevant_guides = flag,
            "cleaned_tables" => self.cleaned_tables = flag,
            "residual_noise" => self.residual_noise = flag,
            "relevance_trace" => self.relevance_trace = flag,
            "two_level_noise" => self.two_level_noise = flag,
            "two_level_veto" => self.two_level_veto = flag,
            "graded_noise" => self.graded_noise = flag,
            "stroke_guard" => self.stroke_guard = flag,
            "stroke_hatching" => self.stroke_hatching = flag,
            _ => return Err(format!("unknown variant {name}")),
        }
        Ok(())
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            detail: DEFAULT_DETAIL,
            smoothness: None,
            min_area_px: None,
            stacking: Stacking::Stacked,
            max_colors: 0,
            palette_edit: None,
            corners: Corners::default(),
            geometry: None,
            scale: None,
            disabled_guides: Vec::new(),
            forced_guides: Vec::new(),
            fill_gaps: true,
            denoise: None,
            preprocessing: Preprocessing::default(),
            detection: Detection::default(),
            rounding: None,
            hq: false,
            max_pixels: 0,
            size_ratio: None,
            experimental: Experimental::default(),
        }
    }
}

/// \[budget] Smallest pixel cap accepted (256 × 256).
pub const MIN_PIXEL_CAP: u32 = 1 << 16;

impl Options {
    /// The cap on the pixels analyzed (§12.5).
    pub fn pixel_cap(&self) -> u64 {
        if self.max_pixels == 0 { PIXEL_CAP } else { u64::from(self.max_pixels) }
    }

    /// The cap on the pixels analyzed for a source of `width` × `height` px: [`Options::pixel_cap`],
    /// or the voluntary reduction [`Options::size_ratio`] (at least [`MIN_PIXEL_CAP`], under an
    /// explicit `max_pixels`).
    pub fn pixel_cap_for(&self, width: u32, height: u32) -> u64 {
        let Some(r) = self.size_ratio else { return self.pixel_cap() };
        let pixels = u64::from(width) * u64::from(height);
        let r = f64::from(r);
        let cap = ((pixels as f64 * r * r).ceil() as u64).max(u64::from(MIN_PIXEL_CAP));
        if self.max_pixels == 0 { cap } else { cap.min(u64::from(self.max_pixels)) }
    }

    /// The settings driven by Detail, with the values set by hand in their place.
    pub fn driven(&self) -> Driven {
        let mut d = Driven::at(self.detail);
        let x = &self.experimental;
        for (slot, set) in [
            (&mut d.k0, x.detail_k0),
            (&mut d.merge, x.detail_merge),
            (&mut d.tolerance, x.detail_tolerance),
            (&mut d.min_area_px, self.min_area_px),
            (&mut d.denoise, self.denoise),
            (&mut d.scale, self.scale),
            (&mut d.smoothness, self.smoothness),
            (&mut d.geometry, self.geometry),
        ] {
            if let Some(v) = set {
                *slot = v;
            }
        }
        d
    }

    /// Detail for the initial number of colors, the merging of colors and the tracing tolerance.
    pub fn detail_parts(&self) -> [f32; 3] {
        let d = self.driven();
        [d.k0, d.merge, d.tolerance]
    }

    /// Pixel art: Rounding, resolved.
    pub fn rounding(&self) -> f32 {
        self.rounding.unwrap_or_else(|| ROUNDING_AT_ZERO * (1.0 - self.detail / DEFAULT_DETAIL).max(0.0))
    }

    /// Pixel art: the factor of Detail on the automatic merging tolerance of the cell colors.
    pub fn pixel_merge_factor(&self) -> f64 {
        pow(2.0, f64::from(PIXEL_MERGE_SLOPE * (DEFAULT_DETAIL - self.detail)))
    }

    /// The tracing by relevance class, resolved (`None`: off).
    pub fn relevance_classes(&self) -> Option<crate::trace::classes::ClassSettings> {
        let x = &self.experimental;
        if !x.relevance_trace {
            return None;
        }
        let [min, split, loosen, merge] = RELEVANCE_TRACE;
        let min = f64::from(x.relevance_min.unwrap_or(min));
        Some(crate::trace::classes::ClassSettings {
            min,
            detail: min * f64::from(x.relevance_split.unwrap_or(split)),
            loosen: f64::from(x.relevance_loosen.unwrap_or(loosen)),
            merge: f64::from(x.relevance_merge.unwrap_or(merge)),
        })
    }

    /// Strength of the clean-up, resolved.
    pub fn denoise_strength(&self) -> f32 {
        self.driven().denoise
    }

    /// Smoothness, resolved.
    pub fn smoothness(&self) -> f32 {
        self.driven().smoothness
    }

    /// Minimum area, resolved.
    pub fn min_area(&self) -> f32 {
        self.driven().min_area_px
    }

    /// Geometry, resolved.
    pub fn geometry(&self) -> f32 {
        self.driven().geometry
    }

    /// Scale, resolved.
    pub fn scale(&self) -> f32 {
        self.driven().scale
    }

    /// The options for an image of `pixels` pixels analyzed: without HQ, the costly stages are
    /// dropped on large images.
    #[must_use]
    pub fn budgeted(&self, pixels: u64) -> Options {
        let mut o = self.clone();
        if !o.hq && pixels > BUDGET_PIXELS {
            let x = &mut o.experimental;
            x.ellipses = false;
            x.repeats = false;
            x.symmetries = false;
            x.erf = false;
        }
        o
    }

    /// # Errors
    /// Returns [`Error::InvalidOption`] for out-of-range values.
    pub fn validated(&self) -> Result<Self, Error> {
        let unit = |name: &str, v: f32| {
            if (0.0..=1.0).contains(&v) {
                Ok(())
            } else {
                Err(Error::InvalidOption(format!("{name} must be in 0..=1, got {v}")))
            }
        };
        unit("detail", self.detail)?;
        for (name, v) in [
            ("smoothness", self.smoothness),
            ("geometry", self.geometry),
            ("scale", self.scale),
            ("denoise", self.denoise),
        ] {
            if let Some(v) = v {
                unit(name, v)?;
            }
        }
        if let Some(r) = self.rounding {
            unit("rounding", r)?;
        }
        let pre = &self.preprocessing;
        let det = &self.detection;
        for (name, v) in [
            ("preprocessing.noiseScale", pre.noise_factor()),
            ("detection.edges.threshold", det.edges.threshold_factor()),
        ] {
            if !(FACTOR_RANGE.0..=FACTOR_RANGE.1).contains(&v) {
                return Err(Error::InvalidOption(format!(
                    "{name} must be in {}..={}, got {v}",
                    FACTOR_RANGE.0, FACTOR_RANGE.1
                )));
            }
        }
        if !(0.0..=MAX_MIN_SIGNIFICANCE).contains(&det.shapes.min_significance) {
            return Err(Error::InvalidOption(format!(
                "detection.shapes.minSignificance must be in 0..={MAX_MIN_SIGNIFICANCE}, got {}",
                det.shapes.min_significance
            )));
        }
        if !(0.0..=MAX_INPUT_BLUR).contains(&det.edges.input.blur) {
            return Err(Error::InvalidOption(format!(
                "detection.edges.input.blur must be in 0..={MAX_INPUT_BLUR}, got {}",
                det.edges.input.blur
            )));
        }
        pre.validate()?;
        if self.max_pixels != 0 && self.max_pixels < MIN_PIXEL_CAP {
            return Err(Error::InvalidOption(format!(
                "maxPixels must be 0 or at least {MIN_PIXEL_CAP}, got {}",
                self.max_pixels
            )));
        }
        if let Some(r) = self.size_ratio
            && !(r > 0.0 && r <= 1.0)
        {
            return Err(Error::InvalidOption(format!("sizeRatio must be in (0, 1], got {r}")));
        }
        if let Some(a) = self.min_area_px
            && !(0.0..=128.0).contains(&a)
        {
            return Err(Error::InvalidOption(format!("minAreaPx must be in 0..=128, got {a}")));
        }
        if self.max_colors == 1 || self.max_colors > 64 {
            return Err(Error::InvalidOption(format!(
                "maxColors must be 0 or 2..=64, got {}",
                self.max_colors
            )));
        }
        if !(-1.0..=1.0).contains(&self.corners.radius) {
            return Err(Error::InvalidOption(format!(
                "corners.radius must be in -1..=1, got {}",
                self.corners.radius
            )));
        }
        if self.corners.edits.len() > MAX_CORNER_EDITS {
            return Err(Error::InvalidOption(format!("at most {MAX_CORNER_EDITS} corner edits")));
        }
        for e in &self.corners.edits {
            let radius_ok = e.radius.is_none_or(|r| r.is_finite() && r >= 0.0);
            if !e.x.is_finite() || !e.y.is_finite() || !radius_ok {
                return Err(Error::InvalidOption(format!("invalid corner edit {e:?}")));
            }
        }
        if let Some(edit) = &self.palette_edit {
            edit.validate()?;
        }
        Ok(self.clone())
    }
}

/// The settings of the single Detail before the slider's table (detail 0.6): for the tests of
/// stage behaviors that were tuned at them.
#[cfg(test)]
pub(crate) fn legacy() -> Options {
    let mut o = Options {
        smoothness: Some(0.4),
        min_area_px: Some(4.0),
        geometry: Some(0.5),
        scale: Some(0.3),
        denoise: Some(0.3),
        ..Options::default()
    };
    o.experimental.detail_k0 = Some(0.6);
    o.experimental.detail_merge = Some(0.6);
    o.experimental.detail_tolerance = Some(0.6);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_anchor_a6() {
        let d = Options::default().driven();
        assert_eq!(d, SLIDER[6].1);
        assert!((d.min_area_px - 4.5).abs() < 1e-6 && (d.denoise - 0.7).abs() < 1e-6);
    }

    #[test]
    fn the_table_is_monotone_and_exact_at_the_anchors() {
        for (p, a) in SLIDER {
            assert_eq!(Driven::at(p), a);
        }
        let mut last = Driven::at(0.0);
        for i in 1..=100 {
            let d = Driven::at(i as f32 / 100.0);
            assert!(d.min_area_px <= last.min_area_px && d.merge >= last.merge && d.k0 >= last.k0);
            assert!(d.tolerance >= last.tolerance && d.denoise <= last.denoise && d.scale <= last.scale);
            last = d;
        }
    }

    #[test]
    fn a_value_set_by_hand_wins_over_the_slider() {
        let o = Options { detail: 0.1, min_area_px: Some(7.0), smoothness: Some(0.9), ..Options::default() };
        let d = o.driven();
        assert!((d.min_area_px - 7.0).abs() < 1e-6 && (d.smoothness - 0.9).abs() < 1e-6);
        assert_eq!(d.merge, Driven::at(0.1).merge);
        let o = Options { detail: 1.0, ..o };
        assert!((o.min_area() - 7.0).abs() < 1e-6);
    }

    #[test]
    fn without_hq_the_costly_stages_are_dropped_on_large_images() {
        let o = Options::default();
        assert_eq!(o.budgeted(BUDGET_PIXELS), o);
        let x = o.budgeted(BUDGET_PIXELS + 1).experimental;
        assert!(!x.ellipses && !x.repeats && !x.symmetries && !x.erf);
        let hq = Options { hq: true, ..o };
        assert_eq!(hq.budgeted(PIXEL_CAP), hq);
    }
}
