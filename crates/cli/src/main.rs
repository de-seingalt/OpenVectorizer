//! `openvectorizer` command-line tool.
//!
//! ```text
//! openvectorizer convert logo.png -o logo.svg --detail 0.7
//! openvectorizer eval testdata --baseline testdata/baseline.json [--variants clean,jpeg35] [--filter flags]
//! openvectorizer detect                 # primitive detectors on synthetic ground truth
//! openvectorizer edges [--compare]      # sub-pixel edge detection on synthetic ground truth
//! openvectorizer perf [images…]        # time of the whole vectorization on 2 MP scenes
//! openvectorizer calibrate [--write]    # calibration tables of the edge detection
//! openvectorizer score ref.png a.svg b.svg  # metrics of SVGs from any tool against a raster
//! openvectorizer relevance [--filter logos]  # the relevance of the edge chains against a truth
//! openvectorizer contour --truth t.svg a.svg b.svg  # contour quality against a truth (research 16)
//! ```

mod bench;
mod chainbench;
mod contourbench;
mod detectbench;
mod edgebench;
mod finebench;
mod memory;
mod perfbench;
mod relevancebench;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use bench::Variant;
use clap::{Args, Parser, Subcommand, ValueEnum};
use openvectorizer_core::{CornerMode, Options, PixelArtMode, Stacking, vectorize};

/// The heap is counted for `perf --memory` (docs/research/09-memory.md).
#[global_allocator]
static ALLOCATOR: memory::Counting = memory::Counting;

