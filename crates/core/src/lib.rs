//! `OpenVectorizer` engine.
//!
//! Pure computation: takes an RGBA buffer and [`Options`], returns an SVG document.
//! No file I/O, no threads, no platform APIs, so it compiles unchanged to native
//! and to `wasm32-unknown-unknown`.
//!
//! Pipeline (see `docs/ROADMAP.md`): [`analysis`] and [`edges`] measure the noise and the
//! sub-pixel edges of the source, [`palette`] cleans the colors, [`planar`] traces shared
//! boundaries, with the status of each part (real edge or posterization edge, [`assoc`]), and
//! writes the SVG; [`detect`] measures the primitives on the raster (guides that the tracing
//! follows when they fit). Every image runs this pipeline (docs/ALGORITHM.md §16, P8).

#![forbid(unsafe_code)]

pub mod analysis;
pub mod assoc;
pub mod calib;
mod color;
mod denoise;
pub mod detect;
pub mod edges;
mod error;
mod fit;
pub mod guide;
mod image;
pub mod inspect;
pub mod num;
mod options;
pub mod palette;
pub mod perception;
pub mod pixel;
pub mod planar;
pub mod raster;
mod regular;
pub mod relevance;
pub mod repair;
mod shape;
#[cfg(any(test, feature = "synth"))]
pub mod synth;
mod trace;
pub mod zones;

pub use error::Error;
pub use image::RgbaImage;
pub use options::{
    BaseShapes, CornerEdit, CornerMode, Corners, Detection, Driven, EdgeDetection, Experimental, GridSpec,
    InputImage, Options, PixelArtMode, Preprocessing, ScriptInput, ShapeKinds, Stacking,
};
pub use palette::{ColorGroup, Palette, PaletteEdit, SourceColor};
pub use planar::{AssocReport, CornerInfo};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Result of a vectorization.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Output {
    /// Complete SVG document (UTF-8).
    pub svg: String,
    pub stats: Stats,
    /// Source colors and output groups.
    pub palette: Option<Palette>,
    /// Every corner of the result.
    pub corners: Vec<CornerInfo>,
    /// Guides found on the boundaries.
    pub guides: Vec<guide::Guide>,
}

/// Cheap statistics about the produced SVG, shown in the UI status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Stats {
    pub width: u32,
    pub height: u32,
    /// Number of `<path>` elements.
    pub path_count: u32,
    /// Size of the SVG document in bytes.
    pub bytes: u32,
    /// Corner candidates found, and how many of them are sharp.
    pub corners: u32,
    pub sharp_corners: u32,
    /// Traced as pixel art, on its grid (docs/ALGORITHM.md §4.1).
    pub pixel_art: bool,
    /// Pixels processed when the image was reduced below the cap of its settings to stay within
    /// the memory budget (docs/ALGORITHM.md §14.5); 0 when it was not.
    pub memory_pixels: u32,
}

/// Vectorize an RGBA image.
///
/// # Errors
/// Returns [`Error`] if the image is empty or the tracer fails.
pub fn vectorize(image: &RgbaImage, options: &Options) -> Result<Output, Error> {
    vectorize_traced(image, options, false, &mut || 0.0).map(|(output, _)| output)
}

/// What a vectorization measured on the way, for the benchmark and the tests.
#[derive(Debug, Clone, Default)]
pub struct Trace {
    /// Duration of each stage, in the unit of the clock.
    pub timings: analysis::Timings,
    /// Status of the boundaries.
    pub association: planar::AssocReport,
    /// Edge points found on the source image.
    pub edge_points: u32,
    /// What stage D found (phase P4).
    pub detections: detect::DetectStats,
    /// Estimated peak memory of the vectorization (bytes, §14.5).
    pub memory_estimate: u64,
}

/// \[budget] Most raster guides (stage D) sent to the editor, by decreasing significance.
const MAX_RASTER_GUIDES: usize = 1000;

/// [`vectorize`], with what it measured. `cracks` also records the status of every crack edge
/// of the boundaries. `clock` returns the current time (ms); it is only read (the engine has
/// no clock of its own).
///
/// # Errors
/// Returns [`Error`] if the image is empty or the tracer fails.
pub fn vectorize_traced(
    image: &RgbaImage,
    options: &Options,
    cracks: bool,
    clock: &mut dyn FnMut() -> f64,
) -> Result<(Output, Trace), Error> {
    let options = options.validated()?;
    let session = Session::new(image, &options, clock)?;
    session.trace(&options, cracks, clock)
}

/// The settings that stages A to D depend on (raster analysis, edges, raster detections): the
/// part of a [`Session`] kept when only later settings change.
#[allow(clippy::struct_excessive_bools)] // one switch per filter of step 1
#[derive(Debug, Clone, PartialEq)]
struct RasterKey {
    /// The pixels analyzed at most (the cap of the settings for this source, §12.5).
    pixel_cap: u64,
    erf: bool,
    jpeg: Option<bool>,
    pixel_art: options::PixelArtMode,
    max_cells: u32,
    noise_scale: u32,
    edge_threshold: u32,
    local_thresholds: bool,
    strokes: bool,
    shapes: bool,
    /// The blur of the edge detection's input (it reads the prepared image).
    edge_blur: u32,
    /// A pixel-art grid set by hand (bits of its four numbers).
    pixel_grid: Option<[u32; 4]>,
    /// The strength of the Preparation clean-up once resolved for the image
    /// ([`SessionKey::resolved`]): a move of Detail that keeps the strength keeps the raster
    /// stages (research 14 §8).
    clean: Option<u32>,
    /// Experiments on the edges of a cleaned image (research 14 §8 items 5 and 6).
    cleaned_tables: bool,
    residual_noise: bool,
    /// The clean-up rules on the two-level noise and the palette smoothing of the vetoed images
    /// (research 15 §7 items 2-3).
    two_level_noise: bool,
    two_level_veto: bool,
    vetoed_smoothing: Option<u32>,
    /// The clean-up's strength graded by the noise (research 14 §9).
    graded_noise: bool,
}

/// The settings that stages A to F″ depend on: the key of a [`Session`] (§14.6).
#[derive(Debug, Clone, PartialEq)]
struct SessionKey {
    raster: RasterKey,
    /// Stage F′ (the raster stages do not depend on it).
    repair: bool,
    /// What of the settings the Preparation clean-up's strength depends on (research 14 §8).
    clean: (Option<u32>, u32),
    denoise: u32,
    /// Detail, by the parts that the palette and the tracing read.
    detail: [u32; 3],
    min_area_px: u32,
    /// The thin-structure guard of the palette (research 15 §7 item 4).
    stroke_guard: bool,
    max_colors: u32,
    palette_edit: Option<PaletteEdit>,
    /// The filter of the base shapes kept as guides (kinds, minimum significance).
    min_significance: u32,
    kinds: options::ShapeKinds,
    /// Pixel art: the merging tolerance of the cell colors, and Detail that scales it.
    pixel_merge: Option<u32>,
    slider: u32,
}

impl SessionKey {
    /// The key of `o` for a source of `size` (the pixel cap depends on it, §9.3 of docs/UI.md).
    fn of(o: &Options, (width, height): (u32, u32)) -> Self {
        let pre = &o.preprocessing;
        let det = &o.detection;
        let input = det.edges.input;
        SessionKey {
            raster: RasterKey {
                pixel_cap: analyzed_pixels((width, height), o),
                erf: o.experimental.erf,
                jpeg: pre.jpeg,
                pixel_art: pre.pixel_art,
                max_cells: pre.max_cells,
                noise_scale: pre.noise_factor().to_bits(),
                edge_threshold: det.edges.threshold_factor().to_bits(),
                local_thresholds: det.edges.local_thresholds,
                strokes: det.strokes,
                shapes: det.shapes.enabled,
                edge_blur: input.blur.to_bits(),
                pixel_grid: pre
                    .pixel_grid
                    .map(|g| [g.cell_width, g.cell_height, g.offset_x, g.offset_y].map(f32::to_bits)),
                clean: None,
                cleaned_tables: o.experimental.cleaned_tables,
                residual_noise: o.experimental.residual_noise,
                two_level_noise: o.experimental.two_level_noise,
                two_level_veto: o.experimental.two_level_veto,
                vetoed_smoothing: o.experimental.vetoed_smoothing.map(f32::to_bits),
                graded_noise: o.experimental.graded_noise,
            },
            repair: o.experimental.repair,
            clean: raster::cleanup::settings_key(o),
            denoise: o.denoise_strength().to_bits(),
            detail: o.detail_parts().map(f32::to_bits),
            min_area_px: o.min_area().to_bits(),
            stroke_guard: o.experimental.stroke_guard,
            max_colors: o.max_colors,
            palette_edit: o.palette_edit.clone(),
            min_significance: det.shapes.min_significance.to_bits(),
            kinds: det.shapes.kinds,
            pixel_merge: pre.pixel_merge.map(f32::to_bits),
            slider: o.detail.to_bits(),
        }
    }

    /// The key with the strength of the linear chain's clean-up resolved for an image of
    /// `signature` (the session's: one image per session).
    fn resolved(mut self, signature: &raster::cleanup::Signature, o: &Options) -> Self {
        self.raster.clean = Some(signature.strength(o).to_bits());
        self
    }

    /// Whether the colors (clean-up and palette) of a session with key `self` serve `other`.
    fn same_colors(&self, other: &SessionKey) -> bool {
        self.raster == other.raster
            && self.denoise == other.denoise
            && self.detail == other.detail
            && self.min_area_px == other.min_area_px
            && self.stroke_guard == other.stroke_guard
            && self.max_colors == other.max_colors
            && self.palette_edit == other.palette_edit
            && self.pixel_merge == other.pixel_merge
            && self.slider == other.slider
    }
}

/// Stages A to D of a session: what a new session with the same [`RasterKey`] reuses.
#[derive(Debug)]
struct RasterStages {
    image: RgbaImage,
    reduction: Option<Reduction>,
    analysis: analysis::Analysis,
    edges: edges::Edges,
    busy: edges::busy::Busy,
    /// The relevance cues of the edge chains (§7.4).
    cues: relevance::cues::Cues,
    /// Every guide of stage D, before the filter of the base shapes and the junctions.
    raw: detect::Detections,
    /// Laps of the stages (analysis, edges, detect) and of their parts.
    laps: analysis::Timings,
    inner: analysis::Timings,
    /// Pixel art: the cells, of which `image` is the one-pixel-per-cell image; and the size of
    /// the source.
    pixel: Option<pixel::Cells>,
    source_size: (u32, u32),
    /// What the strength of the Preparation clean-up is decided from (research 14 §3.4).
    signature: raster::cleanup::Signature,
    /// The prepared image (the Preparation clean-up of `image`), when it changed anything.
    prepared: Option<RgbaImage>,
}

