//! `OpenVectorizer` engine.
//!
//! Pure computation: takes an RGBA buffer and [`Options`], returns an SVG document.
//! No file I/O, no threads, no platform APIs, so it compiles unchanged to native
//! and to `wasm32-unknown-unknown`.
//!
//! Pipeline (see `docs/ROADMAP.md`): [`analysis`] and [`edges`] measure the noise and the
//! sub-pixel edges of the source, [`palette`] cleans the colors, [`planar`] traces shared
//! boundaries, with the status of each part (real edge or posterization edge, [`assoc`]), and
//! writes the SVG; [`detect`] measures the primitives on the raster (shown as candidate guides,
//! not yet followed). The Photo preset still uses `VTracer` ([`baseline`]).
//! Each future stage (palette, planar map, sub-pixel edges, corners, primitives,
//! SVG writer) gets its own module and replaces part of the baseline.

mod align;
pub mod analysis;
pub mod assoc;
pub mod baseline;
pub mod calib;
mod color;
mod denoise;
pub mod detect;
pub mod edges;
mod error;
mod fit;
pub mod guide;
mod image;
pub mod num;
mod options;
pub mod palette;
pub mod planar;
pub mod raster;
mod regular;
pub mod repair;
mod repeat;
mod shape;
#[cfg(any(test, feature = "synth"))]
pub mod synth;
mod trace;

pub use error::Error;
pub use image::RgbaImage;
pub use options::{
    CornerEdit, CornerMode, Corners, EdgePoints, Experimental, Options, Preset, Quality, Stacking, Tracer,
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
    /// Source colors and output groups. `None` for the Photo preset.
    pub palette: Option<Palette>,
    /// Every corner of the result (empty for the Photo preset).
    pub corners: Vec<CornerInfo>,
    /// Guides found on the boundaries (empty for the Photo preset).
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
    /// Status of the boundaries (empty for the Photo preset).
    pub association: planar::AssocReport,
    /// Edge points found on the source image.
    pub edge_points: u32,
    /// What stage D found (phase P4).
    pub detections: detect::DetectStats,
}

/// Most raster guides (stage D) sent to the editor, by decreasing significance.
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
    if options.preset == Preset::Photo {
        // Photos keep VTracer's own gradient layering for now.
        let svg = baseline::trace(image, &options)?;
        let stats = Stats {
            width: image.width(),
            height: image.height(),
            path_count: svg.matches("<path").count() as u32,
            bytes: svg.len() as u32,
            corners: 0,
            sharp_corners: 0,
        };
        let output = Output { svg, stats, palette: None, corners: Vec::new(), guides: Vec::new() };
        return Ok((output, Trace::default()));
    }
    let session = Session::new(image, &options, clock)?;
    session.trace(&options, cracks, clock)
}

/// The settings that stages A to F″ depend on: the key of a [`Session`] (§14.6).
#[derive(Debug, Clone, PartialEq)]
struct SessionKey {
    denoise: u32,
    detail: u32,
    min_area_px: u32,
    max_colors: u32,
    palette_edit: Option<PaletteEdit>,
    repair: bool,
    quality: Quality,
    pixel_cap: u64,
}

impl SessionKey {
    fn of(o: &Options) -> Self {
        SessionKey {
            quality: o.quality,
            pixel_cap: o.pixel_cap(),
            denoise: o.denoise.to_bits(),
            detail: o.detail.to_bits(),
            min_area_px: o.min_area_px,
            max_colors: o.max_colors,
            palette_edit: o.palette_edit.clone(),
            repair: o.experimental.repair,
        }
    }
}

/// Stages A to F″ of a vectorization (docs/ALGORITHME.md §14.6): raster analysis, edges, raster
/// guides, clean-up, palette and junctions. Changing Geometry, Scale or Smoothness, or editing a
/// corner or a guide, only traces again ([`Session::trace`], stages G to J); the other settings
/// need a new session ([`Session::reusable`]). Logo and Illustration presets only.
#[derive(Debug)]
pub struct Session {
    key: SessionKey,
    /// The image analysed: the source, or its reduction to the pixel cap (§12.5).
    image: RgbaImage,
    reduction: Option<Reduction>,
    analysis: analysis::Analysis,
    edges: edges::Edges,
    detections: detect::Detections,
    /// The image after the clean-up, when it changed anything.
    cleaned: Option<RgbaImage>,
    quantized: palette::Quantized,
    /// Stage F′: the overlays of the label map, the map before them, and which of them the
    /// topology holds (§8.2).
    repair: repair::Repair,
    base_labels: Vec<u16>,
    applied: Vec<bool>,
    /// Small regions that the Scale setting may merge (§3.5), on the repaired map.
    small: repair::SmallZones,
    timings: analysis::Timings,
    /// Regions, runs and their association with the edges (stages F, F″).
    topology: planar::Topology,
    /// How busy each part of the image is (§12.2, M10).
    busy: edges::busy::Busy,
    /// Costs of the spans of the last tracing (R7), for the next one.
    memo: std::cell::RefCell<trace::memo::Memo>,
}

