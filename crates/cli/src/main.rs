//! `openvectorizer` command-line tool.
//!
//! ```text
//! openvectorizer convert logo.png -o logo.svg --preset logo --detail 0.7
//! openvectorizer eval testdata --baseline testdata/baseline.json [--variants clean,jpeg35] [--filter flags]
//! openvectorizer detect                 # primitive detectors on synthetic ground truth
//! openvectorizer edges [--compare]      # sub-pixel edge detection on synthetic ground truth
//! openvectorizer perf [images…]        # time of the whole vectorization on 2 MP scenes
//! openvectorizer calibrate [--write]    # calibration tables of the edge detection
//! openvectorizer score ref.png a.svg b.svg  # metrics of SVGs from any tool against a raster
//! ```

mod bench;
mod detectbench;
mod edgebench;
mod perfbench;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use bench::Variant;
use clap::{Args, Parser, Subcommand, ValueEnum};
use openvectorizer_core::{CornerMode, Options, Preset, Quality, Stacking, vectorize};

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
        /// Settings per image type, over the other options: a JSON file of partial options
        /// keyed `logo`, `illustration`, `photo` (docs/research/07-image-type-evaluation.md).
        #[arg(long)]
        per_type: Option<PathBuf>,
        /// With `--per-type`: the image type of a case from its benchmark folder (oracle) or
        /// from the engine's automatic choice.
        #[arg(long, value_enum, default_value = "detector")]
        type_from: bench::TypeFrom,
        /// Write only report.json, no SVG, input or heatmap per case (parameter sweeps).
        #[arg(long)]
        report_only: bool,
        #[command(flatten)]
        opts: OptArgs,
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
    /// Measure the automatic choice of the image type (docs/UI.md, step 1) on the benchmark,
    /// where each folder has an intended type: features per case, confusion matrix, accuracy.
    Presets {
        #[arg(default_value = "testdata")]
        corpus: PathBuf,
        #[arg(long, value_enum, value_delimiter = ',', default_values_t = Variant::ALL)]
        variants: Vec<Variant>,
        #[arg(long)]
        filter: Option<String>,
        /// Print the features of every case.
        #[arg(long)]
        verbose: bool,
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
        /// Write the scenes as raw RGBA files in this directory instead (for
        /// `scripts/perf-wasm.mjs`).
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
    #[arg(long, value_enum)]
    preset: Option<PresetArg>,
    /// 0..1
    #[arg(long)]
    detail: Option<f32>,
    /// 0..1
    #[arg(long)]
    smoothness: Option<f32>,
    #[arg(long)]
    min_area: Option<u32>,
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
    /// Quality/time trade-off (pixel cap 1, 4 or 8 MP, methods)
    #[arg(long, value_enum)]
    quality: Option<QualityArg>,
    /// Largest number of pixels analyzed (0 = the cap of the quality mode)
    #[arg(long)]
    max_pixels: Option<u32>,
    /// Engine variant under measurement, `name=value` (repeatable): `ellipses`, `repeats`,
    /// `symmetries`, `repair`, `busy` (docs/ALGORITHM.md §16, §18.2).
    #[arg(long = "experiment", value_name = "NAME=VALUE")]
    experiments: Vec<String>,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum CornerArg {
    Auto,
    Sharp,
    Round,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum QualityArg {
    Fast,
    Balanced,
    Precise,
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum PresetArg {
    Logo,
    Illustration,
    Photo,
}

impl OptArgs {
    fn to_options(&self) -> Options {
        let mut o = Options::default();
        if let Some(p) = self.preset {
            o.preset = match p {
                PresetArg::Logo => Some(Preset::Logo),
                PresetArg::Illustration => Some(Preset::Illustration),
                PresetArg::Photo => Some(Preset::Photo),
            };
        }
        if let Some(v) = self.detail {
            o.detail = v;
        }
        if let Some(v) = self.smoothness {
            o.smoothness = v;
        }
        if let Some(v) = self.min_area {
            o.min_area_px = v;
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
            o.geometry = g;
        }
        o.fill_gaps = !self.no_gap_fill;
        if let Some(v) = self.scale {
            o.scale = v;
        }
        if let Some(v) = self.denoise {
            o.denoise = Some(v);
        }
        if let Some(q) = self.quality {
            o.quality = match q {
                QualityArg::Fast => Quality::Fast,
                QualityArg::Balanced => Quality::Balanced,
                QualityArg::Precise => Quality::Precise,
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

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Convert { input, output, opts } => convert(&input, output, &opts.to_options()),
        Command::Analyze { corpus, variants, filter } => bench::analyze(&bench::AnalyzeArgs {
            corpus: &corpus,
            variants: &variants,
            filter: filter.as_deref(),
        }),
        Command::Presets { corpus, variants, filter, verbose } => bench::presets(&bench::PresetArgs {
            corpus: &corpus,
            variants: &variants,
            filter: filter.as_deref(),
            verbose,
        }),
        Command::Edges { scenes, size, compare } => edgebench::edges(scenes, size, compare),
        Command::Detect { scenes, size, no_timings, dump, images } => {
            detectbench::detect_report(scenes, size, !no_timings, dump, &images)
        }
        Command::Perf { runs, images, dump, caps, golden, jpeg_case, opts } => {
            if let Some(dir) = golden {
                perfbench::golden(&dir)
            } else if jpeg_case {
                perfbench::jpeg_case(&opts.to_options())
            } else if caps {
                perfbench::caps(runs, &opts.to_options())
            } else {
                perfbench::perf(runs, &opts.to_options(), &images, dump.as_deref())
            }
        }
        Command::Calibrate { write, effort } => edgebench::calibrate(write, effort),
        Command::Score { reference, svgs } => score(&reference, &svgs),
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
            per_type,
            type_from,
            report_only,
            opts,
        } => {
            let per_type = per_type.map(|p| bench::PerType::load(&p, type_from)).transpose()?;
            bench::run(&bench::EvalArgs {
                corpus: &corpus,
                out: &out,
                baseline: baseline.as_deref(),
                max_regression,
                variants: &variants,
                filter: filter.as_deref(),
                options: &opts.to_options(),
                retrace,
                per_type: per_type.as_ref(),
                report_only,
            })
        }
    }
}

fn score(reference: &Path, svgs: &[PathBuf]) -> Result<()> {
    let source = bench::load_raster(reference)?;
    println!(
        "{} ({} x {})\n{:<40} {:>8} {:>8} {:>8} {:>7} {:>8} {:>9} {:>10}",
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
        "bytes"
    );
    for path in svgs {
        let svg = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let m = openvectorizer_eval::evaluate(&source, &svg)
            .with_context(|| format!("rendering {}", path.display()))?;
        let segments = openvectorizer_eval::segments(&svg)?;
        println!(
            "{:<40} {:>8.3} {:>8.2} {:>8.2} {:>7} {:>8} {:>9} {:>10}",
            path.display(),
            m.delta_e_mean,
            m.delta_e_p95,
            m.psnr,
            m.paths,
            m.nodes,
            segments,
            m.bytes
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
    Ok(())
}
