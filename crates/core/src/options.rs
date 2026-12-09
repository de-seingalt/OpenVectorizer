use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Error;
use crate::guide::GuideKey;
use crate::palette::PaletteEdit;

/// Trade-off between quality and time (docs/ALGORITHM.md §12.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Quality {
    /// Analysis up to 1 MP; Devernay and partial-area localization; no free ellipses in the
    /// tracing; relations between primitives but no repeats nor symmetries.
    Fast,
    /// Analysis up to 4 MP; every method.
    #[default]
    Balanced,
    /// Analysis up to 8 MP; every method.
    Precise,
}

impl Quality {
    /// Largest number of pixels analyzed in the web version: above, the image is reduced.
    pub const fn web_cap(self) -> u64 {
        match self {
            Quality::Fast => 1 << 20,
            Quality::Balanced => 4 << 20,
            Quality::Precise => 8 << 20,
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

/// Pre-processing (docs/UI.md §3.1): the analyses that set thresholds and the treatments of the
/// raster before the vectorization reads it. `None` is the engine's automatic choice, and every
/// default is automatic: the inspection report gives the values the engine resolved. The
/// clean-up's strength is [`Options::denoise`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Preprocessing {
    /// Input classification (§4.1): decoded JPEG (higher noise floor, local thresholds,
    /// compression echoes dropped from the edges). `None`: as detected.
    pub jpeg: Option<bool>,
    /// Factor on the measured noise model (§4.3), in [`FACTOR_RANGE`]; `None`: as measured (1).
    pub noise_scale: Option<f32>,
    /// Pixel art (§4.1): look for a grid (off: never pixel art, even with a grid set by hand).
    pub pixel_art: bool,
    /// A grid set by hand: the image is pixel art with this grid. `None`: as detected.
    pub pixel_grid: Option<GridSpec>,
    /// Tolerance (Oklab ΔE × 100, 0..=[`MAX_PIXEL_MERGE`]) under which the colors of pixel-art
    /// cells merge into one; `None`: from the spread of the colors inside the cells.
    pub pixel_merge: Option<f32>,
}

impl Default for Preprocessing {
    fn default() -> Self {
        Self { jpeg: None, noise_scale: None, pixel_art: true, pixel_grid: None, pixel_merge: None }
    }
}

impl Preprocessing {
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

/// What a script of the guide detection reads, and the treatment of that image before it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ScriptInput {
    pub image: InputImage,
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

/// \[taste] Strength of the clean-up chosen by the engine (`denoise` on automatic, §13.2 M11).
pub const AUTO_DENOISE: f32 = 0.3;

/// User-facing vectorization options. Keep this small: every field is a UI control.
/// Values outside their documented range are rejected by [`Options::validated`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Options {
    /// 0.0 = coarse, 1.0 = maximum detail.
    pub detail: f32,
    /// 0.0 = keep every corner sharp, 1.0 = round everything.
    pub smoothness: f32,
    /// Discard shapes smaller than this many pixels (0..=128). A fractional part merges that share
    /// of the shapes of the whole size, those closest in color to their neighbor.
    pub min_area_px: f32,
    pub stacking: Stacking,
    /// Maximum number of colors: 0 = automatic, otherwise 2..=64.
    pub max_colors: u32,
    /// Manual regrouping of the colors (palette editor). Ignored when it was made for other
    /// source colors (its key no longer matches).
    pub palette_edit: Option<PaletteEdit>,
    pub corners: Corners,
    /// How strongly geometric patterns are enforced: 0 = plain tracing; higher values accept
    /// larger deviations for tangent arcs between straight parts (fillets, equal radii),
    /// circles, ellipses and symmetries of isolated shapes.
    pub geometry: f32,
    /// Extra geometric tolerance in proportion to size (0 = none, 1 = 2 % of the size): large
    /// shapes drawn a little imprecisely are still recognized.
    pub scale: f32,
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
    /// 1 = strongest), edges are kept. `None`: chosen by the engine ([`AUTO_DENOISE`]).
    pub denoise: Option<f32>,
    /// Pre-processing: switches and overrides of the raster analysis and treatments.
    pub preprocessing: Preprocessing,
    /// Guide detection: the scripts that find the guides, with their inputs.
    pub detection: Detection,
    /// Pixel art only: rounding of the right angles of the grid's shapes (0 = square, 1 = an
    /// isolated cell becomes a circle).
    pub rounding: f32,
    /// Quality/time trade-off.
    pub quality: Quality,
    /// Largest number of pixels analyzed; 0 = the cap of the quality mode for the web
    /// ([`Quality::web_cap`]). Above, the whole vectorization runs on the image reduced by area
    /// resampling, and the SVG is scaled back to the image's size. The desktop app may raise it.
    pub max_pixels: u32,
    /// Engine variants under measurement (docs/ALGORITHM.md §16): not a user setting, not sent
    /// to the UI; set by the command-line tools.
    #[serde(skip)]
    #[ts(skip)]
    pub experimental: Experimental,
}

/// Engine variants that are measured against each other before one is adopted. The variants
/// adopted since P5a are the engine itself (docs/ALGORITHM.md §16, P8); what remains is turned off
/// by the Fast quality mode (§12.5), by the tests, or still under measurement.
#[allow(clippy::struct_excessive_bools)] // independent switches, each measured on its own
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Experimental {
    /// Free elliptic arcs in the segmentation (§10.1, P5b).
    pub ellipses: bool,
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
    /// The parts of `detail` measured apart (docs/research/08-detail-slider.md): the value of
    /// Detail used for the initial number of colors of the palette, for the merging of close
    /// colors, and for the tracing tolerance; `None`: `detail` itself.
    pub detail_k0: Option<f32>,
    pub detail_merge: Option<f32>,
    pub detail_tolerance: Option<f32>,
}

impl Default for Experimental {
    fn default() -> Self {
        Self {
            ellipses: true,
            repeats: true,
            symmetries: true,
            repair: true,
            busy: false,
            relevant_guides: false,
            detail_k0: None,
            detail_merge: None,
            detail_tolerance: None,
        }
    }
}

/// \[budget] Range of the parts of Detail measured apart ([`Experimental::detail_k0`]): beyond
/// 0..=1 on both sides, to see whether the scale should extend.
const DETAIL_PART_RANGE: (f32, f32) = (-1.0, 1.5);

impl Experimental {
    /// Detail for the initial number of colors, the merging of colors and the tracing tolerance.
    pub fn detail_parts(&self, detail: f32) -> [f32; 3] {
        [self.detail_k0, self.detail_merge, self.detail_tolerance].map(|p| p.unwrap_or(detail))
    }

    /// Set one variant from `name=value` (command-line tools).
    ///
    /// # Errors
    /// Returns a message for an unknown name or value.
    pub fn set(&mut self, spec: &str) -> Result<(), String> {
        let (name, value) = spec.split_once('=').unwrap_or((spec, "true"));
        if let Some(slot) = match name {
            "detail_k0" => Some(&mut self.detail_k0),
            "detail_merge" => Some(&mut self.detail_merge),
            "detail_tolerance" => Some(&mut self.detail_tolerance),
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
            "repeats" => self.repeats = flag,
            "symmetries" => self.symmetries = flag,
            "repair" => self.repair = flag,
            "busy" => self.busy = flag,
            "relevant_guides" => self.relevant_guides = flag,
            _ => return Err(format!("unknown variant {name}")),
        }
        Ok(())
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            detail: 0.6,
            smoothness: 0.4,
            min_area_px: 4.0,
            stacking: Stacking::Stacked,
            max_colors: 0,
            palette_edit: None,
            corners: Corners::default(),
            geometry: 0.5,
            scale: 0.3,
            disabled_guides: Vec::new(),
            forced_guides: Vec::new(),
            fill_gaps: true,
            denoise: None,
            preprocessing: Preprocessing::default(),
            detection: Detection::default(),
            rounding: 0.0,
            quality: Quality::Balanced,
            max_pixels: 0,
            experimental: Experimental::default(),
        }
    }
}

/// \[budget] Smallest pixel cap accepted (256 × 256).
pub const MIN_PIXEL_CAP: u32 = 1 << 16;

impl Options {
    /// The cap on the pixels analyzed (§12.5).
    pub fn pixel_cap(&self) -> u64 {
        if self.max_pixels == 0 { self.quality.web_cap() } else { u64::from(self.max_pixels) }
    }

