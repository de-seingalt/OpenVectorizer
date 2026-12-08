//! Quality benchmark (`openvectorizer eval`).
//!
//! Each ground-truth SVG is rendered once at its declared size: that render is the
//! **reference**. Degraded **variants** of it (JPEG artifacts, low resolution, blur,
//! noise) are fed to the engine, and the result is always compared to the clean
//! reference — like a real user feeding a damaged logo and expecting the clean one.
//! Plain raster files (no ground truth) only run the `clean` variant against themselves.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use image::{DynamicImage, ImageFormat, imageops::FilterType};
use openvectorizer_core::{AssocReport, Options, Preset, RgbaImage, Session, vectorize, vectorize_traced};
use openvectorizer_eval::{Metrics, evaluate, heatmap, render_svg_with, usvg};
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

    fn name(self) -> &'static str {
        match self {
            Variant::Clean => "clean",
            Variant::Jpeg75 => "jpeg75",
            Variant::Jpeg35 => "jpeg35",
            Variant::Half => "half",
            Variant::Blur => "blur",
            Variant::Noise => "noise",
        }
    }

    fn apply(self, reference: &RgbaImage) -> Result<RgbaImage> {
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

fn svg_size(svg: &str) -> Option<(u32, u32)> {
    let tag = &svg[svg.find("<svg")?..];
    let tag = &tag[..tag.find('>')?];
    let attr = |name: &str| -> Option<u32> {
        let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
        let val = &tag[start..];
        val[..val.find('"')?].trim_end_matches("px").parse::<f64>().ok().map(|v| v.round() as u32)
    };
    Some((attr("width")?, attr("height")?))
}

struct Source {
    path: PathBuf,
    /// Report key prefix, e.g. `corpus/flags/fr.svg`.
    name: String,
    /// Parent directory name, e.g. `flags`.
    category: String,
    ground_truth: bool,
}

fn collect(root: &Path, dir: &Path, acc: &mut Vec<Source>) -> Result<()> {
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
    /// With `--per-type`: the image type whose settings the case was traced with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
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
        }
        if s.cases > 0 {
            s.mean_delta_e /= s.cases as f64;
            s.mean_p95 /= s.cases as f64;
        }
        s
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
    /// Settings per image type, applied over `options` (docs/research/07-image-type-evaluation.md).
    pub per_type: Option<&'a PerType>,
    /// Write only report.json (no SVG, input or heatmap per case): parameter sweeps.
    pub report_only: bool,
}

/// Where the image type of a case comes from, for `--per-type`.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeFrom {
    /// The type intended for the benchmark folder (an oracle).
    Folder,
    /// The engine's automatic choice (`Session::auto_preset`), made with `options`.
    Detector,
}

/// Settings per image type: partial `Options` in JSON (camelCase, as saved by the app), keyed
/// `logo`, `illustration`, `photo`; a type without an entry keeps the base options.
pub struct PerType {
    pub settings: Vec<(Preset, serde_json::Value)>,
    pub from: TypeFrom,
}

impl PerType {
    /// Read a JSON file `{"logo": {...}, "illustration": {...}, "photo": {...}}`.
    ///
    /// # Errors
    /// Returns an error for an unreadable file or an unknown type.
    pub fn load(path: &Path, from: TypeFrom) -> Result<Self> {
        let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let raw: BTreeMap<String, serde_json::Value> =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let mut settings = Vec::new();
        for (name, value) in raw {
            let preset: Preset = serde_json::from_value(serde_json::Value::String(name.clone()))
                .with_context(|| format!("{}: unknown image type {name}", path.display()))?;
            settings.push((preset, value));
        }
        Ok(Self { settings, from })
    }