/// Stages A to F″ of a vectorization (docs/ALGORITHM.md §14.6): raster analysis, edges, raster
/// guides, clean-up, palette and junctions. Changing Geometry, Scale or Smoothness, or editing a
/// corner or a guide, only traces again ([`Session::trace`], stages G to J); the other settings
/// need a new session ([`Session::reusable`]), which [`Session::renew`] builds from the parts
/// of this one that still apply.
#[derive(Debug)]
pub struct Session {
    key: SessionKey,
    /// The image analyzed: the source, or its reduction to the pixel cap (§12.5).
    image: RgbaImage,
    reduction: Option<Reduction>,
    analysis: analysis::Analysis,
    edges: edges::Edges,
    /// The guides of stage D kept by the filter of the base shapes, and the junctions.
    detections: detect::Detections,
    /// Every guide of stage D (before the filter and the junctions).
    raw_detections: detect::Detections,
    /// The palette's smoothing of the prepared image, when it changed anything.
    cleaned: Option<RgbaImage>,
    /// The prepared image (the Preparation clean-up of `image`, when it changed anything), which
    /// every stage after it reads (research 14).
    prepared: Option<RgbaImage>,
    quantized: palette::Quantized,
    /// Stage F′: the overlays of the label map, the map before them, and which of them the
    /// topology holds (§8.2).
    repair: repair::Repair,
    base_labels: Vec<u16>,
    applied: Vec<bool>,
    /// Small regions that the Scale setting may merge (§3.5), on the repaired map.
    small: repair::SmallZones,
    timings: analysis::Timings,
    /// Laps inside the stages of step 1 (listed after the stages).
    inner: analysis::Timings,
    /// Regions, runs and their association with the edges (stages F, F″), as the last tracing
    /// used them: only one topology is kept (docs/research/09-memory.md §3).
    topology: std::cell::RefCell<CachedTopology>,
    /// How busy each part of the image is (§12.2, M10).
    busy: edges::busy::Busy,
    /// The relevance cues of the edge chains (§7.4).
    cues: relevance::cues::Cues,
    /// The relevance of the edge chains, for the tracing by class (§9.5).
    relevance: trace::classes::Relevance,
    /// Costs of the spans of the last tracing (R7), for the next one.
    memo: std::cell::RefCell<trace::memo::Memo>,
    /// Raster guides (indices in `detections.arena`) that the last tracing followed.
    followed: std::cell::RefCell<Vec<usize>>,
    /// The settings of the tracing by relevance of the last tracing (§9.5), for its view.
    classes: std::cell::RefCell<Option<trace::classes::ClassSettings>>,
    /// Pixel art (docs/ALGORITHM.md §4.1): its cells and their merged colors; the stages above
    /// ran on the image of one pixel per cell. The size of the source.
    pixel_cells: Option<pixel::Cells>,
    pixel: Option<pixel::PixelArt>,
    source_size: (u32, u32),
    /// Estimated peak memory of a vectorization (bytes, §14.5).
    memory_estimate: u64,
    /// The pixels processed when the image was reduced below the cap of its settings to stay
    /// within the memory budget (§14.5); 0 otherwise.
    memory_pixels: u32,
    /// What the strength of the Preparation clean-up is decided from (research 14 §3.4), and
    /// the strength with the session's settings and on automatic.
    signature: raster::cleanup::Signature,
    clean_strength: [f32; 2],
}

/// What [`Session::build_at`] made.
enum Built {
    Done(Box<Session>),
    /// The tracing would need about `estimate` bytes, on an image of `pixels` pixels.
    OverBudget {
        estimate: u64,
        pixels: u64,
    },
}

/// \[budget] Memory allowed to the stages of a session and its tracing (bytes, §14.5): above,
/// the image is processed at a lower resolution.
pub const TRACE_BUDGET: u64 = 1 << 30;

/// \[budget] Most successive reductions for the memory budget.
const MAX_LOWERINGS: usize = 4;

/// \[budget] No reduction for memory below this many pixels (1 Mi px).
const MIN_MEMORY_CAP: u64 = 1 << 20;

/// \[taste] Margin of a reduction for memory: the new cap aims this far under the budget.
const LOWERING_MARGIN: f64 = 0.85;

/// \[calibration] Peak bytes of a vectorization (heap above the input image) per pixel processed,
/// per boundary point of the topology and per run on a real edge (fully fitted), fitted on the
/// four large photos at caps of 1 to 8 Mi px (docs/research/09-memory.md §3), rounded up: the
/// estimate is within −14 % to +14 % of the measured peak, and 0 to +14 % from 4 Mi px.
const BYTES_PER_PIXEL: f64 = 40.0;
const BYTES_PER_POINT: f64 = 210.0;
const BYTES_PER_EDGE_RUN: f64 = 3700.0;

/// Estimated peak memory of a vectorization (bytes) from the pixels processed and the topology
/// of the session.
fn trace_estimate(pixels: u64, topology: &planar::Topology) -> u64 {
    let (points, edge_runs) = topology.load();
    (BYTES_PER_PIXEL * pixels as f64
        + BYTES_PER_POINT * points as f64
        + BYTES_PER_EDGE_RUN * edge_runs as f64) as u64
}

/// The pixel cap that should bring an estimate of `estimate` bytes on `pixels` pixels under the
/// budget, assuming the estimate shrinks with the pixels (at least [`MIN_MEMORY_CAP`]).
fn lowered_cap(pixels: u64, estimate: u64) -> u64 {
    let (budget, min_cap) = memory_limits();
    let ratio = budget as f64 / estimate as f64 * LOWERING_MARGIN;
    ((pixels as f64 * ratio) as u64).max(min_cap)
}

/// [`TRACE_BUDGET`] and [`MIN_MEMORY_CAP`]; the tests lower them to work on small images.
fn memory_limits() -> (u64, u64) {
    #[cfg(test)]
    if let Some(limits) = tests::MEMORY_LIMITS.with(std::cell::Cell::get) {
        return limits;
    }
    (TRACE_BUDGET, MIN_MEMORY_CAP)
}

/// What a topology was built from, besides the session's own stages: the overlays of stage F′
/// applied, the small regions merged by Scale (§3.5) and whether the status of each crack edge is
/// logged.
#[derive(Debug, Clone, PartialEq)]
struct TopologyKey {
    applied: Vec<bool>,
    merges: Vec<(u32, u16)>,
    cracks: bool,
    /// The tracing by relevance's merge of the small regions bounded by detail (§9.5): its
    /// settings and the smallest shape, when it runs.
    detail: Option<[u64; 5]>,
}

/// The topology of a session and its key. A tracing that needs another one drops it first, then
/// builds its own and keeps it: the next tracing with the same settings reuses it.
#[derive(Debug)]
struct CachedTopology {
    key: TopologyKey,
    topology: planar::Topology,
    /// The merges of the small regions bounded by detail that the topology holds (§9.5).
    detail_merges: Vec<(u32, u16)>,
}

/// \[definition] Stage laps of a session, in pipeline order.
const STAGES: [&str; 9] =
    ["analysis", "clean-up", "edges", "detect", "denoise", "palette", "repair", "junctions", "topology"];

impl Session {
    /// Run stages A to F″ on `image`.
    ///
    /// # Errors
    /// Returns [`Error`] for invalid options.
    pub fn new(
        image: &RgbaImage,
        options: &Options,
        clock: &mut dyn FnMut() -> f64,
    ) -> Result<Session, Error> {
        Self::build(image, options, None, clock)
    }

    /// A session for `options` on the same `image` as this one: the stages whose settings did
    /// not change are kept (raster analysis, edges and detections; clean-up and palette), the
    /// others run again. `image` must be the image this session was made from.
    ///
    /// # Errors
    /// Returns [`Error`] for invalid options.
    pub fn renew(
        self,
        image: &RgbaImage,
        options: &Options,
        clock: &mut dyn FnMut() -> f64,
    ) -> Result<Session, Error> {
        if self.reusable(&options.validated()?) {
            return Ok(self);
        }
        Self::build(image, options, Some(self), clock)
    }

    /// [`Session::build_at`] within the memory budget of the tracing (§14.5): when the estimate
    /// of stage F is above [`TRACE_BUDGET`], the stages run again on the image reduced to a
    /// lower pixel cap, chosen from the estimate (deterministic). The session keeps the key of
    /// `options`, and records the pixels it processed.
    fn build(
        source: &RgbaImage,
        options: &Options,
        previous: Option<Session>,
        clock: &mut dyn FnMut() -> f64,
    ) -> Result<Session, Error> {
        let options = options.validated()?;
        let options = options.budgeted(analyzed_pixels((source.width(), source.height()), &options));
        // A session already reduced for memory is not reused: the decision is made again.
        let mut previous = previous.filter(|p| p.memory_pixels == 0);
        let mut at = options.clone();
        for _ in 0..MAX_LOWERINGS {
            match Self::build_at(source, &at, previous.take(), true, clock)? {
                Built::Done(session) => return Ok(Self::keyed(*session, &options, &at)),
                Built::OverBudget { estimate, pixels } => {
                    let cap = lowered_cap(pixels, estimate);
                    if cap >= pixels {
                        break;
                    }
                    at.max_pixels = u32::try_from(cap).unwrap_or(u32::MAX);
                }
            }
        }
        match Self::build_at(source, &at, None, false, clock)? {
            Built::Done(session) => Ok(Self::keyed(*session, &options, &at)),
            Built::OverBudget { .. } => unreachable!("built without a budget"),
        }
    }

    /// A session built with the settings `at` (a lower pixel cap than `options`, or the same),
    /// keyed by `options`.
    fn keyed(mut session: Session, options: &Options, at: &Options) -> Session {
        if at.max_pixels != options.max_pixels {
            session.key = SessionKey::of(options, session.source_size).resolved(&session.signature, options);
            session.memory_pixels = session.image.width() * session.image.height();
        }
        session
    }