    /// Strength of the clean-up, resolved.
    pub fn denoise_strength(&self) -> f32 {
        self.denoise.unwrap_or(AUTO_DENOISE)
    }

    /// The options as the engine applies them: the quality mode turns some methods off.
    #[must_use]
    pub fn effective(&self) -> Options {
        let mut o = self.clone();
        if o.quality == Quality::Fast {
            o.experimental.ellipses = false;
            o.experimental.repeats = false;
            o.experimental.symmetries = false;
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
        unit("smoothness", self.smoothness)?;
        unit("geometry", self.geometry)?;
        unit("scale", self.scale)?;
        unit("denoise", self.denoise_strength())?;
        unit("rounding", self.rounding)?;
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
        if !pre.pixel_merge.is_none_or(|m| (0.0..=MAX_PIXEL_MERGE).contains(&m)) {
            return Err(Error::InvalidOption(format!(
                "preprocessing.pixelMerge must be in 0..={MAX_PIXEL_MERGE}"
            )));
        }
        if let Some(g) = pre.pixel_grid {
            let cell = GRID_CELL_RANGE.0..=GRID_CELL_RANGE.1;
            let ok = cell.contains(&g.cell_width)
                && cell.contains(&g.cell_height)
                && g.offset_x.is_finite()
                && g.offset_y.is_finite();
            if !ok {
                return Err(Error::InvalidOption(format!("invalid pixel grid {g:?}")));
            }
        }
        if self.max_pixels != 0 && self.max_pixels < MIN_PIXEL_CAP {
            return Err(Error::InvalidOption(format!(
                "maxPixels must be 0 or at least {MIN_PIXEL_CAP}, got {}",
                self.max_pixels
            )));
        }
        if !(0.0..=128.0).contains(&self.min_area_px) {
            return Err(Error::InvalidOption(format!(
                "minAreaPx must be in 0..=128, got {}",
                self.min_area_px
            )));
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
