//! Quality benchmark (`openvectorizer eval`).
//!
//! Each ground-truth SVG is rendered once at its declared size: that render is the
//! **reference**. Degraded **variants** of it (JPEG artifacts, low resolution, blur,
//! noise) are fed to the engine, and the result is always compared to the clean
//! reference — like a real user feeding a damaged logo and expecting the clean one.
//! Plain raster files (no ground truth) only run the `clean` variant against themselves, except
//! the photographs (`photos/`): the source photo is their reference, and its degraded variants
//! are compared to it like the renders of the SVGs.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use openvectorizer_core::{AssocReport, Options, RgbaImage, Session, vectorize, vectorize_traced};
use openvectorizer_eval::{Metrics, evaluate_with_map, heatmap, render_svg_with, usvg};
use serde::{Deserialize, Serialize};

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Variant {
    /// Exact render of the ground truth.
    Clean,
    /// JPEG quality 75 (typical web logo).
    Jpeg75,
    /// JPEG quality 35 (heavily compressed).
    Jpeg35,
    /// Downscaled to 50 %: the SVG must still match the full-size reference.
    Half,
    /// Gaussian blur, sigma 1.2 (scan / soft edges).
    Blur,
    /// Uniform noise ±16 per channel (deterministic).
    Noise,
}

impl Variant {
    pub const ALL: [Variant; 6] =
        [Variant::Clean, Variant::Jpeg75, Variant::Jpeg35, Variant::Half, Variant::Blur, Variant::Noise];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Variant::Clean => "clean",
            Variant::Jpeg75 => "jpeg75",
            Variant::Jpeg35 => "jpeg35",
            Variant::Half => "half",
            Variant::Blur => "blur",
            Variant::Noise => "noise",
        }
    }

    pub(crate) fn apply(self, reference: &RgbaImage) -> Result<RgbaImage> {
        let img = to_dynamic(reference)?;
        let out = match self {
            Variant::Clean => img,
            Variant::Jpeg75 => jpeg(&img, 75)?,
            Variant::Jpeg35 => jpeg(&img, 35)?,
            Variant::Half => {
                img.resize_exact((img.width() / 2).max(1), (img.height() / 2).max(1), FilterType::Triangle)
            }
            Variant::Blur => img.blur(1.2),
            Variant::Noise => DynamicImage::ImageRgba8(noise(img.to_rgba8(), 16)),
        };
        from_dynamic(out)
    }
}

pub(crate) fn to_dynamic(img: &RgbaImage) -> Result<DynamicImage> {
    let buf = image::RgbaImage::from_raw(img.width(), img.height(), img.data().to_vec())
        .context("invalid RGBA buffer")?;
    Ok(DynamicImage::ImageRgba8(buf))
}

pub(crate) fn from_dynamic(img: DynamicImage) -> Result<RgbaImage> {
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(RgbaImage::new(w, h, rgba.into_raw())?)
}

/// JPEG has no alpha: flatten on white first, like most real-world JPEG logos.
pub(crate) fn jpeg(img: &DynamicImage, quality: u8) -> Result<DynamicImage> {
    let mut rgba = img.to_rgba8();
    for p in rgba.pixels_mut() {
        let a = u16::from(p[3]);
        for c in 0..3 {
            p[c] = ((u16::from(p[c]) * a + 255 * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
    let rgb = DynamicImage::ImageRgba8(rgba).to_rgb8();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality).encode_image(&rgb)?;
    Ok(image::load(Cursor::new(bytes), ImageFormat::Jpeg)?)
}

fn noise(mut img: image::RgbaImage, amplitude: i32) -> image::RgbaImage {
    let mut state: u32 = 0x9E37_79B9; // fixed seed: results must be reproducible
    for p in img.pixels_mut() {
        for c in 0..3 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let delta = (state % (2 * amplitude as u32 + 1)) as i32 - amplitude;
            p[c] = (i32::from(p[c]) + delta).clamp(0, 255) as u8;
        }
    }
    img
}

pub fn load_raster(path: &Path) -> Result<RgbaImage> {
    let img = image::open(path).with_context(|| format!("decoding {}", path.display()))?;
    from_dynamic(img)
}

pub(crate) fn svg_size(svg: &str) -> Option<(u32, u32)> {
    let tag = &svg[svg.find("<svg")?..];
    let tag = &tag[..tag.find('>')?];
    let attr = |name: &str| -> Option<u32> {
        let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        let val = &tag[start..];
        val[..val.find('"')?].trim_end_matches("px").parse::<f64>().ok().map(|v| v.round() as u32)
    };
    Some((attr("width")?, attr("height")?))
}

pub(crate) struct Source {
    pub(crate) path: PathBuf,
    /// Report key prefix, e.g. `corpus/flags/fr.svg`.
    pub(crate) name: String,
    /// Parent directory name, e.g. `flags`.
    pub(crate) category: String,
    pub(crate) ground_truth: bool,
}

pub(crate) fn collect(root: &Path, dir: &Path, acc: &mut Vec<Source>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            collect(root, &path, acc)?;
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase) else {
            continue;
        };
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "svg") {
            continue;
        }
        let name = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        let category = path
            .parent()
            .and_then(Path::file_name)
            .map_or_else(|| "root".into(), |s| s.to_string_lossy().into_owned());
        acc.push(Source { ground_truth: ext == "svg", path, name, category });
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct CaseResult {
    #[serde(flatten)]
    pub metrics: Metrics,
    pub ms: f64,
    /// Stages G to J alone (ms): what a change of Geometry, Scale or Smoothness costs (§14.2).
    #[serde(default)]
    pub trace_ms: f64,
    /// With `--retrace`: the whole of a second tracing after a change of Geometry (ms).
    #[serde(default)]
    pub retrace_ms: f64,
    /// Size of the input as a lossless PNG-24 ([`png_bytes`]): the size reference of the SVG.
    #[serde(default)]
    pub png_bytes: u32,
}

impl CaseResult {
    /// SVG bytes / bytes of the input as a lossless PNG-24 (docs/ALGORITHM.md §20); `None` for
    /// reports older than the measurement.
    pub fn size_ratio(&self) -> Option<f64> {
        (self.png_bytes > 0).then(|| f64::from(self.metrics.bytes) / f64::from(self.png_bytes))
    }
}

/// The size of `img` as a lossless PNG: RGB (PNG-24) when every pixel is opaque, RGBA otherwise;
/// `image`'s PNG encoder with its default compression and adaptive filtering, deterministic.
pub fn png_bytes(img: &RgbaImage) -> Result<u32> {
    use image::ImageEncoder as _;
    use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
    let opaque = img.data().as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let mut out = Vec::new();
    let enc = PngEncoder::new_with_quality(&mut out, CompressionType::Default, PngFilter::Adaptive);
    if opaque {
        let rgb: Vec<u8> = img.data().as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
        enc.write_image(&rgb, img.width(), img.height(), image::ExtendedColorType::Rgb8)?;
    } else {
        enc.write_image(img.data(), img.width(), img.height(), image::ExtendedColorType::Rgba8)?;
    }
    Ok(u32::try_from(out.len())?)
}

/// Mean, median and 95th percentile of the size ratios of some cases, with the share above 1.
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy)]
pub struct RatioStats {
    pub mean: f64,
    pub median: f64,
    pub p95: f64,
    /// Share of the cases whose SVG is larger than the PNG-24.
    pub above_one: f64,
}