    /// Stages A to F″. With `budget`, stops before stage F when the tracing is estimated above
    /// [`TRACE_BUDGET`].
    #[allow(clippy::too_many_lines)] // the stages in order, each a few lines
    fn build_at(
        source: &RgbaImage,
        options: &Options,
        previous: Option<Session>,
        budget: bool,
        clock: &mut dyn FnMut() -> f64,
    ) -> Result<Built, Error> {
        let options = options.validated()?;
        let key = SessionKey::of(&options, (source.width(), source.height()));
        let previous =
            previous.filter(|p| p.key.raster == key.clone().resolved(&p.signature, &options).raster);
        let effective = |reduction: Option<Reduction>| match reduction {
            Some(r) => r.edits_to_reduced(&options),
            None => options.clone(),
        };
        // Stages A to D (with the Preparation clean-up), kept from the previous session when their
        // settings are the same.
        let (raster, colors) = match previous {
            Some(p) => {
                let colors = p.key.same_colors(&key.clone().resolved(&p.signature, &options)).then(|| {
                    let mut q = p.quantized;
                    q.labels = p.base_labels;
                    let laps: analysis::Timings =
                        p.timings.iter().filter(|t| matches!(t.0, "palette" | "denoise")).copied().collect();
                    (p.cleaned, q, laps)
                });
                let laps = p
                    .timings
                    .iter()
                    .filter(|t| matches!(t.0, "analysis" | "clean-up" | "edges" | "detect"))
                    .copied();
                let raster = RasterStages {
                    image: p.image,
                    reduction: p.reduction,
                    analysis: p.analysis,
                    edges: p.edges,
                    busy: p.busy,
                    cues: p.cues,
                    raw: p.raw_detections,
                    laps: laps.collect(),
                    inner: p.inner,
                    pixel: p.pixel_cells,
                    source_size: p.source_size,
                    signature: p.signature,
                    prepared: p.prepared,
                };
                (raster, colors)
            }
            None => (raster_stages(source, &options, clock), None),
        };
        let key = key.resolved(&raster.signature, &options);
        let options = effective(raster.reduction);
        let options = if raster.pixel.is_some() { pixel_mode(&options) } else { options };
        let image = &raster.image;
        let mut timings = raster.laps.clone();
        let mut last = clock();
        let mut lap =
            |name: &'static str, timings: &mut analysis::Timings, clock: &mut dyn FnMut() -> f64| {
                let now = clock();
                timings.push((name, now - last));
                last = now;
            };
        // The palette's own smoothing of the prepared image (§20): the palette and the coverage
        // points are measured on it.
        let (cleaned, mut quantized) = if let Some((cleaned, quantized, laps)) = colors {
            timings.extend(laps);
            (cleaned, quantized)
        } else {
            let read = raster.prepared.as_ref().unwrap_or(image);
            let cleaned = denoise::denoise(read, palette_smoothing(&options, &raster.signature));
            lap("denoise", &mut timings, clock);
            // The thin-structure guard: the centers of the significant thin strokes (§8.1).
            let guard = options.experimental.stroke_guard.then(|| stroke_guard(&raster.edges.ridges, image));
            let quantized =
                palette::quantize_guarded(cleaned.as_ref().unwrap_or(read), &options, guard.as_deref());
            lap("palette", &mut timings, clock);
            (cleaned, quantized)
        };
        // The base shapes kept as guides.
        let mut detections = detect::Detections {
            arena: filter_shapes(&raster.raw.arena, &options.detection.shapes),
            stats: raster.raw.stats,
        };
        if options.experimental.relevant_guides {
            let (w, h) = (raster.image.width(), raster.image.height());
            let score =
                relevance::raster_relevance(&detections.arena.guides, &raster.edges, &raster.cues, w, h);
            let mut k = 0;
            detections.arena.guides.retain(|g| {
                k += 1;
                let script = if g.kind == detect::Kind::Blob { 2 } else { 1 };
                score[k - 1] >= relevance::AUTO_MIN_RELEVANCE[script]
            });
        }
        let analysis = &raster.analysis;
        let edges = &raster.edges;
        // Stage F′: the topology repaired by the thin strokes and the blobs (§8.2).
        let base_labels = quantized.labels.clone();
        // What the palette read (its smoothing, or the prepared image, or the analyzed one), and
        // what the stages after the clean-up read (the prepared image, or the analyzed one).
        let prepared = raster.prepared.as_ref().unwrap_or(image);
        let colors = cleaned.as_ref().unwrap_or(prepared);
        let repair = if options.experimental.repair {
            let source = colors;
            repair::repair(
                source,
                &mut quantized.labels,
                &quantized.palette,
                &edges.ridges,
                &detections.arena,
            )
        } else {
            repair::Repair::default()
        };
        let edits = guide::Guides::new(&options.disabled_guides, &options.forced_guides);
        let applied: Vec<bool> = repair.overlays.iter().map(|o| !o.disabled(&edits)).collect();
        if applied.iter().any(|a| !a) {
            quantized.labels.clone_from(&base_labels);
            repair.apply(&mut quantized.labels, &edits);
        }
        let small = if options.experimental.repair {
            repair::SmallZones::new(
                &quantized.labels,
                quantized.width as usize,
                &edges.ridges,
                &detections.arena,
            )
        } else {
            repair::SmallZones::default()
        };
        lap("repair", &mut timings, clock);
        let shapes = &options.detection.shapes;
        detections.stats.junctions = if shapes.enabled && shapes.kinds.junction {
            detections.arena.add_junctions(&quantized.labels, quantized.width, quantized.height, edges)
        } else {
            0
        };
        lap("junctions", &mut timings, clock);
        // Stages F and F″: regions, runs and their association with the edges.
        let topology = {
            let assoc = assoc::Association::new(prepared, analysis, edges);
            planar::Topology::new(&quantized, Some(colors), Some(&assoc), false)
        };
        lap("topology", &mut timings, clock);
        let pixels = u64::from(image.width()) * u64::from(image.height());
        let estimate = trace_estimate(pixels, &topology);
        if budget && raster.pixel.is_none() && estimate > memory_limits().0 {
            return Ok(Built::OverBudget { estimate, pixels });
        }
        timings.sort_by_key(|t| STAGES.iter().position(|s| *s == t.0));
        let inner = raster.inner;
        timings.extend(inner.iter().copied());
        // Pixel art: the colors of the cells merged (step 3 of §4.1).
        let pixel = raster.pixel.as_ref().map(|cells| {
            let pre = &options.preprocessing;
            pixel::merge(
                cells,
                pre.pixel_merge,
                options.pixel_merge_factor(),
                options.max_colors,
                options.palette_edit.as_ref(),
            )
        });
        let mut relevance = trace::classes::Relevance::of(&raster.cues);
        if options.experimental.stroke_hatching {
            hatching_cue(&mut relevance, &raster.edges, image);
        }
        Ok(Built::Done(Box::new(Session {
            key,
            image: raster.image,
            reduction: raster.reduction,
            analysis: raster.analysis,
            edges: raster.edges,
            detections,
            raw_detections: raster.raw,
            cleaned,
            prepared: raster.prepared,
            quantized,
            repair,
            base_labels,
            applied: applied.clone(),
            small,
            timings,
            inner,
            topology: std::cell::RefCell::new(CachedTopology {
                key: TopologyKey {
                    applied: applied.clone(),
                    merges: Vec::new(),
                    cracks: false,
                    detail: None,
                },
                topology,
                detail_merges: Vec::new(),
            }),
            busy: raster.busy,
            relevance,
            cues: raster.cues,
            memo: std::cell::RefCell::default(),
            followed: std::cell::RefCell::default(),
            classes: std::cell::RefCell::default(),
            pixel_cells: raster.pixel,
            pixel,
            source_size: raster.source_size,
            memory_estimate: estimate,
            memory_pixels: 0,
            signature: raster.signature,
            clean_strength: clean_strengths(&raster.signature, &options),
        })))
    }

    /// Pixel art (§4.1): stage J writes the cells as polygons on the grid at the size of the
    /// source, their right angles rounded by `rounding`; the tracing of the other images is not
    /// used.
    fn trace_pixel_art(
        &self,
        p: &pixel::PixelArt,
        options: &Options,
        clock: &mut dyn FnMut() -> f64,
    ) -> (Output, Trace) {
        let mut trace = Trace { timings: self.timings.clone(), ..Trace::default() };
        let start = clock();
        let (w, h) = self.source_size;
        let svg = pixel::shapes::svg(p, w, h, options.rounding(), options.stacking);
        trace.timings.push(("tracing", clock() - start));
        let stats = Stats {
            width: w,
            height: h,
            path_count: svg.matches("<path").count() as u32,
            bytes: svg.len() as u32,
            corners: 0,
            sharp_corners: 0,
            pixel_art: true,
            memory_pixels: 0,
        };
        let output =
            Output { svg, stats, palette: Some(p.palette.clone()), corners: Vec::new(), guides: Vec::new() };
        (output, trace)
    }

    /// Every boundary point of the topology the last tracing used (after the merges of the small
    /// regions, research 14 §8 item 4; before the first tracing, the topology of stages F and F″),
    /// and whether it lies on a real edge (inspection).
    pub(crate) fn boundary_status(&self) -> Vec<(f64, f64, bool)> {
        self.topology.borrow().topology.boundary_status()
    }

    /// Every boundary point of the topology the last tracing used, and its class (§9.5): 1 on a
    /// real edge (kept), 2 on a posterization edge, 3 on a simplified real edge, 4 on a detail one
    /// (inspection; 3 and 4 only under the tracing by relevance).
    pub(crate) fn boundary_classes(&self) -> Vec<(f64, f64, u8)> {
        let inputs = self.classes.borrow().map(|settings| self.class_inputs(settings));
        self.topology.borrow().topology.boundary_classes(inputs.as_ref())
    }

    /// What the tracing by relevance reads with `settings` (§9.5).
    fn class_inputs(&self, settings: trace::classes::ClassSettings) -> trace::classes::Inputs<'_> {
        trace::classes::Inputs { relevance: &self.relevance, chain_of: &self.edges.points.chain, settings }
    }

    /// The image the stages after the clean-up read: the prepared image under the linear chain
    /// (when the clean-up changed anything), else the analyzed image.
    pub(crate) fn prepared(&self) -> &RgbaImage {
        self.prepared.as_ref().unwrap_or(&self.image)
    }

    /// The topology of `quantized` for a tracing of key `key`, kept from the last tracing when the
    /// key is the same (the crack log is only kept when asked for: then it is built again; the
    /// kept topology is dropped before the new one is built). Under the tracing by relevance, the
    /// small regions bounded by detail merge with their most similar neighbor (§9.5) and the
    /// topology is built again: the label map with those merges is returned.
    fn cached_topology(
        &self,
        quantized: &palette::Quantized,
        key: TopologyKey,
        classes: Option<&trace::classes::Inputs>,
        min_area: f64,
    ) -> (std::cell::RefMut<'_, CachedTopology>, Option<palette::Quantized>) {
        let mut cached = self.topology.borrow_mut();
        if cached.key != key {
            cached.topology = planar::Topology::default();
            cached.detail_merges = Vec::new();
            let assoc = assoc::Association::new(self.prepared(), &self.analysis, &self.edges);
            cached.topology = planar::Topology::new(quantized, Some(self.colors()), Some(&assoc), key.cracks);
            if let (Some(c), Some(_)) = (classes, key.detail) {
                let detail_merges =
                    cached.topology.detail_merges(quantized, c, min_area, &self.thin_strokes());
                if !detail_merges.is_empty() {
                    let mut q = quantized.clone();
                    for &(i, l) in &detail_merges {
                        q.labels[i as usize] = l;
                    }
                    cached.topology = planar::Topology::default();
                    cached.topology =
                        planar::Topology::new(&q, Some(self.colors()), Some(&assoc), key.cracks);
                    cached.detail_merges = detail_merges;
                }
            }
            cached.key = key;
        }
        let merged = (!cached.detail_merges.is_empty()).then(|| {
            let mut q = quantized.clone();
            for &(i, l) in &cached.detail_merges {
                q.labels[i as usize] = l;
            }
            q
        });
        (cached, merged)
    }

    /// The pixels on a thin stroke of the raster (its center points): a region that holds one
    /// is a distinct object, never merged as detail (§9.5).
    fn thin_strokes(&self) -> Vec<bool> {
        let (w, h) = (self.image.width() as usize, self.image.height() as usize);
        let mut out = vec![false; w * h];
        let ridges = &self.edges.ridges;
        for k in 0..ridges.len() {
            let (x, y) = (ridges.x[k], ridges.y[k]);
            if x >= 0.0 && y >= 0.0 && (x as usize) < w && (y as usize) < h {
                out[y as usize * w + x as usize] = true;
            }
        }
        out
    }

    /// The image the palette read: its smoothing, or the image before it.
    fn colors(&self) -> &RgbaImage {
        self.cleaned.as_ref().unwrap_or_else(|| self.prepared())
    }

    /// Pixel art: the grid, the colors and the merging (`None`: not pixel art).
    pub fn pixel_art(&self) -> Option<&pixel::PixelArt> {
        self.pixel.as_ref()
    }

    /// Keep the span memo within `bytes` (tests of the bound; the default is
    /// [`trace::memo::MEMO_BUDGET`]).
    #[cfg(test)]
    fn set_memo_budget(&self, bytes: usize) {
        *self.memo.borrow_mut() = trace::memo::Memo::with_budget(bytes);
    }

    /// Pixel art: the cells as they were measured (before the merging).
    pub fn pixel_cells(&self) -> Option<&pixel::Cells> {
        self.pixel_cells.as_ref()
    }

    /// The size of the source image.
    pub fn source_size(&self) -> (u32, u32) {
        self.source_size
    }

    /// Whether this session holds stages A to F″ for `options` (only Geometry, Scale,
    /// Smoothness, corner and guide edits, stacking and the seam filler differ).
    pub fn reusable(&self, options: &Options) -> bool {
        let options = self.budgeted(options);
        SessionKey::of(&options, self.source_size).resolved(&self.signature, &options) == self.key
    }

    /// `options` within the budget of HQ off for this session's image ([`Options::budgeted`]).
    fn budgeted(&self, options: &Options) -> Options {
        options.budgeted(analyzed_pixels(self.source_size, options))
    }

    /// Stages G to J: trace the boundaries and write the SVG. `options` must be
    /// [`Session::reusable`] (else the result is that of the session's own settings for
    /// stages A to F″).
    ///
    /// # Errors
    /// Returns [`Error`] for invalid options.
    pub fn trace(
        &self,
        options: &Options,
        cracks: bool,
        clock: &mut dyn FnMut() -> f64,
    ) -> Result<(Output, Trace), Error> {
        let options = self.budgeted(&options.validated()?);
        if let Some(p) = &self.pixel {
            return Ok(self.trace_pixel_art(p, &options, clock));
        }
        let options = match self.reduction {
            Some(r) => r.edits_to_reduced(&options),
            None => options,
        };
        let mut trace = Trace { timings: self.timings.clone(), ..Trace::default() };
        trace.edge_points = self.edges.points.len() as u32;
        trace.memory_estimate = self.memory_estimate;
        let start = clock();
        let image = &self.image;
        let edits = guide::Guides::new(&options.disabled_guides, &options.forced_guides);
        // Overlays of stage F′ turned on or off by the guide edits: the label map and the
        // topology are built again from the map before the repair (§8.2).
        let applied: Vec<bool> = self.repair.overlays.iter().map(|o| !o.disabled(&edits)).collect();
        // Small regions under the perception scale merge with their neighbor (§3.5 point 3): on a
        // copy of the map, then the topology is built again.
        let merges = self.small.merges(f64::from(options.scale()));
        let relabeled = (applied != self.applied || !merges.is_empty()).then(|| {
            let mut q = self.quantized.clone();
            if applied != self.applied {
                q.labels.clone_from(&self.base_labels);
                self.repair.apply(&mut q.labels, &edits);
            }
            for &(i, l) in &merges {
                q.labels[i as usize] = l;
            }
            q
        });
        let quantized = relabeled.as_ref().unwrap_or(&self.quantized);
        // A drawing (few chains) keeps every edge as it is (§9.5).
        let classes = options
            .relevance_classes()
            .filter(|_| !self.relevance.sparse)
            .map(|settings| self.class_inputs(settings));
        let min_area = f64::from(options.min_area());
        let detail = classes.filter(|c| c.settings.merge > 0.0 && !c.relevance.sparse).map(|c| {
            let s = c.settings;
            [s.min, s.detail, s.loosen, s.merge, min_area].map(f64::to_bits)
        });
        let key = TopologyKey { applied: applied.clone(), merges: merges.clone(), cracks, detail };
        let (cached, with_detail_merges) = self.cached_topology(quantized, key, classes.as_ref(), min_area);
        let quantized = with_detail_merges.as_ref().unwrap_or(quantized);
        let topology = &cached.topology;
        let mut laps = Vec::new();
        let (svg, corners, mut association) = planar::trace_topology(
            topology,
            quantized,
            Some(&self.detections.arena),
            options.experimental.busy.then_some(&self.busy),
            classes,
            &options,
            &fit_params(&options),
            Some(&mut self.memo.borrow_mut()),
            &mut laps,
            clock,
        );
        self.memo.borrow_mut().rotate();
        trace.timings.push(("tracing", clock() - start));
        trace.timings.extend(laps);
        let mut corners = corners;
        // The blobs that inserted a region are followed; the joined strokes are guides of their own.
        for (o, &on) in self.repair.overlays.iter().zip(&applied) {
            if let (Some(k), true) = (o.guide, on) {
                association.followed.push(k);
            }
            corners.guides.extend(o.guide(&edits));
        }
        association.detail_merged = cached.detail_merges.len() as u64;
        association.followed.sort_unstable();
        association.followed.dedup();
        self.followed.borrow_mut().clone_from(&association.followed);
        *self.classes.borrow_mut() = classes.map(|c| c.settings);
        let r = self.repair.stats;
        let small = merges.len() as u64;
        association.repair =
            [u64::from(r.strokes), u64::from(r.blobs), u64::from(r.blends), u64::from(r.pixels), small];
        let raster =
            self.detections.arena.export(&edits, &corners.guides, &association.followed, MAX_RASTER_GUIDES);
        corners.guides.extend(raster);
        trace.association = association;
        trace.detections = self.detections.stats;
        let stats = Stats {
            width: image.width(),
            height: image.height(),
            path_count: svg.matches("<path").count() as u32,
            bytes: svg.len() as u32,
            corners: corners.total,
            sharp_corners: corners.sharp,
            pixel_art: false,
            memory_pixels: self.memory_pixels,
        };
        let mut output = Output {
            svg,
            stats,
            palette: Some(self.quantized.info.clone()),
            corners: corners.list,
            guides: corners.guides,
        };
        if let Some(r) = self.reduction {
            r.result_to_source(&mut output);
        }
        Ok((output, trace))
    }
}