    /// `base` with the settings of `preset` over it, and the preset set.
    fn options(&self, base: &Options, preset: Preset) -> Result<Options> {
        let mut value = serde_json::to_value(base)?;
        if let Some((_, over)) = self.settings.iter().find(|(p, _)| *p == preset) {
            merge(&mut value, over);
        }
        let mut o: Options = serde_json::from_value(value).context("per-type settings")?;
        o.experimental = base.experimental; // not serialized
        o.preset = Some(preset);
        Ok(o)
    }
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

/// Vectorize one case: with the base options, or with those of its image type (`--per-type`).
fn trace_case(
    args: &EvalArgs,
    input: &RgbaImage,
    category: &str,
    clock: &mut dyn FnMut() -> f64,
) -> Result<(openvectorizer_core::Output, openvectorizer_core::Trace, Option<Preset>)> {
    if let Some(p) = args.per_type {
        let (r, t, preset) = vectorize_per_type(input, args.options, p, category, clock)?;
        Ok((r, t, Some(preset)))
    } else {
        let (r, t) = vectorize_traced(input, args.options, false, clock)?;
        Ok((r, t, None))
    }
}

/// Vectorize `input` with the settings of its image type: the type from the folder or from the
/// automatic choice on a session with the base options, which is then renewed for the type's.
fn vectorize_per_type(
    input: &RgbaImage,
    base: &Options,
    per_type: &PerType,
    category: &str,
    clock: &mut dyn FnMut() -> f64,
) -> Result<(openvectorizer_core::Output, openvectorizer_core::Trace, Preset)> {
    let session = Session::new(input, &base.validated()?, clock)?;
    let preset = match per_type.from {
        TypeFrom::Folder => intended_preset(category),
        TypeFrom::Detector => session.auto_preset().preset,
    };
    let options = per_type.options(base, preset)?;
    let session = session.renew(input, &options, clock)?;
    let (output, trace) = session.trace(&options, false, clock)?;
    Ok((output, trace, preset))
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
        "{:<40} {:>8} {:>8} {:>7} {:>6} {:>7} {:>6}",
        "case", "ΔE mean", "ΔE p95", "PSNR", "paths", "nodes", "ms"
    );
    for src in &sources {
        let reference = if src.ground_truth {
            let svg = fs::read_to_string(&src.path)?;
            let (w, h) = svg_size(&svg)
                .with_context(|| format!("{}: root <svg> needs width and height", src.path.display()))?;
            render_svg_with(&svg, w, h, &svg_options)
                .with_context(|| format!("rendering {}", src.path.display()))?
        } else {
            load_raster(&src.path)?
        };
        let applicable = variants.iter().copied().filter(|v| src.ground_truth || *v == Variant::Clean);
        for variant in applicable {
            let key = format!("{}@{}", src.name, variant.name());
            let input = variant.apply(&reference)?;
            let t = Instant::now();
            let mut clock = || t.elapsed().as_secs_f64() * 1000.0;
            let (result, trace, preset) =
                trace_case(args, &input, &src.category, &mut clock).with_context(|| key.clone())?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let trace_ms = trace.timings.iter().filter(|(n, _)| *n == "tracing").map(|(_, ms)| ms).sum();
            let st = stages.entry(variant.name()).or_default();
            for (name, ms) in &trace.timings {
                *st.0.entry(name).or_default() += ms;
            }
            st.1.add(&trace.association);
            let metrics =
                evaluate(&reference, &result.svg).with_context(|| format!("evaluating output of {key}"))?;
            if !args.report_only {
                write_outputs(args.out, &key, &input, &reference, &result.svg)?;
            }
            println!(
                "{:<40} {:>8.2} {:>8.2} {:>7.2} {:>6} {:>7} {:>6.0}",
                key,
                metrics.delta_e_mean,
                metrics.delta_e_p95,
                metrics.psnr,
                metrics.paths,
                metrics.nodes,
                ms
            );
            categories.entry(src.category.clone()).or_default().push(key.clone());
            let retrace_ms =
                if args.retrace { retrace(&input, args.options).with_context(|| key.clone())? } else { 0.0 };
            cases.insert(key, CaseResult { metrics, ms, trace_ms, retrace_ms, preset });
        }
    }

