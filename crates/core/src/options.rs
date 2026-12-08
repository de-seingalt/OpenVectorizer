use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Error;
use crate::guide::GuideKey;
use crate::palette::PaletteEdit;

/// Kind of source image; selects sensible defaults for the other options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Preset {
    /// Logos, icons, flat illustrations: few colors, sharp corners.
    #[default]
    Logo,
    /// Detailed illustrations and drawings.
    Illustration,
    /// Photographs. Since P8 the engine traces the three presets alike (docs/ALGORITHM.md §16);
    /// the preset is kept in saved settings and for the interface.
    Photo,
}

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
    pub corner: bool,
    pub arc: bool,
    pub circle: bool,
    pub ellipse: bool,
    pub junction: bool,
}

impl Default for ShapeKinds {
    fn default() -> Self {
        Self { segment: true, corner: true, arc: true, circle: true, ellipse: true, junction: true }
    }
}

/// Base shapes measured on the raster (stage D): lines, corners, arcs, circles, ellipses and
/// junctions, the guides that the tracing snaps to when they fit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BaseShapes {
    /// Off: the detectors of lines, corners and conics do not run and no junction is placed;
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

/// The filters of step 1 (pre-processing, docs/UI.md §3.1): what the raster analysis may skip
/// or override. `None` is the engine's automatic choice, and every default is automatic: the
/// inspection report gives the values the engine resolved. The clean-up's strength is
/// [`Options::denoise`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Preprocessing {
    /// Input classification (§4.1): decoded JPEG (higher noise floor, local thresholds,
    /// compression echoes dropped from the edges). `None`: as detected.
    pub jpeg: Option<bool>,
    /// Look for a pixel-art grid (off: never taken for pixel art; a grid cannot be forced).
    pub pixel_art: bool,
    /// Factor on the measured noise model (§4.3), in [`FACTOR_RANGE`]; `None`: as measured (1).
    pub noise_scale: Option<f32>,
    /// Factor on the edge thresholds (§5.4), in [`FACTOR_RANGE`]; `None`: as calibrated (1).
    /// Lower finds fainter edges.
    pub edge_threshold: Option<f32>,
    /// Raise the edge thresholds locally from the noise of a JPEG's tiles (P7; JPEG only).
    pub local_thresholds: bool,
    /// Thin strokes (ridges, §5.7) and spots (blobs, §6.5), which the repair of stage F′ reads.
    pub strokes: bool,
    pub shapes: BaseShapes,
}

impl Default for Preprocessing {
    fn default() -> Self {
        Self {
            jpeg: None,
            pixel_art: true,
            noise_scale: None,
            edge_threshold: None,
            local_thresholds: true,
            strokes: true,
            shapes: BaseShapes::default(),
        }
    }
}

impl Preprocessing {
    /// The factor on the noise model, resolved.
    pub fn noise_factor(&self) -> f32 {
        self.noise_scale.unwrap_or(1.0)
    }

    /// The factor on the edge thresholds, resolved.
    pub fn threshold_factor(&self) -> f32 {
        self.edge_threshold.unwrap_or(1.0)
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
    /// Kind of image; `None`: chosen by the engine from the image (docs/UI.md, step 1). The
    /// engine traces every preset alike since P8 (§16): the preset is reported, saved with the
    /// settings and used by the interface.
    pub preset: Option<Preset>,
    /// 0.0 = coarse, 1.0 = maximum detail.
    pub detail: f32,
    /// 0.0 = keep every corner sharp, 1.0 = round everything.
    pub smoothness: f32,
    /// Discard shapes smaller than this many pixels (0..=128).
    pub min_area_px: u32,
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
    pub disabled_guides: Vec<GuideKey>,
    /// Candidate guides the user asked the tracing to follow anyway.
    pub forced_guides: Vec<GuideKey>,
    /// Hide the seams between neighboring shapes (thin lines where anti-aliasing lets the
    /// background show through) with a stroke under the later shape.
    pub fill_gaps: bool,
    /// Clean-up of compression artifacts and noise before the colors are analyzed (0 = off,
    /// 1 = strongest), edges are kept. `None`: chosen by the engine ([`AUTO_DENOISE`]).
    pub denoise: Option<f32>,
    /// The filters of step 1 (pre-processing): switches and overrides of the raster analysis.
    pub preprocessing: Preprocessing,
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
}

impl Default for Experimental {
    fn default() -> Self {
        Self { ellipses: true, repeats: true, symmetries: true, repair: true, busy: false }
    }
}

impl Experimental {
    /// Set one variant from `name=value` (command-line tools).
    ///
    /// # Errors
    /// Returns a message for an unknown name or value.
    pub fn set(&mut self, spec: &str) -> Result<(), String> {
        let (name, value) = spec.split_once('=').unwrap_or((spec, "true"));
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
            _ => return Err(format!("unknown variant {name}")),
        }
        Ok(())
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            preset: None,
            detail: 0.6,
            smoothness: 0.4,
            min_area_px: 4,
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
        let pre = &self.preprocessing;
        for (name, v) in [("noiseScale", pre.noise_factor()), ("edgeThreshold", pre.threshold_factor())] {
            if !(FACTOR_RANGE.0..=FACTOR_RANGE.1).contains(&v) {
                return Err(Error::InvalidOption(format!(
                    "preprocessing.{name} must be in {}..={}, got {v}",
                    FACTOR_RANGE.0, FACTOR_RANGE.1
                )));
            }
        }
        if !(0.0..=MAX_MIN_SIGNIFICANCE).contains(&pre.shapes.min_significance) {
            return Err(Error::InvalidOption(format!(
                "preprocessing.shapes.minSignificance must be in 0..={MAX_MIN_SIGNIFICANCE}, got {}",
                pre.shapes.min_significance
            )));
        }
        if self.max_pixels != 0 && self.max_pixels < MIN_PIXEL_CAP {
            return Err(Error::InvalidOption(format!(
                "maxPixels must be 0 or at least {MIN_PIXEL_CAP}, got {}",
                self.max_pixels
            )));
        }
        if self.min_area_px > 128 {
            return Err(Error::InvalidOption(format!("minAreaPx must be <= 128, got {}", self.min_area_px)));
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