#[derive(Parser, Debug)]
#[command(version, about = "Convert raster images to clean SVG.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Vectorize one image.
    Convert {
        input: PathBuf,
        /// Output file (default: input with .svg extension).
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[command(flatten)]
        opts: OptArgs,
    },
    /// Run the quality benchmark on a corpus (PNG/JPG/WebP images and ground-truth SVGs).
    Eval {
        /// Directory scanned recursively (SVG = ground truth, other images = raster-only cases).
        #[arg(default_value = "testdata")]
        corpus: PathBuf,
        /// Where to write produced SVGs, error heatmaps and report.json.
        #[arg(long, default_value = "target/eval")]
        out: PathBuf,
        /// Previous report.json to compare against.
        #[arg(long)]
        baseline: Option<PathBuf>,
        /// Exit with an error if mean ΔE gets worse than baseline by more than this (absolute).
        #[arg(long, default_value_t = 0.25)]
        max_regression: f64,
        /// Degradations applied to ground-truth images (comma-separated).
        #[arg(long, value_enum, value_delimiter = ',', default_values_t = Variant::ALL)]
        variants: Vec<Variant>,
        /// Only run sources whose path contains this text (e.g. `flags`, `fr.svg`).
        #[arg(long)]
        filter: Option<String>,
        /// Also time a second tracing after a change of Geometry (the memo of the session, R7),
        /// checked against a fresh vectorization.
        #[arg(long)]
        retrace: bool,
        /// Write only report.json, no SVG, input or heatmap per case (parameter sweeps).
        #[arg(long)]
        report_only: bool,
        /// Sources measured at once (threads; default: a quarter of the cores, at most 2). The
        /// report is the same for any number; the times are only comparable at 1.
        #[arg(long, default_value_t = bench::default_jobs())]
        jobs: usize,
        /// Measurement of the linear chain: clean the input at this strength (`auto`: the rule of
        /// docs/research/14-linear-chain.md) before the engine reads it.
        #[arg(long)]
        pre_clean: Option<String>,
        #[command(flatten)]
        opts: OptArgs,
    },
    /// Measure the signals before the clean-up and the edges on the cleaned image, per case of
    /// the benchmark (docs/research/14-linear-chain.md); one JSON line per case.
    Chain {
        #[arg(default_value = "testdata")]
        corpus: PathBuf,
        #[arg(long, value_enum, value_delimiter = ',', default_values_t = Variant::ALL)]
        variants: Vec<Variant>,
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        out: PathBuf,
        /// Only the signals and the strengths (the study's and the engine's), no edges.
        #[arg(long)]
        signals_only: bool,
    },
    /// Measure fine detail against the clean-up (docs/research/15-fine-detail.md): thin ridges
    /// before and after each strength, chain signals, the two-level noise, a protection mask.
    Finedetail {
        #[arg(default_value = "testdata")]
        corpus: PathBuf,
        /// Single raster files instead of the corpus.
        #[arg(long, value_delimiter = ',')]
        files: Vec<PathBuf>,
        #[arg(long, value_enum, value_delimiter = ',', default_values_t = Variant::ALL)]
        variants: Vec<Variant>,
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        out: PathBuf,
        /// CSV of the ridge chains' signals.
        #[arg(long)]
        chains: Option<PathBuf>,
        /// Protection rule: all | nfa:K | snr:K:C.
        #[arg(long, default_value = "nfa:0")]
        rule: String,
        /// Region of the reference ridges: x0,y0,x1,y1.
        #[arg(long, value_delimiter = ',')]
        roi: Vec<f64>,
        #[arg(long)]
        vectorize: bool,
        #[arg(long)]
        dump: Option<PathBuf>,
        #[arg(long, value_delimiter = ',', default_values_t = vec![0.0f32, 0.35, 0.5, 0.7, 1.0])]
        strengths: Vec<f32>,
        /// With `--vectorize`: only the engine at Detail 0.2, 0.6 and 0.9 (the thin-structure
        /// check of research 15 §7).
        #[arg(long)]
        detail_only: bool,
        /// Engine variants for the vectorizations (`name=value`, as `eval --experiment`).
        #[arg(long)]
        experiment: Vec<String>,
    },
    /// Measure the raster analysis of the custom algorithm (input classes, noise, timings).
    Analyze {
        #[arg(default_value = "testdata")]
        corpus: PathBuf,
        #[arg(long, value_enum, value_delimiter = ',', default_values_t = Variant::ALL)]
        variants: Vec<Variant>,
        #[arg(long)]
        filter: Option<String>,
    },
    /// Measure the sub-pixel edge detection of the custom algorithm on synthetic scenes with an
    /// exact ground truth: position and blur errors, false edges, timings, memory.
    Edges {
        /// Scenes per condition.
        #[arg(long, default_value_t = 12)]
        scenes: u32,
        /// Side of the scenes (px).
        #[arg(long, default_value_t = 256)]
        size: u32,
        /// Also measure the method alternatives (docs/ALGORITHM.md §18.2), each with tables
        /// calibrated for it.
        #[arg(long)]
        compare: bool,
        /// Find the edges on the cleaned image, as the linear chain (the engine's Preparation).
        #[arg(long)]
        cleaned: bool,
        /// With `--cleaned`: the clean-up's strength (default: that of the default Detail; negative:
        /// the adaptive rule of docs/research/14-linear-chain.md).
        #[arg(long)]
        strength: Option<f32>,
        /// With `--cleaned`: measure the noise model again on the cleaned image.
        #[arg(long)]
        noise_after: bool,
        /// With `--cleaned`: the calibration tables of the images as they are, not those of
        /// cleaned images (research 14 §8 item 5).
        #[arg(long)]
        raw_tables: bool,
        /// With `--cleaned`: the noise model predicted from the clean-up's strength (research 14
        /// §8 item 6).
        #[arg(long)]
        residual: bool,
    },
    /// Measure the primitive detectors of the custom algorithm (segments, corners, circles,
    /// ellipses, blobs) on synthetic scenes with an exact ground truth, their false detections
    /// on images without structure, and their time (docs/ALGORITHM.md §6, §13.1).
    Detect {
        /// Scenes per condition.
        #[arg(long, default_value_t = 12)]
        scenes: u32,
        /// Side of the scenes (px).
        #[arg(long, default_value_t = 256)]
        size: u32,
        /// Skip the timings on a 2 MP image.
        #[arg(long)]
        no_timings: bool,
        /// Only list what the detectors miss under the condition of this row (0-based).
        #[arg(long)]
        dump: Option<usize>,
        /// Find the edges on the cleaned image, as the linear chain (the engine's Preparation).
        #[arg(long)]
        cleaned: bool,
        /// With `--cleaned`: the clean-up's strength (default: that of the default Detail; negative:
        /// the adaptive rule of docs/research/14-linear-chain.md).
        #[arg(long)]
        strength: Option<f32>,
        /// With `--cleaned`: measure the noise model again on the cleaned image.
        #[arg(long)]
        noise_after: bool,
        /// With `--cleaned`: the calibration tables of the images as they are, not those of
        /// cleaned images (research 14 §8 item 5).
        #[arg(long)]
        raw_tables: bool,
        /// With `--cleaned`: the noise model predicted from the clean-up's strength (research 14
        /// §8 item 6).
        #[arg(long)]
        residual: bool,
        /// Only time stage D on these image files.
        images: Vec<PathBuf>,
    },
    /// Measure the seams of shared boundaries on the complaint-suite scenes (docs/ALGORITHM.md
    /// §8.3, §13.2): color error of the browser-like composition against the seamless one, at
    /// 1× and 4×, with and without the gap filler.
    Seams,
    /// Time the whole vectorization by stage on 2 MP scenes (clean, noisy, JPEG), best of N
    /// runs, or on the given image files (docs/ALGORITHM.md §14.2).
    Perf {
        /// Runs per image; the fastest is reported.
        #[arg(long, default_value_t = 3)]
        runs: u32,
        /// Only time these image files.
        images: Vec<PathBuf>,
        /// Write the scenes (or the given images, decoded) as raw RGBA files in this directory
        /// instead (for `scripts/perf-wasm.mjs`).
        #[arg(long)]
        dump: Option<PathBuf>,
        /// Measure the reduction above the pixel cap on large scenes instead (§13.5).
        #[arg(long)]
        caps: bool,
        /// Write the small scenes of the golden test in this directory and print the hashes of
        /// their SVGs instead (§13.6, scripts/golden-wasm.sh).
        #[arg(long)]
        golden: Option<PathBuf>,
        /// Measure the "JPEG artifacts" case and the clean-up strength (§13.2, M11) instead.
        #[arg(long)]
        jpeg_case: bool,
        /// Measure the heap instead: one run per image, peak and held memory by stage.
        #[arg(long)]
        memory: bool,
        /// Time moves of Detail in an interactive session instead (research 14 §4.2).
        #[arg(long)]
        detail_moves: bool,
        /// With `--memory`: list this many of the largest allocation sites (build with
        /// `--features heap-sites`, and line tables for the file names).
        #[arg(long, default_value_t = 0)]
        sites: usize,
        #[command(flatten)]
        opts: OptArgs,
    },
    /// Score SVGs made by any tool against a reference raster, with the metrics of `eval` (mean
    /// and p95 ΔE, PSNR, paths, nodes, bytes) and their drawing segments counted alike whatever
    /// wrote them; docs/COMPARISON.md.
    Score {
        /// Reference raster (PNG, JPEG, WebP): the image the SVGs should reproduce.
        reference: PathBuf,
        /// SVGs to score, rendered with resvg at the size of the reference.
        #[arg(required = true)]
        svgs: Vec<PathBuf>,
    },
    /// Measure the relevance of the edge chains as a boundary classifier (docs/research/13-relevance.md
    /// §3): recall, precision and ranking against the truth of the graphics, the clean photos and
    /// the subject-over-texture scenes.
    Relevance {
        #[arg(default_value = "testdata")]
        corpus: PathBuf,
        /// Only run sources whose path contains this text.
        #[arg(long)]
        filter: Option<String>,
        /// Corpora to measure (comma-separated): graphics, photos, texture.
        #[arg(long, value_delimiter = ',', default_values_t = ["graphics".to_string(), "photos".to_string(), "texture".to_string()])]
        only: Vec<String>,
        /// Measurement of the linear chain: read the input cleaned by the adaptive rule of
        /// docs/research/14-linear-chain.md.
        #[arg(long)]
        pre_clean_auto: bool,
        /// Without the Preparation clean-up (as research 13 measured, before the linear chain).
        #[arg(long)]
        raw: bool,
    },
    /// Measure contour quality (docs/research/16-contour-quality.md, prototype): boundaries,
    /// normals, corners and flat colors against the ground truth, supersampled; on the benchmark
    /// (one JSON line per case) or on given SVGs (`--truth`, `--reference`).
    Contour {
        #[arg(default_value = "testdata")]
        corpus: PathBuf,
        /// Score these SVGs instead of the benchmark.
        #[arg(long, value_delimiter = ',')]
        svgs: Vec<PathBuf>,
        /// Ground-truth SVG of `--svgs`.
        #[arg(long)]
        truth: Option<PathBuf>,
        /// Reference raster of `--svgs` (default: the truth rendered at its size).
        #[arg(long)]
        reference: Option<PathBuf>,
        /// With `--svgs`: write the supersampled renders and boundary maps here.
        #[arg(long)]
        dump: Option<PathBuf>,
        #[arg(long, value_enum, value_delimiter = ',', default_values_t = Variant::ALL)]
        variants: Vec<Variant>,
        #[arg(long)]
        filter: Option<String>,
        /// JSON lines output of the benchmark mode.
        #[arg(long, default_value = "target/contour.jsonl")]
        out: PathBuf,
        /// Keep the SVGs and inputs here.
        #[arg(long)]
        save: Option<PathBuf>,
        /// Only the sources with a ground-truth SVG.
        #[arg(long)]
        truth_only: bool,
        #[command(flatten)]
        opts: OptArgs,
    },
    /// Generate the calibration tables of the edge detection (docs/ALGORITHM.md §13.1).
    Calibrate {
        /// Write the tables to `crates/core/src/calib/tables.rs` instead of printing them.
        #[arg(long)]
        write: bool,
        /// Scenes per measurement, in units of four.
        #[arg(long, default_value_t = openvectorizer_core::calib::generate::EFFORT)]
        effort: u32,
    },
}

