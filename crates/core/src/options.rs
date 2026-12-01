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
    /// Photographs: many colors, smooth shapes.
    Photo,
}

/// Trade-off between quality and time (docs/ALGORITHME.md §12.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Quality {
    /// Analysis up to 1 MP; Devernay and partial-area localisation; no free ellipses in the
    /// tracing; relations between primitives but no repeats nor symmetries.
    Fast,
    /// Analysis up to 4 MP; every method.
    #[default]
    Balanced,
    /// Analysis up to 8 MP; every method.
    Precise,
}

impl Quality {
    /// Largest number of pixels analysed in the web version: above, the image is reduced.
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

/// How far (px) an edit looks for its corner.
pub const CORNER_EDIT_REACH: f32 = 1.5;
/// Upper bound on the number of corner edits (keeps matching cheap).
const MAX_CORNER_EDITS: usize = 20_000;

/// Corner settings (the "Coins" tool).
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

/// User-facing vectorization options. Keep this small: every field is a UI control.
/// Values outside their documented range are rejected by [`Options::validated`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Options {
    pub preset: Preset,
    /// 0.0 = coarse, 1.0 = maximum detail.
    pub detail: f32,
    /// 0.0 = keep every corner sharp, 1.0 = round everything.
    pub smoothness: f32,
    /// Discard shapes smaller than this many pixels (0..=128).
    pub min_area_px: u32,
    pub stacking: Stacking,
    /// Maximum number of colors: 0 = automatic, otherwise 2..=64. Ignored by the Photo preset.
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
    /// Hide the seams between neighbouring shapes (thin lines where anti-aliasing lets the
    /// background show through) with a stroke under the later shape.
    pub fill_gaps: bool,
    /// Clean-up of compression artifacts and noise before the colours are analysed (0 = off,
    /// 1 = strongest), edges are kept.
    pub denoise: f32,
    /// Quality/time trade-off.
    pub quality: Quality,
    /// Largest number of pixels analysed; 0 = the cap of the quality mode for the web
    /// ([`Quality::web_cap`]). Above, the whole vectorization runs on the image reduced by area
    /// resampling, and the SVG is scaled back to the image's size. The desktop app may raise it.
    pub max_pixels: u32,
    /// Engine variants under measurement (docs/ALGORITHME.md §16): not a user setting, not sent
    /// to the UI; set by the command-line tools.
    #[serde(skip)]
    #[ts(skip)]
    pub experimental: Experimental,
}

/// Which tracer draws the boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tracer {
    /// The fitter of the first milestones (`fit.rs`): corners, lines, fillets, cubics.
    Legacy,
    /// The optimal segmentation of phase P5a (`trace`, docs/ALGORITHME.md §3, §10).
    #[default]
    Segmented,
}

/// Which boundary points the segmented tracer takes from the matched edge points (§9.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EdgePoints {
    /// Always the coverage points.
    Off,
    /// The edge point where the coverage cannot be measured (transparency, a third colour).
    #[default]
    Unmeasured,
    /// The edge point wherever one is matched.
    All,
}

/// Engine variants that are measured against each other before one is adopted.
#[allow(clippy::struct_excessive_bools)] // independent switches, each measured on its own
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Experimental {
    pub tracer: Tracer,
    /// Where the boundary points of real edges come from the matched edge points instead of
    /// the coverage (§9.4).
    pub edge_points: EdgePoints,
    /// `κ_c` of a span from its own length (M5) instead of the asymptotic value.
    pub finite_kappa: bool,
    /// Exact dynamic programming with the Jensen bounds (M6); otherwise the two best models of
    /// the inflated-variance sort get the exact dead-zone cost (§10.1).
    pub jensen: bool,
    /// Offer the raster guides to the segmentation (the "on guide" model, §10.2).
    pub on_guide: bool,
    /// Factor on the perception scale `τ_perc` (calibration of the Scale setting, §3.5).
    pub tau_factor: f64,
    /// Robust refit of lines and arcs that least squares tilt onto a detail (§3.5, P5b).
    pub robust: bool,
    /// Bridging of small details (§3.5 point 2, P5b).
    pub bridge: bool,
    /// Stage H by parametrization: primitives refitted through the fixed ends of their span,
    /// junctions and corners moved to where their primitives meet (§10.5, P5b).
    pub joint: bool,
    /// Free elliptic arcs in the segmentation (§10.1, P5b).
    pub ellipses: bool,
    /// Sampson distance to the free ellipses of the segmentation (M9), Eberly's otherwise.
    pub sampson: bool,
    /// Squared distance minimization of the Béziers of the segmented tracer (§10.4, P5b).
    pub sdm: bool,
    /// Repeats and symmetries of the legacy fitter on the boundary points, before stage G.
    pub legacy_regular: bool,
    /// Stage I: relations between the primitives of the whole image (§11, P6a).
    pub relations: bool,
    /// Stage I on whole outlines: repeated shapes drawn once (`<use>`), symmetries (§11, P6a).
    pub repeats: bool,
    pub symmetries: bool,
    /// A symmetric isolated shape is resampled evenly so that its corners are symmetric too.
    pub even_symmetry: bool,
    /// Primitives fixed by a relation are not refitted through the fixed ends of their span.
    pub keep_regular: bool,
    /// Repeats and symmetries of region outlines made of several runs by the legacy code.
    pub legacy_regions: bool,
    /// Stage F′: topology repair by the thin strokes and blobs of the raster (§8.2, P6b).
    pub repair: bool,
    /// Geometric primitives cost more where the image is busy (§12.2, M10, P7). Off: the edge
    /// density takes striped logos and small lettering for texture (benchmark ΔE +0.035).
    pub busy: bool,
}