impl RatioStats {
    fn of<'a>(results: impl Iterator<Item = &'a CaseResult>) -> Option<Self> {
        let mut r: Vec<f64> = results.filter_map(CaseResult::size_ratio).collect();
        if r.is_empty() {
            return None;
        }
        r.sort_by(f64::total_cmp);
        let n = r.len();
        let at = |q: f64| r[((n as f64 * q) as usize).min(n - 1)];
        Some(RatioStats {
            mean: r.iter().sum::<f64>() / n as f64,
            median: at(0.5),
            p95: at(0.95),
            above_one: r.iter().filter(|&&x| x > 1.0).count() as f64 / n as f64,
        })
    }
}

#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy)]
pub struct Summary {
    pub cases: usize,
    pub mean_delta_e: f64,
    pub mean_p95: f64,
    pub total_nodes: u64,
    /// Total size of the SVG documents (bytes).
    #[serde(default)]
    pub total_bytes: u64,
    /// SVG size against the input as a lossless PNG-24, per case.
    #[serde(default)]
    pub size_ratio: Option<RatioStats>,
    /// Total time of the vectorizations (ms).
    #[serde(default)]
    pub total_ms: f64,
    /// Mean of the gradient seams per case (crack px per megapixel, docs/ALGORITHM.md §20.4).
    #[serde(default)]
    pub mean_seam_per_mp: f64,
    /// Cases with at least one salient zone, and over them the means of the salient-zone ΔE
    /// (mean and p95 per case) and of the share of salient zones lost.
    #[serde(default)]
    pub salient_cases: usize,
    #[serde(default)]
    pub mean_salient_delta_e: f64,
    #[serde(default)]
    pub mean_salient_p95: f64,
    #[serde(default)]
    pub mean_salient_lost: f64,
    /// Cases with a colorful source, and over them the mean ratio of the output's colorfulness to
    /// the source's (below 1: the output is duller).
    #[serde(default)]
    pub colorful_cases: usize,
    #[serde(default)]
    pub mean_colorfulness_ratio: f64,
}

impl Summary {
    fn of<'a>(results: impl Iterator<Item = &'a CaseResult>) -> Self {
        let mut s = Summary::default();
        for r in results {
            s.cases += 1;
            s.mean_delta_e += r.metrics.delta_e_mean;
            s.mean_p95 += r.metrics.delta_e_p95;
            s.total_nodes += u64::from(r.metrics.nodes);
            s.total_bytes += u64::from(r.metrics.bytes);
            s.total_ms += r.ms;
            s.mean_seam_per_mp += r.metrics.seam_per_mp;
            if let Some(lost) = r.metrics.salient_lost_share() {
                s.salient_cases += 1;
                s.mean_salient_delta_e += r.metrics.salient_delta_e_mean;
                s.mean_salient_p95 += r.metrics.salient_delta_e_p95;
                s.mean_salient_lost += lost;
            }
            if let Some(ratio) = r.metrics.colorfulness_ratio() {
                s.colorful_cases += 1;
                s.mean_colorfulness_ratio += ratio;
            }
        }
        if s.cases > 0 {
            s.mean_delta_e /= s.cases as f64;
            s.mean_p95 /= s.cases as f64;
            s.mean_seam_per_mp /= s.cases as f64;
        }
        if s.salient_cases > 0 {
            let n = s.salient_cases as f64;
            s.mean_salient_delta_e /= n;
            s.mean_salient_p95 /= n;
            s.mean_salient_lost /= n;
        }
        if s.colorful_cases > 0 {
            s.mean_colorfulness_ratio /= s.colorful_cases as f64;
        }
        s
    }

    fn with_ratio<'a>(results: impl Iterator<Item = &'a CaseResult> + Clone) -> Self {
        Summary { size_ratio: RatioStats::of(results.clone()), ..Summary::of(results) }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Report {
    pub overall: Summary,
    pub by_variant: BTreeMap<String, Summary>,
    pub by_category: BTreeMap<String, Summary>,
    /// Key: `<source path>@<variant>`.
    pub cases: BTreeMap<String, CaseResult>,
}

pub struct EvalArgs<'a> {
    pub corpus: &'a Path,
    pub out: &'a Path,
    pub baseline: Option<&'a Path>,
    pub max_regression: f64,
    pub variants: &'a [Variant],
    pub filter: Option<&'a str>,
    pub options: &'a Options,
    /// Also time a second tracing after a change of Geometry, with the memo of the session (R7),
    /// and check it against a fresh vectorization.
    pub retrace: bool,
    /// Write only report.json (no SVG, input or heatmap per case): parameter sweeps.
    pub report_only: bool,
    /// Sources measured at once, on as many threads.
    pub jobs: usize,
    /// Measurement of the linear chain (docs/research/14-linear-chain.md): the input is cleaned
    /// at this strength (negative: the study's adaptive rule) before the engine reads it, with
    /// the classification and the noise level of the image before the clean-up.
    pub pre_clean: Option<f32>,
}