/// Stages A to D on `source`, reduced to the pixel cap of `options` when it is above. Pixel art:
/// on the image of one pixel per cell, with the settings of [`pixel_mode`].
#[allow(clippy::too_many_lines)] // the stages in order, each a few lines
fn raster_stages(source: &RgbaImage, options: &Options, clock: &mut dyn FnMut() -> f64) -> RasterStages {
    #[cfg(test)]
    tests::RASTER_RUNS.with(|n| n.set(n.get() + 1));
    let source_size = (source.width(), source.height());
    let start = clock();
    let cells = pixel::cells(source, options);
    let pixel_lap = clock() - start;
    let (source, options) = match &cells {
        Some(c) => (&c.image, pixel_mode(options)),
        None => (source, options.clone()),
    };
    // Above the pixel cap, everything runs on the reduced image (§12.5).
    let reduced = raster::resample::reduced_size(
        source.width(),
        source.height(),
        options.pixel_cap_for(source.width(), source.height()),
    )
    .map(|(w, h)| (raster::resample::reduce(source, w, h), Reduction::new(source, w, h)));
    let reduction = reduced.as_ref().map(|r| r.1);
    let pre = &options.preprocessing;
    let det = &options.detection;
    let image = reduced.as_ref().map_or(source, |r| &r.0);
    let mut timings = analysis::Timings::new();
    let mut last = clock();
    let mut lap = |name: &'static str, timings: &mut analysis::Timings, clock: &mut dyn FnMut() -> f64| {
        let now = clock();
        timings.push((name, now - last));
        last = now;
    };
    // Stage A on the source image: the noise is measured before the clean-up (§4.3); the stages
    // after it read the prepared image, blurred for the edges when their input says so (docs/UI.md
    // §3.2).
    // The laps inside the stages are listed after the stages, under their stage's name.
    let mut inner = analysis::Timings::new();
    if cells.is_some() {
        inner.push(("analysis: pixel art", pixel_lap));
    }
    let (mut analysis, laps) = analyze(source, image, reduction.is_some(), pre, clock);
    inner.extend(laps.into_iter().map(|(k, t)| (sub_lap("analysis", k), t)));
    let signature = raster::cleanup::Signature::of(&analysis, image, cells.is_some(), &options);
    lap("analysis", &mut timings, clock);
    // The linear chain (research 14): the clean-up at the strength decided from the signature,
    // which every later stage reads, with the noise model of the image before it.
    let prepared = denoise::denoise(image, signature.strength(&options));
    lap("clean-up", &mut timings, clock);
    let base = prepared.as_ref();
    let blur = options.detection.edges.input.blur;
    let blurred = (blur > 0.0).then(|| raster::gauss::blur_image(base.unwrap_or(image), f64::from(blur)));
    let input = blurred.as_ref().or(base);
    let mut input_analysis = input.map(|input| input_analysis(input, &analysis));
    // The noise the clean-up left, predicted from its strength (research 14 §8 item 6).
    if prepared.is_some()
        && options.experimental.residual_noise
        && let Some(a) = input_analysis.as_mut()
    {
        a.noise = raster::cleanup::residual_noise(&a.noise, signature.strength(&options));
    }
    let input_image = input.unwrap_or(image);
    let read = input_analysis.as_ref().unwrap_or(&analysis);
    // Thin strokes (Steger): a Shapes analysis, which the topology repair reads (§8.2); turning
    // the repair off does not remove it (research/14-linear-chain.md §1.4).
    let config = edges::EdgeConfig {
        ridges: det.strokes,
        erf: options.experimental.erf,
        local_thresholds: det.edges.local_thresholds,
        threshold_factor: f64::from(det.edges.threshold_factor()),
        // The linear chain: a cleaned image has its own tables (research 14 §8 item 5).
        tables: if prepared.is_some() && options.experimental.cleaned_tables {
            calib::Tables::calibrated_cleaned()
        } else {
            calib::Tables::calibrated()
        },
        ..edges::EdgeConfig::default()
    };
    let (edges, laps) = edges::detect(input_image, read, &config, clock);
    let busy = edges::busy::Busy::new(&edges.points, image.width(), image.height());
    inner.extend(laps.into_iter().map(|(k, t)| (sub_lap("edges", k), t)));
    // The relevance cues of the chains (§7.4): the ¼ level (the halvings of L are the blobs'
    // too) and its edges, then the measured cues, while the smoothed planes are alive.
    let start = clock();
    let alpha = read.info.transparent.then(|| raster::oklab::alpha_plane(input_image));
    let (halved_l, others) = edges::coarse::quarter_planes(&read.oklab, alpha.as_ref());
    let coarse = match halved_l.get(edges::coarse::LEVELS - 1) {
        Some(l) => {
            let channels: Vec<&raster::Plane<f32>> = std::iter::once(l).chain(&others).collect();
            edges::coarse::Coarse::detect(&channels, edges::coarse::LEVELS, config.delta_e_min)
        }
        None => edges::coarse::Coarse::default(),
    };
    drop(others);
    let mid = clock();
    inner.push(("edges: coarse", mid - start));
    let cues = relevance::cues::measure(&edges, &read.smoothed, alpha.as_ref(), &coarse);
    drop((coarse, alpha));
    inner.push(("edges: cues", clock() - mid));
    lap("edges", &mut timings, clock);
    // Stage D: the raster guides.
    let config = detect::DetectConfig {
        shapes: det.shapes.enabled,
        blobs: det.strokes,
        tables: config.tables.clone(),
        ..detect::DetectConfig::default()
    };
    let (raw, _) = detect::detect_with_levels(input_image, read, &edges, &config, &halved_l, &mut || 0.0);
    drop(halved_l);
    lap("detect", &mut timings, clock);
    // The association reads the colors, not the smoothed planes: free them.
    analysis.smoothed = [0, 1, 2].map(|_| raster::Plane::new(0, 0, 0.0));
    let image = match reduced {
        Some((image, _)) => image,
        None => source.clone(),
    };
    RasterStages {
        image,
        reduction,
        analysis,
        edges,
        busy,
        cues,
        raw,
        laps: timings,
        inner,
        pixel: cells,
        source_size,
        signature,
        prepared,
    }
}