#[derive(Args, Debug)]
struct OptArgs {
    /// Partial options in JSON (camelCase, as the app sends them), applied before the other
    /// flags, e.g. `{"detection": {"shapes": {"kinds": {"corner": false}}}}`.
    #[arg(long, value_name = "FILE")]
    options: Option<PathBuf>,
    /// 0..1
    #[arg(long)]
    detail: Option<f32>,
    /// 0..1
    #[arg(long)]
    smoothness: Option<f32>,
    /// Minimum area in px (0..=128, fractional allowed)
    #[arg(long)]
    min_area: Option<f32>,
    #[arg(long)]
    cutout: bool,
    /// Maximum number of colors (0 = automatic)
    #[arg(long)]
    colors: Option<u32>,
    /// Corner mode
    #[arg(long, value_enum)]
    corners: Option<CornerArg>,
    /// Exactly this many sharp corners (closest to their apex first)
    #[arg(long)]
    sharp_corners: Option<u32>,
    /// Rounded corner radius: -1 sharp, 0 best fit, 1 largest
    #[arg(long, allow_hyphen_values = true)]
    radius: Option<f32>,
    /// Geometry 0..1: 0 = plain tracing, higher = stronger fillets, equal radii, circles,
    /// ellipses and symmetries
    #[arg(long)]
    geometry: Option<f32>,
    /// Do not hide the seams between neighboring shapes
    #[arg(long)]
    no_gap_fill: bool,
    /// Geometric tolerance in proportion to size 0..1 (Scale)
    #[arg(long)]
    scale: Option<f32>,
    /// Clean-up of compression artifacts 0..1 (0 = off)
    #[arg(long)]
    denoise: Option<f32>,
    /// High quality: the whole Detail slider on large images too (off: above 1 MP analyzed,
    /// Detail stops at 0.8)
    #[arg(long)]
    hq: bool,
    /// Pixel art: automatic (a grid found, or a small image), forced, or never
    #[arg(long, value_enum)]
    pixel_art: Option<PixelArtArg>,
    /// Largest number of pixels analyzed (0 = the engine's cap, 4 Mi px)
    #[arg(long)]
    max_pixels: Option<u32>,
    /// Engine variant under measurement, `name=value` (repeatable): `ellipses`, `repeats`,
    /// `symmetries`, `erf`, `repair`, `busy`, `relevant_guides`, `cleaned_tables`, `residual_noise`,
    /// `relevance_trace`; numbers: `detail_k0`, `detail_merge`, `detail_tolerance`, `clean_factor`,
    /// `relevance_min`, `relevance_split`, `relevance_loosen`, `relevance_merge`
    /// (docs/ALGORITHM.md §4.5, §9.5, §16, §18.2, §20).
    #[arg(long = "experiment", value_name = "NAME=VALUE")]
    experiments: Vec<String>,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum PixelArtArg {
    Auto,
    On,
    Off,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum CornerArg {
    Auto,
    Sharp,
    Round,
}

impl OptArgs {
    fn to_options(&self) -> Options {
        let mut o = match &self.options {
            Some(path) => match bench::options_file(path) {
                Ok(o) => o,
                Err(e) => {
                    eprintln!("--options {}: {e:#}", path.display());
                    std::process::exit(2);
                }
            },
            None => Options::default(),
        };
        if let Some(v) = self.detail {
            o.detail = v;
        }
        if let Some(v) = self.smoothness {
            o.smoothness = Some(v);
        }
        if let Some(v) = self.min_area {
            o.min_area_px = Some(v);
        }
        if let Some(v) = self.colors {
            o.max_colors = v;
        }
        if let Some(m) = self.corners {
            o.corners.mode = match m {
                CornerArg::Auto => CornerMode::Automatic,
                CornerArg::Sharp => CornerMode::Sharp,
                CornerArg::Round => CornerMode::Round,
            };
        }
        o.corners.sharp_count = self.sharp_corners;
        if let Some(r) = self.radius {
            o.corners.radius = r;
        }
        if self.cutout {
            o.stacking = Stacking::Cutout;
        }
        if let Some(g) = self.geometry {
            o.geometry = Some(g);
        }
        o.fill_gaps = !self.no_gap_fill;
        if let Some(v) = self.scale {
            o.scale = Some(v);
        }
        if let Some(v) = self.denoise {
            o.denoise = Some(v);
        }
        if self.hq {
            o.hq = true;
        }
        if let Some(m) = self.pixel_art {
            o.preprocessing.pixel_art = match m {
                PixelArtArg::Auto => PixelArtMode::Auto,
                PixelArtArg::On => PixelArtMode::On,
                PixelArtArg::Off => PixelArtMode::Off,
            };
        }
        if let Some(v) = self.max_pixels {
            o.max_pixels = v;
        }
        for spec in &self.experiments {
            if let Err(e) = o.experimental.set(spec) {
                eprintln!("--experiment {spec}: {e}");
                std::process::exit(2);
            }
        }
        o
    }
}

#[allow(clippy::too_many_lines)] // one arm per command
fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Convert { input, output, opts } => convert(&input, output, &opts.to_options()),
        Command::Analyze { corpus, variants, filter } => bench::analyze(&bench::AnalyzeArgs {
            corpus: &corpus,
            variants: &variants,
            filter: filter.as_deref(),
        }),
        Command::Edges { scenes, size, compare, cleaned, strength, noise_after, raw_tables, residual } => {
            edgebench::set_reading(cleaned, strength, noise_after);
            edgebench::RAW_TABLES.store(raw_tables, std::sync::atomic::Ordering::Relaxed);
            edgebench::RESIDUAL.store(residual, std::sync::atomic::Ordering::Relaxed);
            edgebench::edges(scenes, size, compare)
        }
        Command::Detect {
            scenes,
            size,
            no_timings,
            dump,
            images,
            cleaned,
            strength,
            noise_after,
            raw_tables,
            residual,
        } => {
            edgebench::set_reading(cleaned, strength, noise_after);
            edgebench::RAW_TABLES.store(raw_tables, std::sync::atomic::Ordering::Relaxed);
            edgebench::RESIDUAL.store(residual, std::sync::atomic::Ordering::Relaxed);
            detectbench::detect_report(scenes, size, !no_timings, dump, &images)
        }
        Command::Perf { runs, images, dump, caps, golden, jpeg_case, memory, detail_moves, sites, opts } => {
            if detail_moves {
                perfbench::detail_moves(runs, &opts.to_options(), &images)
            } else if memory {
                perfbench::memory(&opts.to_options(), &images, sites)
            } else if let Some(dir) = golden {
                perfbench::golden(&dir)
            } else if jpeg_case {
                perfbench::jpeg_case(&opts.to_options())
            } else if caps {
                perfbench::caps(runs, &opts.to_options())
            } else {
                perfbench::perf(runs, &opts.to_options(), &images, dump.as_deref())
            }
        }
        Command::Contour {
            corpus,
            svgs,
            truth,
            reference,
            dump,
            variants,
            filter,
            out,
            save,
            truth_only,
            opts,
        } => {
            if svgs.is_empty() {
                contourbench::run(&contourbench::ContourArgs {
                    corpus: &corpus,
                    filter: filter.as_deref(),
                    variants: &variants,
                    options: &opts.to_options(),
                    out: &out,
                    save: save.as_deref(),
                    truth_only,
                })
            } else {
                contourbench::files(truth.as_deref(), reference.as_deref(), &svgs, dump.as_deref())
            }
        }
        Command::Calibrate { write, effort } => edgebench::calibrate(write, effort),
        Command::Score { reference, svgs } => score(&reference, &svgs),
        Command::Relevance { corpus, filter, only, pre_clean_auto, raw } => {
            relevancebench::PRE_CLEAN.store(pre_clean_auto, std::sync::atomic::Ordering::Relaxed);
            relevancebench::RAW.store(raw, std::sync::atomic::Ordering::Relaxed);
            relevancebench::run(&relevancebench::RelevanceArgs {
                corpus: &corpus,
                filter: filter.as_deref(),
                graphics: only.iter().any(|o| o == "graphics"),
                photos: only.iter().any(|o| o == "photos"),
                texture: only.iter().any(|o| o == "texture"),
            })
        }
        Command::Seams => {
            edgebench::seams();
            Ok(())
        }
        Command::Eval {
            corpus,
            out,
            baseline,
            max_regression,
            variants,
            filter,
            retrace,
            report_only,
            jobs,
            pre_clean,
            opts,
        } => bench::run(&bench::EvalArgs {
            corpus: &corpus,
            out: &out,
            baseline: baseline.as_deref(),
            max_regression,
            variants: &variants,
            filter: filter.as_deref(),
            options: &opts.to_options(),
            retrace,
            report_only,
            jobs,
            // `auto` (any non-number): the adaptive rule, a negative strength.
            pre_clean: pre_clean.map(|r| r.parse::<f32>().unwrap_or(-1.0)),
        }),
        Command::Finedetail {
            corpus,
            files,
            variants,
            filter,
            out,
            chains,
            rule,
            roi,
            vectorize,
            dump,
            strengths,
            detail_only,
            experiment,
        } => finebench::run(&finebench::FineArgs {
            corpus: &corpus,
            files: &files,
            filter: filter.as_deref(),
            variants: &variants,
            out: &out,
            chains_out: chains.as_deref(),
            rule: finebench::Rule::parse(&rule)?,
            roi: (roi.len() == 4).then(|| [roi[0], roi[1], roi[2], roi[3]]),
            vectorize,
            dump: dump.as_deref(),
            detail_only,
            base: {
                let mut o = Options::default();
                for spec in &experiment {
                    o.experimental.set(spec).map_err(anyhow::Error::msg)?;
                }
                o
            },
            strengths: &strengths,
        }),
        Command::Chain { corpus, variants, filter, out, signals_only } => {
            chainbench::run(&corpus, filter.as_deref(), &variants, &out, signals_only)
        }
    }
}