    let by_variant = variants
        .iter()
        .map(|v| {
            let suffix = format!("@{}", v.name());
            (
                v.name().to_owned(),
                Summary::of(cases.iter().filter(|(k, _)| k.ends_with(&suffix)).map(|(_, r)| r)),
            )
        })
        .filter(|(_, s)| s.cases > 0)
        .collect();
    let by_category =
        categories.iter().map(|(c, keys)| (c.clone(), Summary::of(keys.iter().map(|k| &cases[k])))).collect();
    let report = Report { overall: Summary::of(cases.values()), by_variant, by_category, cases };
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
        "<p>{} cases · mean ΔE <b>{:.3}</b> · p95 {:.3} · {} nodes. Sorted from worst to best. Red/yellow = error.</p>",
        r.overall.cases, r.overall.mean_delta_e, r.overall.mean_p95, r.overall.total_nodes
    );
    html.push_str(r#"<input placeholder="Filter (e.g. flags, @jpeg35)" oninput="for(const t of document.querySelectorAll('tbody tr'))t.hidden=!t.dataset.k.includes(this.value)">"#);
    html.push_str("<table><thead><tr><th>Case</th><th>Input</th><th>SVG</th><th>Error</th><th class=n>ΔE</th><th class=n>p95</th><th class=n>nodes</th></tr></thead><tbody>");
    for (key, c) in rows {
        let stem = output_stem(key);
        let _ = write!(
            html,
            r#"<tr data-k="{key}"><td>{key}</td><td><img src="{stem}.in.png" loading=lazy></td><td><img src="{stem}.out.svg" loading=lazy></td><td><img src="{stem}.diff.png" loading=lazy></td><td class=n>{:.2}</td><td class=n>{:.2}</td><td class=n>{}</td></tr>"#,
            c.metrics.delta_e_mean, c.metrics.delta_e_p95, c.metrics.nodes
        );
    }
    html.push_str("</tbody></table>");
    html
}