/// \[budget] Default of `eval --jobs`: a quarter of the cores, at most two, so that a benchmark
/// leaves the machine usable (docs/research/09-memory.md).
pub fn default_jobs() -> usize {
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 4).clamp(1, 2))
}

/// Options from a JSON file of partial options (camelCase, as the app sends them) merged over
/// the defaults; unknown fields are ignored, like the app's (old saved settings still load).
///
/// # Errors
/// Returns an error for an unreadable file or invalid values.
pub fn options_file(path: &Path) -> Result<Options> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let over: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let mut value = serde_json::to_value(Options::default())?;
    merge(&mut value, &over);
    Ok(serde_json::from_value(value)?)
}

/// Recursive merge of JSON objects: `over`'s fields replace `base`'s.
fn merge(base: &mut serde_json::Value, over: &serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(k) {
                    Some(slot) => merge(slot, v),
                    None => {
                        b.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (b, o) => *b = o.clone(),
    }
}

pub fn run(args: &EvalArgs) -> Result<()> {
    let mut sources = Vec::new();
    collect(args.corpus, args.corpus, &mut sources)?;
    sources.retain(|s| args.filter.is_none_or(|f| s.name.contains(f)));
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    if sources.is_empty() {
        bail!("no images found in {}", args.corpus.display());
    }
    let mut variants = args.variants.to_vec();
    variants.sort();
    variants.dedup();

    // Fonts for ground-truth SVGs with <text>: only the corpus' own fonts, never system fonts.
    let mut svg_options = usvg::Options::default();
    let fonts = args.corpus.join("fonts");
    if fonts.is_dir() {
        svg_options.fontdb_mut().load_fonts_dir(&fonts);
    }

    let mut cases = BTreeMap::new();
    let mut categories: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut stages: BTreeMap<&'static str, (BTreeMap<&'static str, f64>, AssocReport)> = BTreeMap::new();
    println!(
        "{:<40} {:>8} {:>8} {:>7} {:>6} {:>7} {:>6} {:>8} {:>8} {:>7} {:>6}",
        "case", "ΔE mean", "ΔE p95", "PSNR", "paths", "nodes", "ms", "seam/MP", "sal. ΔE", "lost", "color"
    );
    // The sources run on `jobs` threads; their cases are printed and gathered in the order of the
    // sources, so the report does not depend on the number of threads (the times do: with more
    // than one job, they measure a loaded machine).
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (send, receive) = std::sync::mpsc::channel::<(usize, Result<Vec<Case>>)>();
    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..args.jobs.clamp(1, sources.len()) {
            let send = send.clone();
            let (next, sources, variants, svg_options) = (&next, &sources, &variants, &svg_options);
            scope.spawn(move || {
                loop {
                    let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(src) = sources.get(k) else { break };
                    let result = run_source(args, src, variants, svg_options);
                    let failed = result.is_err();
                    if send.send((k, result)).is_err() || failed {
                        // On an error, the other threads stop at their next source.
                        next.store(sources.len(), std::sync::atomic::Ordering::Relaxed);
                        break;
                    }
                }
            });
        }
        drop(send);
        let mut pending = BTreeMap::new();
        let mut printed = 0;
        for (k, result) in receive {
            pending.insert(k, result?);
            while let Some(done) = pending.remove(&printed) {
                for c in done {
                    print_case(&c);
                    let st = stages.entry(c.variant).or_default();
                    for (name, ms) in &c.timings {
                        *st.0.entry(name).or_default() += ms;
                    }
                    st.1.add(&c.association);
                    categories.entry(sources[printed].category.clone()).or_default().push(c.key.clone());
                    cases.insert(c.key, c.result);
                }
                printed += 1;
            }
        }
        Ok(())
    })?;

    let by_variant = variants
        .iter()
        .map(|v| {
            let suffix = format!("@{}", v.name());
            (
                v.name().to_owned(),
                Summary::with_ratio(cases.iter().filter(|(k, _)| k.ends_with(&suffix)).map(|(_, r)| r)),
            )
        })
        .filter(|(_, s)| s.cases > 0)
        .collect();
    let by_category = categories
        .iter()
        .map(|(c, keys)| (c.clone(), Summary::with_ratio(keys.iter().map(|k| &cases[k]))))
        .collect();
    let report = Report { overall: Summary::with_ratio(cases.values()), by_variant, by_category, cases };
    print_summary(&report);
    print_stages(&stages);
    print_retrace(&report, |c| c.trace_ms, "Stages G–J per image");
    if args.retrace {
        print_retrace(&report, |c| c.retrace_ms, "Second tracing after a change of Geometry (memo R7)");
    }
    write_report(args, &report)?;

    if let Some(path) = args.baseline {
        let base: Report = serde_json::from_str(&fs::read_to_string(path)?).with_context(|| {
            format!("parsing baseline {} (regenerate it if the format changed)", path.display())
        })?;
        compare(&report, &base, args.max_regression)?;
    }
    Ok(())
}