impl Session {
    /// Run stages A to F″ on `image`.
    ///
    /// # Errors
    /// Returns [`Error`] for invalid options or the Photo preset.
    pub fn new(
        image: &RgbaImage,
        options: &Options,
        clock: &mut dyn FnMut() -> f64,
    ) -> Result<Session, Error> {
        let options = options.validated()?;
        if options.preset == Preset::Photo {
            return Err(Error::InvalidOption("the Photo preset has no analysis session".into()));
        }
        let key = SessionKey::of(&options);
        // Above the pixel cap of the quality mode, everything runs on the reduced image (§12.5).
        let reduced = raster::resample::reduced_size(image.width(), image.height(), options.pixel_cap())
            .map(|(w, h)| (raster::resample::reduce(image, w, h), Reduction::new(image, w, h)));
        let reduction = reduced.as_ref().map(|r| r.1);
        let options = match reduction {
            Some(r) => r.edits_to_reduced(&options.effective()),
            None => options.effective(),
        };
        let source = image;
        let image = reduced.as_ref().map_or(image, |r| &r.0);
        let mut timings = analysis::Timings::new();
        let mut last = clock();
        let mut lap =
            |name: &'static str, timings: &mut analysis::Timings, clock: &mut dyn FnMut() -> f64| {
                let now = clock();
                timings.push((name, now - last));
                last = now;
            };
        // Stages A–C on the source image: the noise is measured before any clean-up, and the
        // edges are those of the image as it is (§4.3).
        // The laps inside the stages are listed after the stages, under their stage's name.
        let mut inner = analysis::Timings::new();
        let (mut analysis, laps) = analyse(source, image, reduction.is_some(), clock);
        inner.extend(laps.into_iter().map(|(k, t)| (sub_lap("analysis", k), t)));
        lap("analysis", &mut timings, clock);
        // Thin strokes (Steger) are for the topology repair (§8.2).
        let config = edges::EdgeConfig {
            ridges: options.experimental.repair && analysis.info.pixel_art.is_none(),
            erf: options.quality != Quality::Fast,
            ..edges::EdgeConfig::default()
        };
        let (edges, laps) = edges::detect(image, &analysis, &config, clock);
        let busy = edges::busy::Busy::new(&edges.points, image.width(), image.height());
        inner.extend(laps.into_iter().map(|(k, t)| (sub_lap("edges", k), t)));
        lap("edges", &mut timings, clock);
        // Stage D: the raster guides.
        let (mut detections, _) =
            detect::detect(image, &analysis, &edges, &detect::DetectConfig::default(), &mut || 0.0);
        lap("detect", &mut timings, clock);
        // The association reads the colours, not the smoothed planes: free them.
        analysis.smoothed = [0, 1, 2].map(|_| raster::Plane::new(0, 0, 0.0));
        // Compression artifacts are cleaned for the colours: the palette and the coverage
        // points are measured on the cleaned image.
        let cleaned = denoise::denoise(image, options.denoise);
        lap("denoise", &mut timings, clock);
        let mut quantized = palette::quantize(cleaned.as_ref().unwrap_or(image), &options);
        lap("palette", &mut timings, clock);
        // Stage F′: the topology repaired by the thin strokes and the blobs (§8.2).
        let base_labels = quantized.labels.clone();
        let repair = if options.experimental.repair && analysis.info.pixel_art.is_none() {
            let source = cleaned.as_ref().unwrap_or(image);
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
        detections.stats.junctions =
            detections.arena.add_junctions(&quantized.labels, quantized.width, quantized.height, &edges);
        lap("junctions", &mut timings, clock);
        // Stages F and F″: regions, runs and their association with the edges.
        let topology = {
            let assoc = assoc::Association::new(image, &analysis, &edges);
            planar::Topology::new(&quantized, Some(cleaned.as_ref().unwrap_or(image)), Some(&assoc), false)
        };
        lap("topology", &mut timings, clock);
        timings.extend(inner);
        Ok(Session {
            key,
            image: image.clone(),
            reduction,
            analysis,
            edges,
            detections,
            cleaned,
            quantized,
            repair,
            base_labels,
            applied,
            small,
            timings,
            topology,
            busy,
            memo: std::cell::RefCell::default(),
        })
    }