fn score(reference: &Path, svgs: &[PathBuf]) -> Result<()> {
    let source = bench::load_raster(reference)?;
    println!(
        "{} ({} x {})\n{:<40} {:>8} {:>8} {:>8} {:>7} {:>8} {:>9} {:>10} {:>8} {:>8} {:>7} {:>6}",
        reference.display(),
        source.width(),
        source.height(),
        "svg",
        "ΔE",
        "p95",
        "PSNR",
        "paths",
        "nodes",
        "segments",
        "bytes",
        "seam/MP",
        "sal. ΔE",
        "lost",
        "color"
    );
    for path in svgs {
        let svg = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let m = openvectorizer_eval::evaluate(&source, &svg)
            .with_context(|| format!("rendering {}", path.display()))?;
        let segments = openvectorizer_eval::segments(&svg)?;
        println!(
            "{:<40} {:>8.3} {:>8.2} {:>8.2} {:>7} {:>8} {:>9} {:>10} {:>8.0} {:>8.2} {:>7} {:>6}",
            path.display(),
            m.delta_e_mean,
            m.delta_e_p95,
            m.psnr,
            m.paths,
            m.nodes,
            segments,
            m.bytes,
            m.seam_per_mp,
            m.salient_delta_e_mean,
            format!("{}/{}", m.salient_lost, m.salient_zones),
            m.colorfulness_ratio().map_or(String::new(), |q| format!("{q:.2}"))
        );
    }
    Ok(())
}

fn convert(input: &Path, output: Option<PathBuf>, options: &Options) -> Result<()> {
    let img = bench::load_raster(input)?;
    let t = Instant::now();
    let out = vectorize(&img, options)?;
    let output = output.unwrap_or_else(|| input.with_extension("svg"));
    fs::write(&output, &out.svg).with_context(|| format!("writing {}", output.display()))?;
    eprintln!(
        "{} -> {} ({} paths, {} bytes, {:.0} ms)",
        input.display(),
        output.display(),
        out.stats.path_count,
        out.stats.bytes,
        t.elapsed().as_secs_f64() * 1000.0
    );
    if out.stats.memory_pixels > 0 {
        eprintln!("processed at {} pixels to stay within the memory budget", out.stats.memory_pixels);
    }
    Ok(())
}