/// The strength of the Preparation clean-up for `signature` with the settings `o`, and on
/// automatic.
fn clean_strengths(signature: &raster::cleanup::Signature, o: &Options) -> [f32; 2] {
    let mut auto = o.clone();
    auto.preprocessing.clean_strength = None;
    [signature.strength(o), signature.strength(&auto)]
}

/// The settings of pixel art (docs/ALGORITHM.md §4.1): the stages run on the cells, which have
/// no compression artifacts to clean, no base shapes, no thin strokes and nothing to repair.
fn pixel_mode(options: &Options) -> Options {
    let mut o = options.clone();
    o.denoise = Some(0.0);
    o.size_ratio = None;
    o.detection.shapes.enabled = false;
    o.detection.strokes = false;
    o.experimental.repair = false;
    o
}

/// The planes of `input`, an image derived from the one `analysis` measured (its clean-up, or a
/// blur), with the noise model and classification of `analysis` (they set the thresholds).
fn input_analysis(input: &RgbaImage, analysis: &analysis::Analysis) -> analysis::Analysis {
    let mut a = analysis::analyze_classified(input, analysis.info.clone(), false, &mut || 0.0).0;
    a.noise = analysis.noise.clone();
    a
}

/// What the edge detection reads when it reads the cleaned image (docs/UI.md §9.3), for the
/// measurement harnesses: the clean-up of `image` at `strength`, and its planes with the noise
/// model of `analysis` (measured on `image`). `None`: the clean-up changed nothing.
pub fn cleaned_reading(
    image: &RgbaImage,
    analysis: &analysis::Analysis,
    strength: f32,
) -> Option<(RgbaImage, analysis::Analysis)> {
    let cleaned = denoise::denoise(image, strength)?;
    let a = input_analysis(&cleaned, analysis);
    Some((cleaned, a))
}

/// The clean-up of the pre-processing at `strength` (0..=1; `None`: it changed nothing), for the
/// measurement harnesses (docs/research/14-linear-chain.md).
pub fn clean_up(image: &RgbaImage, strength: f32) -> Option<RgbaImage> {
    denoise::denoise(image, strength)
}

/// The palette's own smoothing (§20): Detail's, raised by the `vetoed_smoothing` experiment on an
/// image whose noise at mid gray the two-level noise vetoed, while it is automatic.
fn palette_smoothing(options: &Options, signature: &raster::cleanup::Signature) -> f32 {
    let base = options.denoise_strength();
    match options.experimental.vetoed_smoothing {
        Some(k) if options.denoise.is_none() && signature.vetoed() => (base + k).min(1.0),
        _ => base,
    }
}

/// \[taste] Widest thin stroke the guard protects (px): the repair's widest stroke (§8.2).
const GUARD_MAX_WIDTH: f32 = 3.0;
/// \[calibration] The guard marks the pixels within this many px of a stroke's center points: a
/// posterized one-pixel line falls beside its center as often as on it (research 15 §9.4: sailboat
/// rigging recall at Detail 0.2, 0.58 with the centers alone, 0.69 with their neighbors).
const GUARD_REACH: i64 = 1;

/// The pixels at most [`GUARD_REACH`] from a center point of a significant thin stroke of `ridges` (a contrario
/// −log₁₀ NFA ≥ 0, research 15 §2; median width at most [`GUARD_MAX_WIDTH`]) in `image`'s
/// frame: the thin-structure guard of the palette (research 15 §7 item 4).
fn stroke_guard(ridges: &edges::steger::Ridges, image: &RgbaImage) -> Vec<bool> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut out = vec![false; w * h];
    for (&(start, len, _), &sig) in ridges.chains.iter().zip(&ridges.significance) {
        let range = start as usize..(start + len) as usize;
        let mut widths: Vec<f32> = ridges.width[range.clone()].to_vec();
        widths.sort_by(f32::total_cmp);
        if sig < 0.0 || widths[widths.len() / 2] > GUARD_MAX_WIDTH {
            continue;
        }
        for k in range {
            let (x, y) = (ridges.x[k], ridges.y[k]);
            for dy in -GUARD_REACH..=GUARD_REACH {
                for dx in -GUARD_REACH..=GUARD_REACH {
                    let (xx, yy) = (x.floor() as i64 + dx, y.floor() as i64 + dy);
                    if xx >= 0 && yy >= 0 && (xx as usize) < w && (yy as usize) < h {
                        out[yy as usize * w + xx as usize] = true;
                    }
                }
            }
        }
    }
    out
}

/// \[taste] Share of an edge chain's points on the guard (§8.1) for the chain to be a stroke's flank.
const HATCHING_SHARE: f64 = 0.5;

/// The hatching cue of the tracing by relevance (research 15 §7, item 5): an edge chain that
/// runs along a significant thin stroke (half its points on the stroke guard) is a flank of a
/// drawn line, kept (full relevance; the guard of the graphics alone only keeps a chain out of the
/// detail class, which a drawing does not have).
fn hatching_cue(relevance: &mut trace::classes::Relevance, edges: &edges::Edges, image: &RgbaImage) {
    let guard = stroke_guard(&edges.ridges, image);
    let w = image.width() as usize;
    let h = image.height() as usize;
    let n = relevance.guarded.len();
    let (mut on, mut all) = (vec![0u32; n], vec![0u32; n]);
    let p = &edges.points;
    for i in 0..p.len() {
        let c = p.chain[i] as usize;
        if c >= n {
            continue;
        }
        all[c] += 1;
        let (x, y) = (p.x[i], p.y[i]);
        if x >= 0.0 && y >= 0.0 && (x as usize) < w && (y as usize) < h && guard[y as usize * w + x as usize]
        {
            on[c] += 1;
        }
    }
    for c in 0..n {
        if all[c] > 0 && f64::from(on[c]) >= HATCHING_SHARE * f64::from(all[c]) {
            relevance.guarded[c] = true;
            relevance.score[c] = 1.0;
        }
    }
}

/// The signature the Preparation clean-up's strength is decided from, for `source` with the
/// settings `options`, measured as the raster stages measure it (pixel art on the full-size
/// input, then the classification and the noise model at the size analyzed), for the measurement
/// harnesses (docs/research/14-linear-chain.md §8 item 3).
pub fn clean_up_signature(source: &RgbaImage, options: &Options) -> raster::cleanup::Signature {
    let cells = pixel::cells(source, options);
    let (source, options) = match &cells {
        Some(c) => (&c.image, pixel_mode(options)),
        None => (source, options.clone()),
    };
    let reduced = raster::resample::reduced_size(
        source.width(),
        source.height(),
        options.pixel_cap_for(source.width(), source.height()),
    )
    .map(|(w, h)| raster::resample::reduce(source, w, h));
    let image = reduced.as_ref().unwrap_or(source);
    let (analysis, _) = analyze(source, image, reduced.is_some(), &options.preprocessing, &mut || 0.0);
    raster::cleanup::Signature::of(&analysis, image, cells.is_some(), &options)
}

/// The base shapes of `arena` kept as guides by the filter `shapes` (the blobs belong to the
/// thin strokes and spots, and are kept).
fn filter_shapes(arena: &detect::Arena, shapes: &options::BaseShapes) -> detect::Arena {
    if !shapes.enabled {
        return detect::Arena {
            guides: arena.guides.iter().filter(|g| g.kind == detect::Kind::Blob).cloned().collect(),
            fusions: arena.fusions,
        };
    }
    if *shapes == options::BaseShapes::default() {
        return arena.clone();
    }
    detect::Arena {
        guides: arena.guides.iter().filter(|g| shape_kept(g, shapes)).cloned().collect(),
        fusions: arena.fusions,
    }
}

/// Whether the filter `shapes` keeps the raster guide `g`.
fn shape_kept(g: &detect::RasterGuide, shapes: &options::BaseShapes) -> bool {
    let k = &shapes.kinds;
    let kind = match g.kind {
        detect::Kind::Blob => return true,
        detect::Kind::Junction => return shapes.enabled && k.junction,
        detect::Kind::Segment => k.segment,
        detect::Kind::Arc => k.arc,
        detect::Kind::Circle => k.circle,
        detect::Kind::Ellipse => k.ellipse,
    };
    shapes.enabled && kind && g.significance >= f64::from(shapes.min_significance)
}

/// Stages A–B of `image`, which is `source` or, when `reduced`, its reduction: the
/// classification is then that of the original (a JPEG's block grid does not survive the
/// reduction, nor does a pixel-art grid). The filters `pre` override the classification and
/// scale the noise model.
fn analyze(
    source: &RgbaImage,
    image: &RgbaImage,
    reduced: bool,
    pre: &options::Preprocessing,
    clock: &mut dyn FnMut() -> f64,
) -> (analysis::Analysis, analysis::Timings) {
    let start = clock();
    let mut info =
        if reduced { raster::classify::classify(source) } else { raster::classify::classify(image) };
    let mut laps = if reduced { Vec::new() } else { vec![("classify", clock() - start)] };
    info.jpeg = pre.jpeg.unwrap_or(info.jpeg);
    let (mut analysis, more) = analysis::analyze_classified(image, info, false, clock);
    laps.extend(more);
    if let Some(k) = pre.noise_scale.filter(|k| k.to_bits() != 1.0f32.to_bits()) {
        analysis.noise = analysis.noise.scaled(f64::from(k));
    }
    (analysis, laps)
}

/// An image analyzed at a reduced size (§12.5): the factors from the reduced image's pixels to
/// the original's, and the original's size.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reduction {
    kx: f64,
    ky: f64,
    width: u32,
    height: u32,
    reduced: (u32, u32),
}

impl Reduction {
    fn new(image: &RgbaImage, w: u32, h: u32) -> Self {
        Reduction {
            kx: f64::from(image.width()) / f64::from(w),
            ky: f64::from(image.height()) / f64::from(h),
            width: image.width(),
            height: image.height(),
            reduced: (w, h),
        }
    }

    /// The edits of `o`, stored in the original's pixels, in the reduced image's.
    fn edits_to_reduced(self, o: &Options) -> Options {
        let mut o = o.clone();
        let k = (self.kx * self.ky).sqrt();
        for e in &mut o.corners.edits {
            e.x = (f64::from(e.x) / self.kx) as f32;
            e.y = (f64::from(e.y) / self.ky) as f32;
            e.radius = e.radius.map(|r| (f64::from(r) / k) as f32);
        }
        for g in o.disabled_guides.iter_mut().chain(&mut o.forced_guides) {
            g.x = (f64::from(g.x) / self.kx) as f32;
            g.y = (f64::from(g.y) / self.ky) as f32;
        }
        o
    }