fn print_case(c: &Case) {
    let m = &c.result.metrics;
    println!(
        "{:<40} {:>8.2} {:>8.2} {:>7.2} {:>6} {:>7} {:>6.0} {:>8.0} {:>8.2} {:>7} {:>6}",
        c.key,
        m.delta_e_mean,
        m.delta_e_p95,
        m.psnr,
        m.paths,
        m.nodes,
        c.result.ms,
        m.seam_per_mp,
        m.salient_delta_e_mean,
        format!("{}/{}", m.salient_lost, m.salient_zones),
        m.colorfulness_ratio().map_or(String::new(), |q| format!("{q:.2}"))
    );
}

/// One case of the benchmark, as a worker thread of [`run`] measured it.
struct Case {
    key: String,
    variant: &'static str,
    result: CaseResult,
    timings: Vec<(&'static str, f64)>,
    association: AssocReport,
}

/// The cases of one source: its reference rendered once, then each applicable variant vectorized
/// and scored (and written unless `report_only`).
fn run_source(
    args: &EvalArgs,
    src: &Source,
    variants: &[Variant],
    svg_options: &usvg::Options,
) -> Result<Vec<Case>> {
    let reference = if src.ground_truth {
        let svg = fs::read_to_string(&src.path)?;
        let (w, h) = svg_size(&svg)
            .with_context(|| format!("{}: root <svg> needs width and height", src.path.display()))?;
        render_svg_with(&svg, w, h, svg_options)
            .with_context(|| format!("rendering {}", src.path.display()))?
    } else {
        load_raster(&src.path)?
    };
    let degradable = src.ground_truth || src.category == "photos";
    let mut cases = Vec::new();
    for variant in variants.iter().copied().filter(|v| degradable || *v == Variant::Clean) {
        let key = format!("{}@{}", src.name, variant.name());
        let input = variant.apply(&reference)?;
        let (prepared, options, setup_ms) = match args.pre_clean {
            Some(rule) => pre_clean(&input, args.options, rule, &key),
            None => (None, args.options.clone(), 0.0),
        };
        let t = Instant::now();
        let mut clock = || t.elapsed().as_secs_f64() * 1000.0;
        let (result, trace) =
            vectorize_traced(prepared.as_ref().unwrap_or(&input), &options, false, &mut clock)
                .with_context(|| key.clone())?;
        let ms = t.elapsed().as_secs_f64() * 1000.0 + setup_ms;
        let trace_ms = trace.timings.iter().filter(|(n, _)| *n == "tracing").map(|(_, ms)| ms).sum();
        let (metrics, map) = evaluate_with_map(&reference, &result.svg)
            .with_context(|| format!("evaluating output of {key}"))?;
        if !args.report_only {
            write_outputs(args.out, &key, &input, &reference, &result.svg, &map)?;
        }
        let retrace_ms =
            if args.retrace { retrace(&input, args.options).with_context(|| key.clone())? } else { 0.0 };
        let png_bytes = png_bytes(&input)?;
        cases.push(Case {
            key,
            variant: variant.name(),
            result: CaseResult { metrics, ms, trace_ms, retrace_ms, png_bytes },
            timings: trace.timings,
            association: trace.association,
        });
    }
    Ok(cases)
}

/// `eval --pre-clean`: the clean-up of `input` at the strength `rule` (negative: the adaptive
/// rule of `chain`), the options that keep the classification and the noise level of `input`,
/// and the clean-up's time (ms). Pixel art is not cleaned.
pub(crate) fn pre_clean(
    input: &RgbaImage,
    options: &Options,
    rule: f32,
    key: &str,
) -> (Option<RgbaImage>, Options, f64) {
    let signals = crate::chainbench::signals(input);
    let strength = if signals.pixel_art {
        0.0
    } else if rule < 0.0 {
        crate::chainbench::auto_strength(&signals)
    } else {
        rule
    };
    eprintln!("pre-clean\t{key}\t{strength}");
    let t = Instant::now();
    let cleaned = openvectorizer_core::clean_up(input, strength);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    // Research 15: `FINE_PROTECT=rule` keeps the significant ridges out of the clean-up (the
    // noise scale below still reads the unprotected clean-up, so both runs share their model).
    let protected = std::env::var("FINE_PROTECT").ok().and_then(|rule| {
        let c = cleaned.as_ref()?;
        let rule = crate::finebench::Rule::parse(&rule).ok()?;
        let (a, _) = openvectorizer_core::analysis::analyze_levels(input, true, &mut || 0.0);
        if std::env::var("FINE_PROTECT_MODE").is_ok_and(|m| m == "along") {
            let t = crate::finebench::protection_tangents(input, &a, rule, signals.noise_mid);
            return Some(crate::finebench::protect_along(input, c, &t));
        }
        let (mask, _) = crate::finebench::protection(input, &a, rule, signals.noise_mid);
        Some(crate::finebench::protect(input, c, &mask))
    });
    let mut o = options.clone();
    // The engine's own clean-up is replaced by the harness's.
    o.preprocessing.clean_strength = Some(0.0);
    if let Some(c) = &cleaned {
        o.preprocessing.jpeg = Some(signals.jpeg);
        let after = crate::chainbench::signals_noise(c);
        let k = (signals.noise_mid / after.max(1e-9)) as f32;
        o.preprocessing.noise_scale = Some(k.clamp(0.25, 4.0));
    }
    (protected.or(cleaned), o, ms)
}

/// report.json, and the visual report unless `report_only`.
fn write_report(args: &EvalArgs, report: &Report) -> Result<()> {
    fs::create_dir_all(args.out)?;
    fs::write(args.out.join("report.json"), serde_json::to_string_pretty(report)?)?;
    if args.report_only {
        println!("\nReport: {}", args.out.join("report.json").display());
    } else {
        fs::write(args.out.join("index.html"), gallery(report))?;
        println!("\nOutputs (input / SVG / error heatmap per case): {}", args.out.display());
        println!("Visual report: {}", args.out.join("index.html").display());
    }
    Ok(())
}

fn output_stem(key: &str) -> String {
    key.replace(".svg@", "@").replace(".png@", "@").replace(".jpg@", "@")
}

/// Self-contained HTML page: one row per case (input, SVG result, error heatmap), worst first.
fn gallery(r: &Report) -> String {
    let mut rows: Vec<(&String, &CaseResult)> = r.cases.iter().collect();
    rows.sort_by(|a, b| b.1.metrics.delta_e_mean.total_cmp(&a.1.metrics.delta_e_mean));
    let mut html = String::from(
        r#"<!doctype html><meta charset="utf-8"><title>OpenVectorizer — benchmark</title>
<style>body{font:14px system-ui;margin:24px;background:#fafafa}table{border-collapse:collapse}
td,th{padding:6px 10px;border-bottom:1px solid #ddd;text-align:left;vertical-align:middle}
img{height:120px;background:repeating-conic-gradient(#eee 0 25%,#fff 0 50%) 0 0/16px 16px;image-rendering:auto}
input{padding:6px;width:320px;margin-bottom:12px}.n{text-align:right;font-variant-numeric:tabular-nums}</style>
<h1>Benchmark</h1>"#,
    );
    let _ = write!(
        html,
        "<p>{} cases · mean ΔE <b>{:.3}</b> · p95 {:.3} · {} nodes · SVG {:.2} MB · {:.1} s{}. Sorted from worst to best. Red/yellow = error.</p>",
        r.overall.cases,
        r.overall.mean_delta_e,
        r.overall.mean_p95,
        r.overall.total_nodes,
        r.overall.total_bytes as f64 / 1e6,
        r.overall.total_ms / 1000.0,
        r.overall.size_ratio.map_or(String::new(), |q| format!(
            " · SVG / PNG-24 median {:.3}, p95 {:.3}, {:.0} % above 1",
            q.median,
            q.p95,
            q.above_one * 100.0
        )),
    );
    let _ = write!(
        html,
        "<p>Triage (docs/ALGORITHM.md §20.4): gradient seams {:.0} px/MP on average; salient zones in {} cases, their ΔE {:.2} (p95 {:.2}), {:.1} % of them lost; colorfulness kept {:.3} (output / source, {} colorful cases). Triage map: red = seam, green = salient zone kept, magenta = lost.</p>",
        r.overall.mean_seam_per_mp,
        r.overall.salient_cases,
        r.overall.mean_salient_delta_e,
        r.overall.mean_salient_p95,
        r.overall.mean_salient_lost * 100.0,
        r.overall.mean_colorfulness_ratio,
        r.overall.colorful_cases
    );
    html.push_str(r#"<input placeholder="Filter (e.g. flags, @jpeg35)" oninput="for(const t of document.querySelectorAll('tbody tr'))t.hidden=!t.dataset.k.includes(this.value)">"#);
    html.push_str("<table><thead><tr><th>Case</th><th>Input</th><th>SVG</th><th>Error</th><th>Triage</th><th class=n>ΔE</th><th class=n>p95</th><th class=n>nodes</th><th class=n>SVG kB</th><th class=n>SVG/PNG-24</th><th class=n>seam/MP</th><th class=n>salient ΔE</th><th class=n>lost</th><th class=n>color</th><th class=n>ms</th></tr></thead><tbody>");
    for (key, c) in rows {
        let stem = output_stem(key);
        let _ = write!(
            html,
            r#"<tr data-k="{key}"><td>{key}</td><td><img src="{stem}.in.png" loading=lazy></td><td><img src="{stem}.out.svg" loading=lazy></td><td><img src="{stem}.diff.png" loading=lazy></td><td><img src="{stem}.triage.png" loading=lazy></td><td class=n>{:.2}</td><td class=n>{:.2}</td><td class=n>{}</td><td class=n>{:.1}</td><td class=n>{}</td><td class=n>{:.0}</td><td class=n>{:.2}</td><td class=n>{}/{}</td><td class=n>{}</td><td class=n>{:.0}</td></tr>"#,
            c.metrics.delta_e_mean,
            c.metrics.delta_e_p95,
            c.metrics.nodes,
            f64::from(c.metrics.bytes) / 1e3,
            c.size_ratio().map_or(String::new(), |q| format!("{q:.3}")),
            c.metrics.seam_per_mp,
            c.metrics.salient_delta_e_mean,
            c.metrics.salient_lost,
            c.metrics.salient_zones,
            c.metrics.colorfulness_ratio().map_or(String::new(), |q| format!("{q:.2}")),
            c.ms
        );
    }
    html.push_str("</tbody></table>");
    html
}

fn write_outputs(
    out: &Path,
    key: &str,
    input: &RgbaImage,
    reference: &RgbaImage,
    svg: &str,
    triage: &RgbaImage,
) -> Result<()> {
    let stem = out.join(output_stem(key));
    if let Some(dir) = stem.parent() {
        fs::create_dir_all(dir)?;
    }
    let with = |suffix: &str| PathBuf::from(format!("{}.{suffix}", stem.display()));
    fs::write(with("out.svg"), svg)?;
    save_png(&with("in.png"), input)?;
    save_png(&with("triage.png"), triage)?;
    save_png(&with("diff.png"), &heatmap(reference, svg)?)
}

fn save_png(path: &Path, img: &RgbaImage) -> Result<()> {
    image::save_buffer(path, img.data(), img.width(), img.height(), image::ExtendedColorType::Rgba8)?;
    Ok(())
}

/// Per variant: time of each stage, and status of the boundaries (docs/ALGORITHM.md §9.3).
fn print_stages(stages: &BTreeMap<&'static str, (BTreeMap<&'static str, f64>, AssocReport)>) {
    println!("\nBoundary status (share of the boundary length off the image frame) and time per stage (s)");
    for (variant, (times, a)) in stages {
        let total = (a.real + a.posterization).max(1) as f64;
        let times: Vec<String> = times.iter().map(|(k, ms)| format!("{k} {:.1}", ms / 1000.0)).collect();
        println!(
            "@{variant:<8} real {:>5.1}%  posterization {:>5.1}%  runs: {} real, {} posterization, {} mixed  | {}",
            100.0 * a.real as f64 / total,
            100.0 * a.posterization as f64 / total,
            a.runs_real,
            a.runs_posterization,
            a.runs_mixed,
            times.join(", ")
        );
        if a.spans > 0 {
            let [lines, arcs, beziers, guided, ellipses] = a.pieces;
            println!(
                "          segmentation: {} spans, {} exact costs ({} from the memo), {} + {} runs traced twice (verification + color budget); pieces: {lines} lines, {arcs} arcs, {beziers} Béziers, {guided} on raster guides, {ellipses} free elliptic arcs",
                a.spans, a.exact_costs, a.memo_hits, a.retraced, a.over_budget
            );
            let r = &a.relations;
            println!(
                "          relations (stage I): {} lines, {} arcs; {} parallel or orthogonal, {} on an axis, {} collinear, {} equal radii, {} concentric",
                r.lines, r.arcs, r.parallel, r.axis, r.collinear, r.radius, r.concentric
            );
            let [strokes, blobs, blends, pixels, small] = a.repair;
            println!(
                "          topology repair (stage F′): {strokes} strokes, {blobs} blobs, {blends} blend bands, {pixels} pixels; {small} pixels of small regions merged (Scale)"
            );
            let [ends, prims, beziers] = a.joins;
            println!(
                "          straight joins: {ends} at span ends, {prims} between two primitives, {beziers} next to a Bézier"
            );
        }
    }
}

/// Trace `input` once, then again after a change of Geometry, in the same session (R7): the time of
/// the second tracing (ms), checked bit for bit against a fresh vectorization.
fn retrace(input: &RgbaImage, options: &Options) -> Result<f64> {
    let session = Session::new(input, options, &mut || 0.0)?;
    session.trace(options, false, &mut || 0.0)?;
    let g = options.geometry();
    let other = Options { geometry: Some(if g > 0.5 { g - 0.25 } else { g + 0.25 }), ..options.clone() };
    let t = Instant::now();
    let (again, _) = session.trace(&other, false, &mut || 0.0)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    if again.svg != vectorize(input, &other)?.svg {
        bail!("the memo of the session changed the output");
    }
    Ok(ms)
}

/// Time of stages G to J per image (a change of Geometry, Scale or Smoothness, §14.2: target
/// 300 ms), photos left out.
fn print_retrace(r: &Report, time: impl Fn(&CaseResult) -> f64, what: &str) {
    let mut times: Vec<(f64, &String)> =
        r.cases.iter().filter(|(k, _)| !k.contains("/photos/")).map(|(k, c)| (time(c), k)).collect();
    if times.is_empty() {
        return;
    }
    times.sort_by(|a, b| a.0.total_cmp(&b.0));
    let at = |q: f64| times[((times.len() - 1) as f64 * q).round() as usize].0;
    let over = times.iter().filter(|t| t.0 > 300.0).count();
    println!(
        "\n{what} (photos left out): median {:.0} ms, p95 {:.0} ms, max {:.0} ms ({}); {over} over 300 ms",
        at(0.5),
        at(0.95),
        times[times.len() - 1].0,
        times[times.len() - 1].1
    );
}

fn print_summary(r: &Report) {
    println!(
        "\n{:<16} {:>6} {:>8} {:>8} {:>10} {:>9} {:>8} {:>8} {:>8} {:>6} {:>6}   SVG/PNG-24: {:>6} {:>6} {:>6} {:>5}",
        "",
        "cases",
        "ΔE mean",
        "ΔE p95",
        "nodes",
        "SVG MB",
        "time s",
        "seam/MP",
        "sal. ΔE",
        "lost",
        "color",
        "mean",
        "median",
        "p95",
        ">1"
    );
    let row = |name: &str, s: &Summary| {
        let ratio = s.size_ratio.map_or(String::new(), |q| {
            format!(
                "   {:>11} {:>6.3} {:>6.3} {:>6.3} {:>4.0}%",
                "",
                q.mean,
                q.median,
                q.p95,
                q.above_one * 100.0
            )
        });
        println!(
            "{:<16} {:>6} {:>8.3} {:>8.3} {:>10} {:>9.2} {:>8.1} {:>8.0} {:>8.2} {:>5.1}% {:>6}{ratio}",
            name,
            s.cases,
            s.mean_delta_e,
            s.mean_p95,
            s.total_nodes,
            s.total_bytes as f64 / 1e6,
            s.total_ms / 1000.0,
            s.mean_seam_per_mp,
            s.mean_salient_delta_e,
            s.mean_salient_lost * 100.0,
            if s.colorful_cases > 0 { format!("{:.3}", s.mean_colorfulness_ratio) } else { "—".to_owned() }
        );
    };
    for (k, s) in &r.by_category {
        row(k, s);
    }
    println!();
    for (k, s) in &r.by_variant {
        row(&format!("@{k}"), s);
    }
    println!();
    row("OVERALL", &r.overall);
}

fn compare(report: &Report, base: &Report, max_regression: f64) -> Result<()> {
    let d = report.overall.mean_delta_e - base.overall.mean_delta_e;
    let nodes = report.overall.total_nodes as f64 / base.overall.total_nodes.max(1) as f64 - 1.0;
    // Older baselines have no size: summed from their cases.
    let base_bytes: u64 = base.cases.values().map(|c| u64::from(c.metrics.bytes)).sum();
    let bytes = report.overall.total_bytes as f64 / base_bytes.max(1) as f64 - 1.0;
    let base_ms: f64 = base.cases.values().map(|c| c.ms).sum();
    let ms: f64 = report.cases.values().map(|c| c.ms).sum();
    let ratio = match (report.overall.size_ratio, base.overall.size_ratio) {
        (Some(r), Some(b)) => format!(
            "  SVG/PNG-24 median {:+.3} (share > 1 {:+.1} pt)",
            r.median - b.median,
            (r.above_one - b.above_one) * 100.0
        ),
        _ => String::new(),
    };
    // Cases worse than the baseline by more than 10 % (and by more than 0.05 ΔE).
    let worse = |abs: f64| {
        report
            .cases
            .iter()
            .filter_map(|(k, c)| base.cases.get(k).map(|b| (c.metrics.delta_e_mean, b.metrics.delta_e_mean)))
            .filter(|&(c, b)| c > 1.1 * b && c - b > abs)
            .count()
    };
    // Older baselines have no triage metrics (all zero): no change shown.
    if base.overall.mean_seam_per_mp > 0.0 || base.overall.salient_cases > 0 {
        println!(
            "\nvs baseline, triage: seams {:+.0} px/MP ({:+.1}%)  salient ΔE {:+.3}  p95 {:+.3}  salient zones lost {:+.2} pt  colorfulness kept {:+.3}",
            report.overall.mean_seam_per_mp - base.overall.mean_seam_per_mp,
            (report.overall.mean_seam_per_mp / base.overall.mean_seam_per_mp.max(1e-9) - 1.0) * 100.0,
            report.overall.mean_salient_delta_e - base.overall.mean_salient_delta_e,
            report.overall.mean_salient_p95 - base.overall.mean_salient_p95,
            (report.overall.mean_salient_lost - base.overall.mean_salient_lost) * 100.0,
            report.overall.mean_colorfulness_ratio - base.overall.mean_colorfulness_ratio
        );
    }
    println!(
        "\nvs baseline: ΔE {:+.3}  p95 {:+.3}  nodes {:+.1}%  SVG size {:+.1}%{ratio}  time {:+.1}%  cases worse by >10 %: {} (and >0.05: {})",
        d,
        report.overall.mean_p95 - base.overall.mean_p95,
        nodes * 100.0,
        bytes * 100.0,
        (ms / base_ms.max(1e-9) - 1.0) * 100.0,
        worse(0.0),
        worse(0.05)
    );
    let mut changes: Vec<(f64, &String)> = report
        .cases
        .iter()
        .filter_map(|(k, c)| base.cases.get(k).map(|b| (c.metrics.delta_e_mean - b.metrics.delta_e_mean, k)))
        .filter(|(d, _)| d.abs() > 0.2)
        .collect();
    changes.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (delta, key) in changes.iter().take(5).filter(|(d, _)| *d > 0.0) {
        println!("  worse  {delta:+.2}  {key}");
    }
    for (delta, key) in changes.iter().rev().take(5).filter(|(d, _)| *d < 0.0) {
        println!("  better {delta:+.2}  {key}");
    }
    if d > max_regression {
        bail!("quality regression: mean ΔE worse by {d:.3} (> {max_regression})");
    }
    Ok(())
}

/// Arguments of `openvectorizer analyze`.
#[derive(Debug)]
pub struct AnalyzeArgs<'a> {
    pub corpus: &'a Path,
    pub variants: &'a [Variant],
    pub filter: Option<&'a str>,
}

#[derive(Default)]
struct VariantStats {
    cases: usize,
    jpeg: usize,
    pixel_art: usize,
    blockiness: Vec<f64>,
    /// Estimated noise at mid-gray, in 8-bit code units (mean of R, G, B).
    noise_codes: Vec<f64>,
    stages: BTreeMap<&'static str, f64>,
    megapixels: f64,
    peak_mb: f64,
}

/// Run the raster analysis of the custom algorithm (stages A–B) on a corpus: input
/// classification, noise estimate and per-stage timings, per variant.
pub fn analyze(args: &AnalyzeArgs) -> Result<()> {
    use openvectorizer_core::analysis::analyze;
    use openvectorizer_core::raster::oklab::{decode, decode_slope};

    let mut sources = Vec::new();
    collect(args.corpus, args.corpus, &mut sources)?;
    sources.retain(|s| s.ground_truth && args.filter.is_none_or(|f| s.name.contains(f)));
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    if sources.is_empty() {
        bail!("no ground-truth SVGs found in {}", args.corpus.display());
    }
    let mut svg_options = usvg::Options::default();
    let fonts = args.corpus.join("fonts");
    if fonts.is_dir() {
        svg_options.fontdb_mut().load_fonts_dir(&fonts);
    }
    let mut stats: BTreeMap<Variant, VariantStats> = BTreeMap::new();
    let mut misclassified = Vec::new();
    let mut pixel_art = Vec::new();
    for src in &sources {
        let svg = fs::read_to_string(&src.path)?;
        let (w, h) = svg_size(&svg)
            .with_context(|| format!("{}: root <svg> needs width and height", src.path.display()))?;
        let reference = render_svg_with(&svg, w, h, &svg_options)?;
        for &variant in args.variants {
            let input = variant.apply(&reference)?;
            let start = Instant::now();
            let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
            let (a, timings) = analyze(&input, &mut clock);
            let s = stats.entry(variant).or_default();
            s.cases += 1;
            let jpeg_input = matches!(variant, Variant::Jpeg35 | Variant::Jpeg75);
            if a.info.jpeg != jpeg_input {
                misclassified.push(format!("{}@{} score {:.3}", src.name, variant.name(), a.info.jpeg_score));
            }
            s.jpeg += usize::from(a.info.jpeg);
            if let Some(c) = openvectorizer_core::pixel::detect(&input) {
                let f = c.grid.fit();
                s.pixel_art += 1;
                pixel_art.push(format!(
                    "{}@{} cell {:.2}×{:.2} quality {:.2}",
                    src.name,
                    variant.name(),
                    f.spec.cell_width,
                    f.spec.cell_height,
                    f.quality
                ));
            }
            s.blockiness.push(a.info.jpeg_score);
            let mid = decode(0.5);
            let codes: f64 =
                a.noise.channels.iter().map(|lf| lf.sigma(mid, 1.0) / decode_slope(0.5) * 255.0).sum::<f64>()
                    / 3.0;
            s.noise_codes.push(codes);
            for (name, ms) in timings {
                *s.stages.entry(name).or_default() += ms;
            }
            let mp = f64::from(input.width()) * f64::from(input.height()) / 1e6;
            s.megapixels += mp;
            let planes = 6.0
                + a.pyramids[0].levels.iter().skip(1).map(|l| f64::from(l.width() * l.height())).sum::<f64>()
                    * 3.0
                    / (mp * 1e6);
            s.peak_mb = s.peak_mb.max(planes * mp * 4.0);
        }
    }
    print_jpeg_calibration(&stats);
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    println!(
        "{:<8} {:>5} {:>6} {:>6} {:>11} {:>12}  ms per MP by stage",
        "variant", "cases", "jpeg", "pixel", "jpeg score", "noise codes"
    );
    for (v, s) in &mut stats {
        let stages: Vec<String> =
            s.stages.iter().map(|(k, ms)| format!("{k} {:.0}", ms / s.megapixels)).collect();
        println!(
            "{:<8} {:>5} {:>6} {:>6} {:>11.3} {:>12.2}  {}",
            v.name(),
            s.cases,
            s.jpeg,
            s.pixel_art,
            median(&mut s.blockiness),
            median(&mut s.noise_codes),
            stages.join(", ")
        );
    }
    let peak = stats.values().map(|s| s.peak_mb).fold(0.0, f64::max);
    println!("\nLargest analysis (planes kept): {peak:.0} MB");
    println!("Pixel art: {}", pixel_art.join(", "));
    println!(
        "JPEG misclassified: {} of {}",
        misclassified.len(),
        stats.values().map(|s| s.cases).sum::<usize>()
    );
    for m in misclassified.iter().take(20) {
        println!("  {m}");
    }
    Ok(())
}

/// Distribution of the JPEG score per variant, and detection rates around the threshold.
fn print_jpeg_calibration(stats: &BTreeMap<Variant, VariantStats>) {
    for (v, s) in stats {
        let mut b = s.blockiness.clone();
        b.sort_by(f64::total_cmp);
        let q = |f: f64| b[((b.len() - 1) as f64 * f) as usize];
        println!(
            "{:<8} score quantiles 10% {:.2} 25% {:.2} 50% {:.2} 75% {:.2} 90% {:.2}",
            v.name(),
            q(0.1),
            q(0.25),
            q(0.5),
            q(0.75),
            q(0.9)
        );
    }
    for t in [1.02, 1.04, 1.06, 1.08, 1.10, 1.15, 1.2] {
        let (mut tp, mut pos, mut fp, mut neg) = (0, 0, 0, 0);
        for (v, s) in stats {
            let n = s.blockiness.iter().filter(|&&b| b >= t).count();
            if matches!(v, Variant::Jpeg35 | Variant::Jpeg75) {
                tp += n;
                pos += s.blockiness.len();
            } else {
                fp += n;
                neg += s.blockiness.len();
            }
        }
        println!("threshold {t:.2}: JPEG found {tp}/{pos}, false alarms {fp}/{neg}");
    }
}