impl Default for Experimental {
    fn default() -> Self {
        Self {
            tracer: Tracer::Segmented,
            edge_points: EdgePoints::Unmeasured,
            finite_kappa: true,
            jensen: true,
            on_guide: true,
            tau_factor: 1.0,
            robust: true,
            bridge: true,
            joint: true,
            ellipses: true,
            sampson: true,
            sdm: true,
            legacy_regular: false,
            relations: true,
            repeats: true,
            symmetries: true,
            even_symmetry: false,
            keep_regular: true,
            legacy_regions: true,
            repair: true,
            busy: false,
        }
    }
}

impl Experimental {
    /// Set one variant from `name=value` (command-line tools).
    ///
    /// # Errors
    /// Returns a message for an unknown name or value.
    pub fn set(&mut self, spec: &str) -> Result<(), String> {
        let (name, value) = spec.split_once('=').unwrap_or((spec, "true"));
        let flag = || match value {
            "true" | "1" | "on" => Ok(true),
            "false" | "0" | "off" => Ok(false),
            _ => Err(format!("{name}: expected true or false, got {value}")),
        };
        match name {
            "tracer" => {
                self.tracer = match value {
                    "legacy" => Tracer::Legacy,
                    "segmented" => Tracer::Segmented,
                    _ => return Err(format!("tracer: expected legacy or segmented, got {value}")),
                };
            }
            "edge_points" => {
                self.edge_points = match value {
                    "off" | "false" => EdgePoints::Off,
                    "unmeasured" => EdgePoints::Unmeasured,
                    "all" | "true" => EdgePoints::All,
                    _ => return Err(format!("edge_points: expected off, unmeasured or all, got {value}")),
                };
            }
            "finite_kappa" => self.finite_kappa = flag()?,
            "jensen" => self.jensen = flag()?,
            "on_guide" => self.on_guide = flag()?,
            "robust" => self.robust = flag()?,
            "bridge" => self.bridge = flag()?,
            "joint" => self.joint = flag()?,
            "ellipses" => self.ellipses = flag()?,
            "sampson" => self.sampson = flag()?,
            "sdm" => self.sdm = flag()?,
            "legacy_regular" => self.legacy_regular = flag()?,
            "relations" => self.relations = flag()?,
            "repeats" => self.repeats = flag()?,
            "symmetries" => self.symmetries = flag()?,
            "even_symmetry" => self.even_symmetry = flag()?,
            "keep_regular" => self.keep_regular = flag()?,
            "legacy_regions" => self.legacy_regions = flag()?,
            "repair" => self.repair = flag()?,
            "busy" => self.busy = flag()?,
            "tau_factor" => {
                self.tau_factor =
                    value.parse().map_err(|_| format!("tau_factor: expected a number, got {value}"))?;
            }
            _ => return Err(format!("unknown variant {name}")),
        }
        Ok(())
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            preset: Preset::Logo,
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
            denoise: 0.3,
            quality: Quality::Balanced,
            max_pixels: 0,
            experimental: Experimental::default(),
        }
    }
}

/// Smallest pixel cap accepted (256 × 256).
pub const MIN_PIXEL_CAP: u32 = 1 << 16;

impl Options {
    /// The cap on the pixels analysed (§12.5).
    pub fn pixel_cap(&self) -> u64 {
        if self.max_pixels == 0 { self.quality.web_cap() } else { u64::from(self.max_pixels) }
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
        unit("denoise", self.denoise)?;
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