fn write_outputs(out: &Path, key: &str, input: &RgbaImage, reference: &RgbaImage, svg: &str) -> Result<()> {
    let stem = out.join(output_stem(key));
    if let Some(dir) = stem.parent() {
        fs::create_dir_all(dir)?;
    }
    let with = |suffix: &str| PathBuf::from(format!("{}.{suffix}", stem.display()));
    fs::write(with("out.svg"), svg)?;
    save_png(&with("in.png"), input)?;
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
    let g = options.geometry;
    let other = Options { geometry: if g > 0.5 { g - 0.25 } else { g + 0.25 }, ..options.clone() };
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
    println!("\n{:<16} {:>6} {:>9} {:>9} {:>9}", "", "cases", "ΔE mean", "ΔE p95", "nodes");
    let row = |name: &str, s: &Summary| {
        println!(
            "{:<16} {:>6} {:>9.3} {:>9.3} {:>9}",
            name, s.cases, s.mean_delta_e, s.mean_p95, s.total_nodes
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
    println!(
        "\nvs baseline: ΔE {:+.3}  p95 {:+.3}  nodes {:+.1}%  SVG size {:+.1}%",
        d,
        report.overall.mean_p95 - base.overall.mean_p95,
        nodes * 100.0,
        bytes * 100.0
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
            s.pixel_art += usize::from(a.info.pixel_art.is_some());
            if let Some(g) = a.info.pixel_art {
                pixel_art.push(format!("{}@{} cell {}", src.name, variant.name(), g.cell));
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

pub struct PresetArgs<'a> {
    pub corpus: &'a Path,
    pub variants: &'a [Variant],
    pub filter: Option<&'a str>,
    pub verbose: bool,
}

/// The image type intended for a benchmark folder.
fn intended_preset(category: &str) -> Preset {
    match category {
        "photos" => Preset::Photo,
        "illustrations" | "drawings" | "emblems" => Preset::Illustration,
        _ => Preset::Logo,
    }
}

/// The automatic choice of the image type on the benchmark (docs/UI.md, step 1): each case's
/// features and choice, the confusion matrix and the accuracy, overall and on the clean inputs.
pub fn presets(args: &PresetArgs) -> Result<()> {
    let mut sources = Vec::new();
    collect(args.corpus, args.corpus, &mut sources)?;
    sources.retain(|s| args.filter.is_none_or(|f| s.name.contains(f)));
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    let mut svg_options = usvg::Options::default();
    let fonts = args.corpus.join("fonts");
    if fonts.is_dir() {
        svg_options.fontdb_mut().load_fonts_dir(&fonts);
    }
    let presets = [Preset::Logo, Preset::Illustration, Preset::Photo];
    let index = |p: Preset| presets.iter().position(|&q| q == p).unwrap_or(0);
    let mut confusion = [[0u32; 3]; 3];
    let mut clean = [0u32; 2];
    let mut wrong = Vec::new();
    if args.verbose {
        println!(
            "{:<52} {:>12} {:>12} {:>6} {:>6} {:>6} {:>8} {:>5}",
            "case", "intended", "chosen", "colors", "soft", "busy", "strokes", "conf"
        );
    }
    for src in &sources {
        let reference = if src.ground_truth {
            let svg = fs::read_to_string(&src.path)?;
            let (w, h) = svg_size(&svg)
                .with_context(|| format!("{}: root <svg> needs width and height", src.path.display()))?;
            render_svg_with(&svg, w, h, &svg_options)?
        } else {
            load_raster(&src.path)?
        };
        let applicable = args.variants.iter().copied().filter(|v| src.ground_truth || *v == Variant::Clean);
        for variant in applicable {
            let input = variant.apply(&reference)?;
            let session = Session::new(&input, &Options::default(), &mut || 0.0)?;
            let choice = session.auto_preset();
            let intended = intended_preset(&src.category);
            confusion[index(intended)][index(choice.preset)] += 1;
            let key = format!("{}@{}", src.name, variant.name());
            if variant == Variant::Clean {
                clean[0] += 1;
                clean[1] += u32::from(choice.preset == intended);
            }
            if choice.preset != intended {
                wrong.push(format!("{key}: {:?} chosen, {intended:?} intended", choice.preset));
            }
            if args.verbose {
                let f = choice.features;
                println!(
                    "{:<52} {:>12} {:>12} {:>6} {:>6.3} {:>6.3} {:>8.0} {:>5.2}",
                    key,
                    format!("{intended:?}"),
                    format!("{:?}", choice.preset),
                    f.colors,
                    f.soft,
                    f.busy,
                    f.strokes,
                    choice.confidence
                );
            }
        }
    }
    println!("\nAutomatic image type: rows intended, columns chosen");
    println!("{:<14} {:>8} {:>13} {:>8}", "", "Logo", "Illustration", "Photo");
    for (i, p) in presets.iter().enumerate() {
        let r = confusion[i];
        println!("{:<14} {:>8} {:>13} {:>8}", format!("{p:?}"), r[0], r[1], r[2]);
    }
    let total: u32 = confusion.iter().flatten().sum();
    let right: u32 = (0..3).map(|i| confusion[i][i]).sum();
    println!(
        "Accuracy: {right}/{total} ({:.1} %); clean inputs: {}/{} ({:.1} %)",
        100.0 * f64::from(right) / f64::from(total.max(1)),
        clean[1],
        clean[0],
        100.0 * f64::from(clean[1]) / f64::from(clean[0].max(1))
    );
    if !wrong.is_empty() && !args.verbose {
        println!("\nMisclassified:");
        for w in &wrong {
            println!("  {w}");
        }
    }
    Ok(())
}