    /// Whether this session holds stages A to F″ for `options` (only Geometry, Scale,
    /// Smoothness, corner and guide edits, stacking and the seam filler differ).
    pub fn reusable(&self, options: &Options) -> bool {
        options.preset != Preset::Photo && SessionKey::of(options) == self.key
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
        let options = options.validated()?.effective();
        let options = match self.reduction {
            Some(r) => r.edits_to_reduced(&options),
            None => options,
        };
        let mut trace = Trace { timings: self.timings.clone(), ..Trace::default() };
        trace.edge_points = self.edges.points.len() as u32;
        let start = clock();
        let image = &self.image;
        let edits = guide::Guides::new(&options.disabled_guides, &options.forced_guides);
        // Overlays of stage F′ turned on or off by the guide edits: the label map and the
        // topology are built again from the map before the repair (§8.2).
        let applied: Vec<bool> = self.repair.overlays.iter().map(|o| !o.disabled(&edits)).collect();
        // Small regions under the perception scale merge with their neighbour (§3.5 point 3): on a
        // copy of the map, then the topology is built again.
        let merges = self.small.merges(f64::from(options.scale), options.experimental.tau_factor);
        let relabelled = (applied != self.applied || !merges.is_empty()).then(|| {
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
        let quantized = relabelled.as_ref().unwrap_or(&self.quantized);
        // The crack log is only kept when asked for: build the topology again then.
        let fresh = ((cracks && !self.topology.logs_cracks()) || relabelled.is_some()).then(|| {
            let assoc = assoc::Association::new(image, &self.analysis, &self.edges);
            let cleaned = self.cleaned.as_ref().unwrap_or(image);
            planar::Topology::new(quantized, Some(cleaned), Some(&assoc), cracks)
        });
        let topology = fresh.as_ref().unwrap_or(&self.topology);
        let mut laps = Vec::new();
        let (svg, corners, mut association) = planar::trace_topology(
            topology,
            quantized,
            Some(&self.detections.arena),
            options.experimental.busy.then_some(&self.busy),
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
        association.followed.sort_unstable();
        association.followed.dedup();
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

/// Stages A–B of `image`, which is `source` or, when `reduced`, its reduction: the
/// classification is then that of the original (a JPEG's block grid does not survive the
/// reduction, nor does a pixel-art grid).
fn analyse(
    source: &RgbaImage,
    image: &RgbaImage,
    reduced: bool,
    clock: &mut dyn FnMut() -> f64,
) -> (analysis::Analysis, analysis::Timings) {
    if reduced {
        let info = raster::classify::InputInfo { pixel_art: None, ..raster::classify::classify(source) };
        analysis::analyze_classified(image, info, false, clock)
    } else {
        analysis::analyze_levels(image, false, clock)
    }
}

/// An image analysed at a reduced size (§12.5): the factors from the reduced image's pixels to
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

/// Curve fitting settings derived from the user options.
fn fit_params(o: &Options) -> fit::FitParams {
    // detail 0 → 1.25 px tolerance, 1 → 0.35 px.
    let tolerance = 0.35 + f64::from(1.0 - o.detail) * 0.9;
    // Scale 0..1 → up to 2 % of the size of a line, arc or shape.
    let relative = 0.02 * f64::from(o.scale);
    fit::FitParams { tolerance, arc_tol: fit::arc_tolerance(f64::from(o.geometry)), plain: false, relative }
}

#[cfg(test)]
mod tests {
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
        let options = Options { detail: 1.0, denoise: 0.0, max_colors: 8, ..Options::default() };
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
            Options { geometry: 0.9, scale: 0.7, ..Options::default() },
            Options { smoothness: 0.1, ..Options::default() },
        ] {
            assert!(session.reusable(&o));
            let again = session.trace(&o, false, &mut || 0.0).expect("trace").0;
            assert_eq!(again.svg, vectorize(&image, &o).expect("vectorize").svg);
        }
        assert!(!session.reusable(&Options { detail: 0.9, ..Options::default() }));
    }

    #[test]
    fn above_the_pixel_cap_the_result_is_scaled_back() {
        // 512 × 512 with a red rectangle; analysed at 256 × 256 (cap 2¹⁶ px).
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
    fn rejects_empty_image() {
        assert!(RgbaImage::new(0, 0, vec![]).is_err());
    }
}