    /// The result of the reduced image at the original's size: the SVG keeps its coordinates
    /// under a view box of the reduced size, the corners and guides are scaled.
    fn result_to_source(self, out: &mut Output) {
        let (w, h) = self.reduced;
        let from = format!(r#"width="{w}" height="{h}">"#);
        let to = format!(r#"width="{}" height="{}" preserveAspectRatio="none">"#, self.width, self.height);
        out.svg = out.svg.replacen(&from, &to, 1);
        out.stats.width = self.width;
        out.stats.height = self.height;
        out.stats.bytes = out.svg.len() as u32;
        let (kx, ky) = (self.kx as f32, self.ky as f32);
        let k = (self.kx * self.ky).sqrt() as f32;
        for c in &mut out.corners {
            c.x *= kx;
            c.y *= ky;
            c.radius *= k;
            c.max_radius *= k;
        }
        for g in &mut out.guides {
            g.x *= kx;
            g.y *= ky;
            g.d = guide::scale_path(&g.d, self.kx, self.ky);
        }
    }
}

/// Name of the lap `name` inside `stage` (the names are static: one per known pair).
fn sub_lap(stage: &str, name: &'static str) -> &'static str {
    match (stage, name) {
        ("analysis", "classify") => "analysis: classify",
        ("analysis", "oklab") => "analysis: oklab",
        ("analysis", "noise") => "analysis: noise",
        ("analysis", "smooth") => "analysis: smooth",
        ("analysis", "pyramid") => "analysis: pyramid",
        ("edges", "tensor") => "edges: tensor",
        ("edges", "chain") => "edges: chain",
        ("edges", "points") => "edges: points",
        ("edges", "ridges") => "edges: ridges",
        _ => name,
    }
}

/// The pixels analyzed for a source of `size`: up to the pixel cap.
fn analyzed_pixels((w, h): (u32, u32), o: &Options) -> u64 {
    (u64::from(w) * u64::from(h)).min(o.pixel_cap_for(w, h))
}

/// Curve fitting settings derived from the user options.
fn fit_params(o: &Options) -> fit::FitParams {
    // The tolerance part of Detail: 0 → 1.25 px tolerance, 1 → 0.35 px.
    let detail = o.detail_parts()[2];
    let tolerance = (0.35 + f64::from(1.0 - detail) * 0.9).max(0.1);
    // Scale 0..1 → up to 2 % of the size of a line, arc or shape.
    let relative = 0.02 * f64::from(o.scale());
    fit::FitParams { tolerance, arc_tol: fit::arc_tolerance(f64::from(o.geometry())), plain: false, relative }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn two_color_square() -> RgbaImage {
        // 32x32 white image with a 16x16 red square in the middle.
        let (w, h) = (32u32, 32u32);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = (8..24).contains(&x) && (8..24).contains(&y);
                data.extend_from_slice(if inside { &[220, 20, 20, 255] } else { &[255, 255, 255, 255] });
            }
        }
        RgbaImage::new(w, h, data).expect("valid buffer")
    }

    #[test]
    fn produces_svg_with_paths() {
        let out = vectorize(&two_color_square(), &Options::default()).expect("vectorize");
        assert!(out.svg.contains("<svg"));
        assert!(out.stats.path_count >= 1, "stats: {:?}", out.stats);
        assert_eq!((out.stats.width, out.stats.height), (32, 32));
    }

    #[test]
    fn band_boundaries_of_a_gradient_get_no_geometry() {
        // A red→yellow ramp across 160 px (quantized into vertical bands with straight
        // boundaries) and a sharp black square: only the square's sides are line guides.
        let (w, h) = (160u32, 80u32);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let square = (20..50).contains(&x) && (25..55).contains(&y);
                let g = (60.0 + 180.0 * f64::from(x) / f64::from(w - 1)).round() as u8;
                let px: [u8; 4] = if square { [10, 10, 10, 255] } else { [230, g, 40, 255] };
                data.extend_from_slice(&px);
            }
        }
        let image = RgbaImage::new(w, h, data).expect("valid buffer");
        let options = Options { detail: 1.0, denoise: Some(0.0), max_colors: 8, ..Options::default() };
        let out = vectorize(&image, &options).expect("vectorize");
        assert!(out.svg.matches("<path").count() > 5, "bands expected: {}", out.stats.path_count);
        let lines: Vec<&guide::Guide> =
            out.guides.iter().filter(|g| g.kind == guide::GuideKind::Line).collect();
        assert!(!lines.is_empty(), "the square's sides are lines");
        for g in &lines {
            let on_square = (19.0..=51.0).contains(&g.x) && (24.0..=56.0).contains(&g.y);
            assert!(on_square, "line guide on a band boundary at ({}, {})", g.x, g.y);
        }
    }

    #[test]
    fn a_session_traces_again_like_a_new_vectorization() {
        // §14.6: stages A–F″ kept, G–J run again with other Geometry / Scale settings.
        let image = two_color_square();
        let first = Options::default();
        let session = Session::new(&image, &first, &mut || 0.0).expect("session");
        for o in [
            Options { geometry: Some(0.9), scale: Some(0.7), ..Options::default() },
            Options { smoothness: Some(0.1), ..Options::default() },
        ] {
            assert!(session.reusable(&o));
            let again = session.trace(&o, false, &mut || 0.0).expect("trace").0;
            assert_eq!(again.svg, vectorize(&image, &o).expect("vectorize").svg);
        }
        assert!(!session.reusable(&Options { detail: 0.9, ..Options::default() }));
    }

    #[test]
    fn neither_the_memo_bound_nor_the_kept_topology_changes_a_tracing() {
        // A scene with small regions (merged by Scale) and several shapes; each tracing of one
        // session, its memo bounded to almost nothing or to a few spans, gives the bits of a
        // new vectorization, whatever topology the tracing before it kept.
        let image = synth::random::scene(21, 400, 300, 12, &synth::random::ALL_KINDS).image();
        let sequence = [
            Options::default(),
            Options { scale: Some(0.0), ..Options::default() },
            Options { geometry: Some(0.9), scale: Some(0.7), ..Options::default() },
            Options::default(),
            Options { smoothness: Some(0.1), ..Options::default() },
        ];
        let fresh: Vec<String> =
            sequence.iter().map(|o| vectorize(&image, o).expect("vectorize").svg).collect();
        for budget in [0, 64 << 10] {
            let session = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
            session.set_memo_budget(budget);
            for (o, svg) in sequence.iter().zip(&fresh) {
                assert!(session.reusable(o));
                assert_eq!(&session.trace(o, false, &mut || 0.0).expect("trace").0.svg, svg);
                assert!(session.memo.borrow().bytes() <= budget);
            }
        }
    }

    std::thread_local! {
        /// Memory budget and smallest cap of a reduction for memory, in place of the engine's.
        pub(super) static MEMORY_LIMITS: std::cell::Cell<Option<(u64, u64)>> = const { std::cell::Cell::new(None) };
        /// How many times the raster stages ran on this thread.
        pub(super) static RASTER_RUNS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn above_the_memory_budget_the_image_is_processed_smaller() {
        let image = synth::random::scene(5, 400, 300, 12, &synth::random::ALL_KINDS).image();
        let options = Options::default();
        let full = vectorize(&image, &options).expect("vectorize");
        assert_eq!(full.stats.memory_pixels, 0);
        let session = Session::new(&image, &options, &mut || 0.0).expect("session");
        let estimate = session.memory_estimate;
        // A budget of half the estimate: the image is reduced, the same way each time, and the
        // result is that of the cap chosen.
        MEMORY_LIMITS.with(|l| l.set(Some((estimate / 2, 1 << 16))));
        let reduced = vectorize(&image, &options).expect("vectorize");
        let again = vectorize(&image, &options).expect("vectorize");
        let pixels = reduced.stats.memory_pixels;
        assert!(pixels > 0 && pixels < 400 * 300, "{pixels} pixels");
        assert_eq!(reduced.svg, again.svg);
        assert_eq!((reduced.stats.width, reduced.stats.height), (400, 300));
        let session = Session::new(&image, &options, &mut || 0.0).expect("session");
        // Smaller, though not always within the budget: no reduction goes under the smallest cap.
        assert!(session.memory_estimate < estimate, "{} ≥ {estimate}", session.memory_estimate);
        // A session reduced for memory is kept for options that do not change its stages.
        assert!(session.reusable(&Options { geometry: Some(0.9), ..options.clone() }));
        MEMORY_LIMITS.with(|l| l.set(None));
    }

    #[test]
    fn above_the_pixel_cap_the_result_is_scaled_back() {
        // 512 × 512 with a red rectangle; analyzed at 256 × 256 (cap 2¹⁶ px).
        let (w, h) = (512u32, 512u32);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = (128..384).contains(&x) && (96..288).contains(&y);
                data.extend_from_slice(if inside { &[220, 20, 20, 255] } else { &[255, 255, 255, 255] });
            }
        }
        let image = RgbaImage::new(w, h, data).expect("valid buffer");
        let options = Options { max_pixels: 1 << 16, ..Options::default() };
        let out = vectorize(&image, &options).expect("vectorize");
        assert!(
            out.svg.contains(r#"viewBox="0 0 256 256" width="512" height="512" preserveAspectRatio="none""#),
            "{}",
            &out.svg[..200]
        );
        assert_eq!((out.stats.width, out.stats.height), (512, 512));
        // The square's corners, in the original's pixels.
        assert!(out.corners.len() >= 4, "{} corners", out.corners.len());
        for c in &out.corners {
            let near = |v: f32, a: f32, b: f32| (v - a).abs() < 1.5 || (v - b).abs() < 1.5;
            assert!(near(c.x, 128.0, 384.0) && near(c.y, 96.0, 288.0), "corner at ({}, {})", c.x, c.y);
        }
        // An edit made at the original's scale reaches its corner.
        let edit = CornerEdit { x: 384.0, y: 288.0, sharp: false, radius: Some(20.0) };
        let edited = Options { corners: Corners { edits: vec![edit], ..Corners::default() }, ..options };
        let out = vectorize(&image, &edited).expect("vectorize");
        let c = out.corners.iter().find(|c| c.edited).expect("edited corner");
        assert!(!c.sharp && (c.radius - 20.0).abs() < 1.0, "{c:?}");
    }

    #[test]
    fn a_size_ratio_reduces_the_image_and_keeps_the_svg_size() {
        let o = |r: Option<f32>, max_pixels: u32| Options { size_ratio: r, max_pixels, ..Options::default() };
        // The cap follows the image's own size; Full size lifts the default cap; an explicit cap
        // still lowers it; never below 256 × 256.
        assert_eq!(o(Some(0.5), 0).pixel_cap_for(1000, 800), 200_000);
        assert_eq!(o(Some(0.75), 0).pixel_cap_for(1000, 800), 450_000);
        assert_eq!(o(Some(1.0), 0).pixel_cap_for(4000, 3000), 12_000_000);
        assert_eq!(o(Some(1.0), 1 << 20).pixel_cap_for(4000, 3000), 1 << 20);
        assert_eq!(o(Some(0.25), 0).pixel_cap_for(600, 400), u64::from(options::MIN_PIXEL_CAP));
        assert_eq!(o(None, 0).pixel_cap_for(4000, 3000), options::PIXEL_CAP);
        for bad in [0.0, -0.5, 1.5, f32::NAN] {
            assert!(o(Some(bad), 0).validated().is_err(), "{bad}");
        }
        let (w, h) = (600u32, 480u32);
        let data =
            (0..w * h).flat_map(|i| if (i % w) < 300 { [200, 30, 30, 255] } else { [250, 250, 250, 255] });
        let image = RgbaImage::new(w, h, data.collect()).expect("valid buffer");
        let out = vectorize(&image, &o(Some(0.5), 0)).expect("vectorize");
        assert!(out.svg.contains(r#"viewBox="0 0 300 240" width="600" height="480""#), "{}", &out.svg[..200]);
        assert_eq!((out.stats.width, out.stats.height), (600, 480));
        // Full size of an image under the cap is the automatic choice: the same session.
        let session = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
        assert!(session.reusable(&o(Some(1.0), 0)));
        assert!(!session.reusable(&o(Some(0.5), 0)));
    }

    /// A 120 × 90 scene: a dark disc, a red square and a thin dark line on a light gradient, with
    /// a little deterministic noise.
    fn scene() -> RgbaImage {
        let (w, h) = (120u32, 90u32);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        let mut seed = 777u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let n = ((seed >> 16) % 5) as i32 - 2;
                let (dx, dy) = (f64::from(x) - 35.0, f64::from(y) - 40.0);
                let px: [i32; 3] = if dx * dx + dy * dy < 400.0 {
                    [30, 40, 90]
                } else if (70..100).contains(&x) && (20..50).contains(&y) {
                    [210, 30, 30]
                } else if y == 70 && (10..110).contains(&x) {
                    [20, 20, 20]
                } else {
                    let g = 180 + (x as i32) / 3;
                    [g, g, 200]
                };
                data.extend(px.iter().map(|&v| (v + n).clamp(0, 255) as u8));
                data.push(255);
            }
        }
        RgbaImage::new(w, h, data).expect("valid buffer")
    }

    #[test]
    fn the_size_grows_with_detail() {
        let image = scene();
        let bytes = |detail: f32| {
            vectorize(&image, &Options { detail, ..Options::default() }).expect("vectorize").stats.bytes
        };
        let sizes: Vec<u32> = [0.0, 0.3, 0.6, 1.0].into_iter().map(bytes).collect();
        assert!(sizes.windows(2).all(|w| w[0] <= w[1]), "{sizes:?}");
    }

    fn session(o: &Options) -> Session {
        Session::new(&scene(), o, &mut || 0.0).expect("session")
    }

    #[test]
    fn automatic_settings_are_the_engine_defaults() {
        // Every filter on automatic, or set by hand to the value the engine resolves: the same bits.
        let image = scene();
        let auto = vectorize(&image, &Options::default()).expect("vectorize").svg;
        let explicit = Options {
            denoise: Some(Options::default().denoise_strength()),
            smoothness: Some(Options::default().smoothness()),
            min_area_px: Some(Options::default().min_area()),
            geometry: Some(Options::default().geometry()),
            scale: Some(Options::default().scale()),
            preprocessing: Preprocessing {
                jpeg: Some(false),
                noise_scale: Some(1.0),
                ..Preprocessing::default()
            },
            detection: Detection {
                edges: EdgeDetection { threshold: Some(1.0), ..EdgeDetection::default() },
                ..Detection::default()
            },
            ..Options::default()
        };
        assert_eq!(vectorize(&image, &explicit).expect("vectorize").svg, auto);
    }

    #[test]
    fn input_and_noise_overrides_reach_the_analysis() {
        let pre = |p: Preprocessing| Options { preprocessing: p, ..Options::default() };
        let auto = session(&Options::default()).analysis_report();
        assert!(!auto.jpeg);
        let jpeg =
            session(&pre(Preprocessing { jpeg: Some(true), ..Preprocessing::default() })).analysis_report();
        assert!(jpeg.jpeg && jpeg.noise.floor > auto.noise.floor, "JPEG floor");
        let noisy = session(&pre(Preprocessing { noise_scale: Some(2.0), ..Preprocessing::default() }))
            .analysis_report();
        assert!((noisy.noise.floor - 2.0 * auto.noise.floor).abs() < 1e-9);
        assert!(noisy.noise.channels[0].mean > 1.5 * auto.noise.channels[0].mean);
        assert!(noisy.edges.points <= auto.edges.points);
        let strict = session(&Options {
            detection: Detection {
                edges: EdgeDetection { threshold: Some(4.0), ..EdgeDetection::default() },
                ..Detection::default()
            },
            ..Options::default()
        })
        .analysis_report();
        assert!(strict.edges.threshold_scale > 3.9 * auto.edges.threshold_scale);
        assert!(strict.edges.points <= auto.edges.points);
    }

    #[test]
    fn pixel_art_detection_can_be_turned_off() {
        // A 10 × 8 sprite of 8 px cells: pixel art.
        let (cells, palette) = synth::pixel::sprite(10, 8, 4, 1);
        let up =
            synth::pixel::Upscale { cell: (8.0, 8.0), offset: (0.0, 0.0), drift: 0.0, blur: 0.0, noise: 0.0 };
        let (w, h) = (80u32, 64u32);
        let data = synth::pixel::render(&cells, 10, &palette, w, h, up, 1).data().to_vec();
        let image = RgbaImage::new(w, h, data).expect("valid buffer");
        let on = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
        let cell = |s: &Session| s.pixel_art().map(|p| p.fit.spec.cell_width);
        assert_eq!(cell(&on), Some(8.0));
        let o = Options {
            preprocessing: Preprocessing { pixel_art: PixelArtMode::Off, ..Preprocessing::default() },
            ..Options::default()
        };
        let off = Session::new(&image, &o, &mut || 0.0).expect("session");
        assert_eq!(cell(&off), None);
    }

    #[test]
    fn strokes_and_base_shapes_can_be_turned_off() {
        let auto = session(&Options::default());
        let r = auto.analysis_report();
        assert!(r.edges.ridges > 0, "the thin line is a stroke");
        let kept = |s: &Session, k: guide::GuideKind| {
            s.base_shapes()
                .shapes
                .iter()
                .filter(|b| b.kind == k && b.status != inspect::ShapeStatus::Dropped)
                .count()
        };
        assert!(kept(&auto, guide::GuideKind::Segment) > 0, "the square's sides");
        let pre = |d: Detection| Options { detection: d, ..Options::default() };
        let strokes = session(&pre(Detection { strokes: false, ..Detection::default() }));
        let r = strokes.analysis_report();
        assert_eq!((r.edges.ridges, r.edges.blobs), (0, 0));
        // The repair (a later stage) turned off leaves the thin strokes found.
        let mut no_repair = Options::default();
        no_repair.experimental.repair = false;
        assert_eq!(session(&no_repair).analysis_report().edges.ridges, auto.analysis_report().edges.ridges);
        let off = pre(Detection {
            shapes: BaseShapes { enabled: false, ..BaseShapes::default() },
            ..Detection::default()
        });
        let none = session(&off);
        assert_eq!(none.base_shapes().shapes.len(), 0);
        let out = vectorize(&scene(), &off).expect("vectorize");
        assert!(
            out.guides
                .iter()
                .all(|g| !matches!(g.kind, guide::GuideKind::Segment | guide::GuideKind::Junction))
        );
        // One kind off: its shapes are listed as dropped, and no longer offered as guides.
        let no_segments = pre(Detection {
            shapes: BaseShapes {
                kinds: ShapeKinds { segment: false, ..ShapeKinds::default() },
                ..BaseShapes::default()
            },
            ..Detection::default()
        });
        let s = session(&no_segments);
        assert_eq!(kept(&s, guide::GuideKind::Segment), 0);
        assert!(s.base_shapes().shapes.iter().any(|b| b.kind == guide::GuideKind::Segment));
        let out = vectorize(&scene(), &no_segments).expect("vectorize");
        assert!(out.guides.iter().all(|g| g.kind != guide::GuideKind::Segment));
        // A high minimum significance keeps fewer shapes.
        let strict = pre(Detection {
            shapes: BaseShapes { min_significance: 40.0, ..BaseShapes::default() },
            ..Detection::default()
        });
        let count = |s: &Session| s.analysis_report().shapes.iter().map(|c| c.kept).sum::<u32>();
        assert!(count(&session(&strict)) < count(&auto));
    }

    #[test]
    fn a_renewed_session_traces_like_a_new_one() {
        let image = scene();
        let pre = |d: Detection| Options { detection: d, ..Options::default() };
        let mut s = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
        for o in [
            pre(Detection {
                shapes: BaseShapes { min_significance: 20.0, ..BaseShapes::default() },
                ..Detection::default()
            }),
            Options { denoise: Some(0.0), ..Options::default() },
            Options { max_colors: 3, ..Options::default() },
            pre(Detection { strokes: false, ..Detection::default() }),
            pre(Detection {
                edges: EdgeDetection { input: ScriptInput { blur: 0.8 }, ..EdgeDetection::default() },
                ..Detection::default()
            }),
            Options::default(),
        ] {
            s = s.renew(&image, &o, &mut || 0.0).expect("renew");
            assert!(s.reusable(&o));
            let fresh = vectorize(&image, &o).expect("vectorize").svg;
            assert_eq!(s.trace(&o, false, &mut || 0.0).expect("trace").0.svg, fresh, "{o:?}");
        }
    }

    #[test]
    fn the_edge_detection_reads_its_own_input() {
        // A blurred input, blurrier edges.
        let with = |input: ScriptInput| {
            let edges = EdgeDetection { input, ..EdgeDetection::default() };
            session(&Options { detection: Detection { edges, ..Detection::default() }, ..Options::default() })
                .analysis_report()
        };
        let original = with(ScriptInput::default());
        let blurred = with(ScriptInput { blur: 2.0 });
        let p90 = |r: &inspect::AnalysisReport| r.blur.expect("edge points").p90;
        assert!(p90(&blurred) > p90(&original) + 0.5, "{} vs {}", p90(&blurred), p90(&original));
    }

    #[test]
    fn a_renewal_that_keeps_the_raster_stages_keeps_the_clean_up() {
        let image = noisy_discs(16);
        let other = Options { max_colors: 6, ..Options::default() };
        let renewed = Session::new(&image, &Options::default(), &mut || 0.0)
            .and_then(|s| s.renew(&image, &other, &mut || 0.0))
            .expect("session");
        assert_eq!(
            renewed.trace(&other, false, &mut || 0.0).expect("trace").0.svg,
            vectorize(&image, &other).expect("vectorize").svg
        );
        assert_eq!(renewed.timings.iter().filter(|t| t.0 == "clean-up").count(), 1);
        assert!(renewed.prepared.is_some());
    }

    /// A noisy picture: two discs on a gradient, with uniform noise of ±`amplitude` codes.
    fn noisy_discs(amplitude: i32) -> RgbaImage {
        let (w, h) = (160u32, 120u32);
        let mut seed = 4242u32;
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let d = |cx: f64, cy: f64| crate::num::math::hypot(f64::from(x) - cx, f64::from(y) - cy);
                let base: [i32; 3] = if d(50.0, 60.0) < 30.0 {
                    [40, 60, 150]
                } else if d(115.0, 55.0) < 25.0 {
                    [200, 60, 40]
                } else {
                    let g = 170 + x as i32 / 4;
                    [g, g, 190]
                };
                for v in base {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    let n = ((seed >> 16) % (2 * amplitude as u32 + 1)) as i32 - amplitude;
                    data.push((v + n).clamp(0, 255) as u8);
                }
                data.push(255);
            }
        }
        RgbaImage::new(w, h, data).expect("valid buffer")
    }

    #[test]
    fn the_linear_chain_leaves_a_sharp_drawing_as_it_is() {
        // Its clean-up's strength is 0: the prepared image is the analyzed one, bit for bit.
        let logo = synth::random::scene(3, 320, 240, 10, &synth::random::ALL_KINDS).image();
        let session = Session::new(&logo, &Options::default(), &mut || 0.0).expect("session");
        assert_eq!(session.analysis_report().cleanup.prepared_strength, 0.0);
        assert!(session.prepared.is_none());
        assert_eq!(session.edge_input().data(), session.image.data());
    }

    #[test]
    fn the_edges_read_the_prepared_image() {
        let image = noisy_discs(16);
        let report = |o: &Options| Session::new(&image, o, &mut || 0.0).expect("session").analysis_report();
        let mut uncleaned = Options::default();
        uncleaned.preprocessing.clean_strength = Some(0.0);
        let (before, after) = (report(&uncleaned), report(&Options::default()));
        assert_eq!(after.cleanup.prepared_strength, 0.7);
        assert!(after.cleanup.changed > 0.5, "{:?}", after.cleanup);
        assert!(
            after.edges.candidates < before.edges.candidates,
            "fewer edge candidates in the noise: {} → {}",
            before.edges.candidates,
            after.edges.candidates
        );
        // The prepared image is the Preparation's output and the edges' input.
        let session = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
        let prepared = session.layer(inspect::LayerKind::Cleaned).data;
        assert_eq!(session.edge_input().data(), &prepared[..]);
        assert_ne!(&prepared[..], image.data());
    }

    #[test]
    fn a_move_of_detail_inside_a_band_keeps_the_raster_stages() {
        let image = noisy_discs(16);
        let runs = || RASTER_RUNS.with(std::cell::Cell::get);
        let mut s = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
        let mut last = runs();
        // (detail, hq, raster stages run again)
        for (detail, hq, again) in [
            (0.5, false, false),
            (0.65, false, false),
            (0.7, false, true),
            (0.9, false, false),
            // HQ on, beyond the last band position: the same factor as the band.
            (0.9, true, false),
            (0.75, true, true),
            (0.6, true, true),
            (0.6, false, false),
        ] {
            let o = Options { detail, hq, ..Options::default() };
            s = s.renew(&image, &o, &mut || 0.0).expect("renew");
            assert_eq!(runs() > last, again, "detail {detail}, hq {hq}");
            assert_eq!(
                s.trace(&o, false, &mut || 0.0).expect("trace").0.svg,
                vectorize(&image, &o).expect("vectorize").svg,
                "detail {detail}, hq {hq}"
            );
            last = runs();
        }
        // A sharp drawing is never cleaned: no move of Detail runs its raster stages again.
        let logo = scene();
        let mut s = Session::new(&logo, &Options::default(), &mut || 0.0).expect("session");
        let before = runs();
        for detail in [0.1, 0.5, 0.95] {
            s = s.renew(&logo, &Options { detail, ..Options::default() }, &mut || 0.0).expect("renew");
        }
        assert_eq!(runs(), before);
    }

    /// `image` through a JPEG encoder at `quality`.
    fn jpeg(image: &RgbaImage, quality: u8) -> RgbaImage {
        let (w, h) = (image.width(), image.height());
        let rgb: Vec<u8> = image.data().as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        let mut bytes = Vec::new();
        ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
            .encode(&rgb, w, h, ::image::ExtendedColorType::Rgb8)
            .expect("encode");
        let decoded = ::image::load_from_memory(&bytes).expect("decode").to_rgba8();
        RgbaImage::new(w, h, decoded.into_raw()).expect("valid buffer")
    }

    #[test]
    fn the_clean_up_strength_follows_the_signature() {
        // research 14 §3.4: a sharp drawing is left as it is at every Detail; its JPEG and its noisy
        // version are cleaned at 0.7 at the default; pixel art never.
        let logo = synth::random::scene(3, 320, 240, 10, &synth::random::ALL_KINDS).image();
        let report = |image: &RgbaImage, o: &Options| {
            Session::new(image, o, &mut || 0.0).expect("session").analysis_report().cleanup
        };
        let at = |detail| Options { detail, ..Options::default() };
        for detail in [0.0, 0.6, 1.0] {
            let r = report(&logo, &at(detail));
            assert_eq!((r.prepared_strength, r.reason), (0.0, raster::cleanup::CleanupReason::Clean));
        }
        let r = report(&jpeg(&logo, 35), &Options::default());
        assert_eq!((r.prepared_strength, r.reason), (0.7, raster::cleanup::CleanupReason::Jpeg));
        let mut seed = 99u32;
        let noisy: Vec<u8> = logo
            .data()
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let n = ((seed >> 16) % 33) as i32 - 16;
                if i % 4 == 3 { v } else { (i32::from(v) + n).clamp(0, 255) as u8 }
            })
            .collect();
        let noisy = RgbaImage::new(logo.width(), logo.height(), noisy).expect("valid buffer");
        let r = report(&noisy, &Options::default());
        assert_eq!((r.prepared_strength, r.reason), (0.7, raster::cleanup::CleanupReason::Noisy));
        assert!(r.noise_mid >= raster::cleanup::NOISY_CODES, "{}", r.noise_mid);
        // The override wins over the rule; the automatic value is still reported.
        let mut forced = Options::default();
        forced.preprocessing.clean_strength = Some(0.2);
        let r = report(&noisy, &forced);
        assert_eq!((r.prepared_strength, r.automatic_strength), (0.2, 0.7));
        let (cells, palette) = synth::pixel::sprite(10, 8, 4, 1);
        let up =
            synth::pixel::Upscale { cell: (8.0, 8.0), offset: (0.0, 0.0), drift: 0.0, blur: 0.0, noise: 0.0 };
        let sprite = synth::pixel::render(&cells, 10, &palette, 80, 64, up, 1).data().to_vec();
        let sprite = RgbaImage::new(80, 64, sprite).expect("valid buffer");
        let r = report(&sprite, &forced);
        assert_eq!((r.prepared_strength, r.reason), (0.0, raster::cleanup::CleanupReason::PixelArt));
    }

    #[test]
    fn old_saved_settings_still_load() {
        // Settings saved before the image type was removed: the unknown field is ignored.
        let old = r#"{"preset": "photo", "detail": 0.7, "preprocessing": {"pixelArt": false}}"#;
        let o: Options = serde_json::from_str(old).expect("old settings load");
        assert!((o.detail - 0.7).abs() < 1e-6 && o.preprocessing.pixel_art == options::PixelArtMode::Off);
        let new = r#"{"preprocessing": {"pixelArt": true}}"#;
        let o: Options = serde_json::from_str(new).expect("old settings load");
        assert_eq!(o.preprocessing.pixel_art, options::PixelArtMode::Auto);
        // Saved before the raster corners were removed: the switch of their kind is ignored, and
        // the edits of their guides are dropped (the others kept).
        let old = r#"{"detection": {"shapes": {"kinds": {"corner": false, "arc": false}}},
            "disabledGuides": [{"kind": "corner", "x": 1, "y": 2}, {"kind": "segment", "x": 3, "y": 4}],
            "forcedGuides": [{"kind": "corner", "x": 5, "y": 6}]}"#;
        let o: Options = serde_json::from_str(old).expect("old settings load");
        assert!(!o.detection.shapes.kinds.arc && o.detection.shapes.kinds.segment);
        assert_eq!(o.disabled_guides, [guide::GuideKey { kind: guide::GuideKind::Segment, x: 3.0, y: 4.0 }]);
        assert_eq!(o.forced_guides, []);
        let back: Options = serde_json::from_str(&serde_json::to_string(&o).expect("save")).expect("load");
        assert_eq!(back, o);
    }

    fn relevance_traced(o: &Options) -> Options {
        let mut o = o.clone();
        o.experimental.relevance_trace = true;
        o
    }

    #[test]
    fn the_tracing_by_relevance_leaves_a_drawing_as_it_is() {
        let image = two_color_square();
        let off = vectorize(&image, &Options::default()).expect("vectorize").svg;
        let on = vectorize(&image, &relevance_traced(&Options::default())).expect("vectorize").svg;
        assert_eq!(on, off);
    }

    #[test]
    fn the_tracing_by_relevance_simplifies_the_texture_and_keeps_the_subject() {
        use synth::texture::{Texture, subject_over_texture};
        let t = Texture {
            width: 384,
            height: 288,
            seed: 1,
            density: 60.0,
            texture_offset: 0.18,
            background_blur: 0.0,
            subject_offset: 0.35,
        };
        let (planes, coverage) = subject_over_texture(&t);
        let image = synth::quantize(&planes);
        let mut s = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
        assert!(!s.relevance.sparse, "{} chains", s.relevance.score.len());
        let (off, _) = s.trace(&Options::default(), false, &mut || 0.0).expect("trace");
        let on_options = relevance_traced(&Options::default());
        s = s.renew(&image, &on_options, &mut || 0.0).expect("renew");
        let (on, trace) = s.trace(&on_options, false, &mut || 0.0).expect("trace");
        let a = &trace.association;
        assert!(a.classes[2] > 0 && a.loose_runs > 0, "{:?} {}", a.classes, a.loose_runs);
        let nodes = |svg: &str| svg.matches(['C', 'L']).count();
        assert!(nodes(&on.svg) < nodes(&off.svg), "{} vs {}", nodes(&on.svg), nodes(&off.svg));
        // The error on the subject's outlines (where its coverage steps, ±2 px) stays as it was.
        let error = |svg: &str| {
            let out = synth::svg::composite(&synth::svg::parse(svg).expect("svg"), 1);
            let (w, h) = (t.width, t.height);
            let (mut sum, mut n) = (0.0, 0.0);
            for y in 2..h - 2 {
                for x in 2..w - 2 {
                    let c = coverage.get(x, y);
                    let near = (y - 2..=y + 2)
                        .any(|yy| (x - 2..=x + 2).any(|xx| (coverage.get(xx, yy) - c).abs() > 0.5));
                    if near {
                        sum += (0..3).map(|k| (out[k].get(x, y) - planes[k].get(x, y)).abs()).sum::<f64>();
                        n += 1.0;
                    }
                }
            }
            sum / n
        };
        let (e_off, e_on) = (error(&off.svg), error(&on.svg));
        assert!(e_on <= e_off * 1.05 + 1e-3, "{e_on} vs {e_off}");
    }

    /// A light noisy gradient with a dark one-pixel line, 80 px long at a slope of 1/8 (runs of
    /// 8 px, under the light end's minimum area), a dark square of the same ink, and a dark speck.
    pub(crate) fn line_on_gradient() -> RgbaImage {
        let (w, h) = (160u32, 100u32);
        let mut rng = crate::num::rng::Pcg32::new(15, 4);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let n = (rng.next_f64() * 7.0).floor() as i32 - 3;
                let line = (40..120).contains(&x) && y == 30 + (x - 40) / 8;
                let square = (10..30).contains(&x) && (70..90).contains(&y);
                let v = if line || square || (x, y) == (140, 80) { 60 } else { 170 + (x as i32) / 3 };
                let v = (v + n).clamp(0, 255) as u8;
                data.extend([v, v, v.saturating_add(10), 255]);
            }
        }
        RgbaImage::new(w, h, data).expect("valid buffer")
    }

    #[test]
    fn the_stroke_guard_finds_the_line_and_changes_nothing_at_the_default() {
        let image = line_on_gradient();
        // The line is a significant stroke, and the guard marks it, not the speck.
        let s = Session::new(&image, &Options::default(), &mut || 0.0).expect("session");
        let guard = stroke_guard(&s.edges.ridges, &image);
        let on = (44..116).filter(|&x| guard[(30 + (x - 40) / 8) * 160 + x]).count();
        assert!(on >= 65, "{on}");
        assert!(!guard[80 * 160 + 140]);
        // At the default Detail the guard changes nothing.
        let default = |guard: bool| {
            let mut o = Options::default();
            o.experimental.stroke_guard = guard;
            vectorize(&image, &o).expect("vectorize").svg
        };
        assert_eq!(default(false), default(true));
    }

    #[test]
    fn rejects_empty_image() {
        assert!(RgbaImage::new(0, 0, vec![]).is_err());
    }
}
