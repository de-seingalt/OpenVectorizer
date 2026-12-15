//! `openvectorizer edges` and `openvectorizer calibrate`: measurement and calibration of the
//! sub-pixel edge detection on synthetic scenes (docs/ALGORITHM.md §13.1).

use std::fs;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use anyhow::{Context, Result};
use openvectorizer_core::analysis::{Analysis, analyze, analyze_classified};
use openvectorizer_core::calib::Tables;
use openvectorizer_core::calib::generate::{calibrate as generate, to_rust};
use openvectorizer_core::edges::eval::{
    Accuracy, Content, Truth, accuracy, corner_radius, noise_sigma, ridge_accuracy, scene, weakest_contrast,
};
use openvectorizer_core::edges::{BlurMethod, Detection, EdgeConfig, Edges, LocSpace, Localizer, detect};
use openvectorizer_core::num::rng::Pcg32;
use openvectorizer_core::raster::Plane;
use openvectorizer_core::synth::degrade::{blur, gaussian, noise, upscale_bilinear};
use openvectorizer_core::synth::random::{ALL_KINDS, scene as random_scene};
use openvectorizer_core::synth::{Blend, Fill, Geom, Scene, Shape, quantize};
use openvectorizer_core::{Options, RgbaImage, cleaned_reading};

use crate::bench::{from_dynamic, jpeg, to_dynamic};

/// A degradation of a rendered scene.
#[derive(Clone, Copy)]
pub(crate) struct Condition {
    pub(crate) name: &'static str,
    pub(crate) blur: f64,
    snr_db: Option<f64>,
    jpeg: Option<u8>,
    /// Halve the resolution of the chroma before compressing (4:2:0).
    subsample: bool,
}

const fn cond(name: &'static str, blur: f64, snr_db: Option<f64>, jpeg: Option<u8>) -> Condition {
    Condition { name, blur, snr_db, jpeg, subsample: false }
}

pub(crate) const CONDITIONS: [Condition; 14] = [
    cond("sharp", 0.0, None, None),
    cond("sharp, 40 dB", 0.0, Some(40.0), None),
    cond("sharp, 30 dB", 0.0, Some(30.0), None),
    cond("sharp, 20 dB", 0.0, Some(20.0), None),
    cond("blur 0.5", 0.5, None, None),
    cond("blur 1", 1.0, None, None),
    cond("blur 2", 2.0, None, None),
    cond("blur 1, 30 dB", 1.0, Some(30.0), None),
    cond("JPEG q90", 0.0, None, Some(90)),
    cond("JPEG q50", 0.0, None, Some(50)),
    cond("JPEG q50, blur 1", 1.0, None, Some(50)),
    cond("JPEG q30, blur 1", 1.0, None, Some(30)),
    Condition { subsample: true, ..cond("JPEG q50 4:2:0", 0.0, None, Some(50)) },
    Condition { subsample: true, ..cond("JPEG q50 4:2:0, blur 1", 1.0, None, Some(50)) },
];

/// What a 4:2:0 JPEG does to the colors, since the encoder at hand keeps the chroma at full
/// resolution: Cb and Cr (BT.601) are averaged over 2×2 blocks and repeated.
fn subsample_chroma(image: &RgbaImage) -> Result<RgbaImage> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let px = image.data();
    let ycc = |i: usize| {
        let (r, g, b) = (f64::from(px[4 * i]), f64::from(px[4 * i + 1]), f64::from(px[4 * i + 2]));
        (
            0.299 * r + 0.587 * g + 0.114 * b,
            -0.168_736 * r - 0.331_264 * g + 0.5 * b,
            0.5 * r - 0.418_688 * g - 0.081_312 * b,
        )
    };
    let mut out = px.to_vec();
    for by in (0..h).step_by(2) {
        for bx in (0..w).step_by(2) {
            let cells: Vec<usize> = [(0, 0), (1, 0), (0, 1), (1, 1)]
                .into_iter()
                .filter(|&(dx, dy)| bx + dx < w && by + dy < h)
                .map(|(dx, dy)| (by + dy) * w + bx + dx)
                .collect();
            let n = cells.len() as f64;
            let cb = cells.iter().map(|&i| ycc(i).1).sum::<f64>() / n;
            let cr = cells.iter().map(|&i| ycc(i).2).sum::<f64>() / n;
            for &i in &cells {
                let y = ycc(i).0;
                let rgb = [y + 1.402 * cr, y - 0.344_136 * cb - 0.714_136 * cr, y + 1.772 * cb];
                for (c, v) in rgb.into_iter().enumerate() {
                    out[4 * i + c] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    Ok(RgbaImage::new(image.width(), image.height(), out)?)
}

pub(crate) fn through_jpeg(image: &RgbaImage, quality: u8) -> Result<RgbaImage> {
    from_dynamic(jpeg(&to_dynamic(image)?, quality)?)
}

/// JPEG of quality 50, for the calibration (the image has no transparency and a valid size).
fn jpeg50(image: &RgbaImage) -> RgbaImage {
    through_jpeg(image, 50).expect("JPEG round trip of a synthetic scene")
}

pub(crate) fn degrade(sc: &Scene, c: Condition, seed: u64) -> Result<RgbaImage> {
    let mut planes = blur(&sc.render(), c.blur);
    if let Some(db) = c.snr_db {
        planes = noise(&planes, noise_sigma(weakest_contrast(sc), db), seed);
    }
    let mut image = quantize(&planes);
    if c.subsample {
        image = subsample_chroma(&image)?;
    }
    match c.jpeg {
        Some(q) => through_jpeg(&image, q),
        None => Ok(image),
    }
}

/// `edges --cleaned` and `detect --cleaned`: the edges read the cleaned image, as under the
/// linear chain (docs/research/14-linear-chain.md).
pub(crate) static CLEANED: AtomicBool = AtomicBool::new(false);

/// `--strength S` with `--cleaned`: the clean-up's strength (bits of an `f32`; NaN: the default
/// strength). Measurement of the linear chain, docs/research/14-linear-chain.md.
pub(crate) static STRENGTH: AtomicU32 = AtomicU32::new(0x7fc0_0000);

/// `--noise-after` with `--cleaned`: the noise model is measured again on the cleaned image (the
/// noise left after the clean-up) instead of being that of the image before it.
pub(crate) static NOISE_AFTER: AtomicBool = AtomicBool::new(false);

/// `--residual` with `--cleaned`: the noise model predicted from the clean-up's strength
/// (research 14 §8 item 6) instead of that of the image before it.
pub(crate) static RESIDUAL: AtomicBool = AtomicBool::new(false);

/// The reading of `edges` and `detect`: `--cleaned`, `--strength`, `--noise-after`.
pub(crate) fn set_reading(cleaned: bool, strength: Option<f32>, noise_after: bool) {
    CLEANED.store(cleaned, Ordering::Relaxed);
    STRENGTH.store(strength.unwrap_or(f32::NAN).to_bits(), Ordering::Relaxed);
    NOISE_AFTER.store(noise_after, Ordering::Relaxed);
}

/// The clean-up's strength of `--cleaned`.
pub(crate) fn strength() -> f32 {
    let s = f32::from_bits(STRENGTH.load(Ordering::Relaxed));
    if s.is_nan() { Options::default().denoise_strength() } else { s }
}

/// The image the edges are found on and its planes: `image`, or its clean-up when `--cleaned` is
/// set (the noise model stays that of `image` unless `--noise-after`).
pub(crate) fn reading(image: &RgbaImage) -> (Option<RgbaImage>, Analysis) {
    let mut clock = || 0.0;
    let (analysis, _) = analyze(image, &mut clock);
    // A negative strength: the study's adaptive rule (docs/research/14-linear-chain.md §3.4).
    let s = strength();
    let s = if s < 0.0 { crate::chainbench::auto_strength(&crate::chainbench::signals(image)) } else { s };
    if CLEANED.load(Ordering::Relaxed)
        && let Some((cleaned, a)) = cleaned_reading(image, &analysis, s)
    {
        if NOISE_AFTER.load(Ordering::Relaxed) {
            let after = analyze_classified(&cleaned, analysis.info.clone(), true, &mut clock).0;
            return (Some(cleaned), after);
        }
        if RESIDUAL.load(Ordering::Relaxed) {
            let mut a = a;
            a.noise = openvectorizer_core::raster::cleanup::residual_noise(&a.noise, s);
            return (Some(cleaned), a);
        }
        return (Some(cleaned), a);
    }
    (None, analysis)
}

fn run(image: &RgbaImage, config: &EdgeConfig) -> Edges {
    let (cleaned, analysis) = reading(image);
    match &cleaned {
        // The tables of a cleaned image, as the linear chain reads them.
        Some(c) => detect(c, &analysis, &cleaned_config(config), &mut || 0.0).0,
        None => detect(image, &analysis, config, &mut || 0.0).0,
    }
}

/// `config` with the calibration tables of a cleaned image (research 14 §8 item 5), unless
/// `--raw-tables` keeps the tables of the images as they are.
pub(crate) fn cleaned_config(config: &EdgeConfig) -> EdgeConfig {
    if RAW_TABLES.load(Ordering::Relaxed) {
        return config.clone();
    }
    EdgeConfig { tables: Tables::calibrated_cleaned(), ..config.clone() }
}

/// `--raw-tables` with `--cleaned`: the tables of the images as they are on a cleaned image.
pub(crate) static RAW_TABLES: AtomicBool = AtomicBool::new(false);

fn measure(
    c: Condition,
    content: Content,
    blend: Blend,
    scenes: u32,
    size: u32,
    config: &EdgeConfig,
) -> Result<Accuracy> {
    let mut total = Accuracy::default();
    for k in 0..u64::from(scenes) {
        let sc = scene(1 + k, size, content, blend);
        let edges = run(&degrade(&sc, c, 1 + k)?, config);
        total.merge(&accuracy(&edges, &Truth::of(&sc), corner_radius(c.blur)));
    }
    Ok(total)
}

pub(crate) fn megapixels(scenes: u32, size: u32) -> f64 {
    f64::from(scenes) * f64::from(size) * f64::from(size) / 1e6
}

fn accuracy_table(scenes: u32, size: u32, config: &EdgeConfig) -> Result<()> {
    println!(
        "\n{:<24} {:>7} {:>8} {:>8} {:>7} {:>8} {:>7} {:>9}  localizers (Devernay/area/erf)",
        "condition", "points", "RMS px", "predicted", "max", "σ_b", "recall", "false/MP"
    );
    for c in CONDITIONS {
        let a = measure(c, Content::Shapes, Blend::Srgb, scenes, size, config)?;
        let n = a.points.max(1) as f64;
        println!(
            "{:<24} {:>7} {:>8.4} {:>8.4} {:>7.2} {:>4.2}±{:<4.2} {:>6.1}% {:>9.1}  {:.0}% / {:.0}% / {:.0}%",
            c.name,
            a.points,
            a.rms(),
            a.predicted(),
            a.max,
            a.blur_mean(),
            a.blur_rms(c.blur),
            100.0 * a.recall(),
            a.false_points as f64 / megapixels(scenes, size),
            100.0 * a.by_localizer[0] as f64 / n,
            100.0 * a.by_localizer[1] as f64 / n,
            100.0 * a.by_localizer[2] as f64 / n,
        );
    }
    Ok(())
}

/// Planes of a uniform gray image with white Gaussian noise of `sigma` codes.
fn noise_planes(size: u32, sigma: f64, seed: u64) -> [Plane<f64>; 4] {
    let mut rng = Pcg32::new(seed, 99);
    let mut plane = || {
        let mut p = Plane::new(size, size, 0.0);
        for v in p.data_mut() {
            *v = 0.5 + sigma / 255.0 * gaussian(&mut rng);
        }
        p
    };
    [plane(), plane(), plane(), Plane::new(size, size, 1.0)]
}

/// Images without any edge: every detection is false.
pub(crate) fn empty_image(kind: usize, size: u32, seed: u64) -> Result<(&'static str, RgbaImage)> {
    let gradient = || {
        let mut sc = Scene::new(size, size, [0.5; 3]);
        let s = f64::from(size);
        sc.shapes.push(Shape {
            geom: Geom::Polygon(vec![(0.0, 0.0), (s, 0.0), (s, s), (0.0, s)]),
            fill: Fill::Linear {
                from: (0.0, 0.0),
                to: (s, 0.7 * s),
                c0: [0.15, 0.3, 0.6],
                c1: [0.9, 0.75, 0.4],
            },
            opacity: 1.0,
        });
        sc.image()
    };
    Ok(match kind {
        0 => ("white noise, σ = 2 codes", quantize(&noise_planes(size, 2.0, seed))),
        1 => ("white noise, σ = 10 codes", quantize(&noise_planes(size, 10.0, seed))),
        2 => (
            "noise σ = 10 upscaled ×2 (bilinear)",
            quantize(&upscale_bilinear(&noise_planes(size / 2, 10.0, seed), 2)),
        ),
        3 => (
            "texture (noise σ = 20 blurred at 1.2 px)",
            quantize(&blur(&noise_planes(size, 20.0, seed), 1.2)),
        ),
        4 => ("noise σ = 10, JPEG q50", through_jpeg(&quantize(&noise_planes(size, 10.0, seed)), 50)?),
        5 => ("gradient", gradient()),
        6 => ("gradient, JPEG q50", through_jpeg(&gradient(), 50)?),
        _ => ("gradient, JPEG q30", through_jpeg(&gradient(), 30)?),
    })
}

pub(crate) const EMPTY_KINDS: usize = 8;

fn false_edge_table(config: &EdgeConfig) -> Result<()> {
    const SIZE: u32 = 512;
    const IMAGES: u32 = 4;
    println!(
        "\n{:<38} {:>10} {:>10} {:>12} {:>10} {:>8}",
        "image without edges", "points/MP", "chains/MP", "chains ≥ 8", "ridges/MP", "scale"
    );
    for kind in 0..EMPTY_KINDS {
        let (mut points, mut chains, mut long, mut ridges, mut scale) = (0, 0, 0, 0, 0.0);
        let mut name = "";
        for k in 0..u64::from(IMAGES) {
            let (n, image) = empty_image(kind, SIZE, 7 + k)?;
            name = n;
            let e = run(&image, config);
            points += e.points.len();
            chains += e.chains.len();
            long += e.chains.iter().filter(|c| c.len >= 8).count();
            ridges += e.ridges.len();
            scale += e.stats.threshold_scale / f64::from(IMAGES);
        }
        let mp = megapixels(IMAGES, SIZE);
        println!(
            "{:<38} {:>10.1} {:>10.1} {:>12.1} {:>10.1} {:>8.2}",
            name,
            points as f64 / mp,
            chains as f64 / mp,
            long as f64 / mp,
            ridges as f64 / mp,
            scale
        );
    }
    Ok(())
}

fn ridge_table(scenes: u32, size: u32, config: &EdgeConfig) {
    println!(
        "\n{:<12} {:>7} {:>10} {:>11} {:>7} {:>6}",
        "stroke (px)", "points", "center RMS", "width RMS", "recall", "false"
    );
    for width in [0.75, 1.0, 1.5, 2.0, 2.5, 3.0, 4.0] {
        let (mut n, mut c2, mut w2, mut recall, mut false_points) = (0usize, 0.0, 0.0, 0.0, 0usize);
        for k in 0..u64::from(scenes) {
            let sc = scene(1 + k, size, Content::Strokes(width), Blend::Srgb);
            let edges = run(&sc.image(), config);
            let a = ridge_accuracy(&edges, &Truth::of(&sc));
            n += a.points;
            c2 += a.center_rms * a.center_rms * a.points as f64;
            w2 += a.width_rms * a.width_rms * a.points as f64;
            recall += a.recall / f64::from(scenes);
            false_points += a.false_points;
        }
        let d = n.max(1) as f64;
        println!(
            "{:<12} {:>7} {:>10.3} {:>11.3} {:>6.1}% {:>6}",
            width,
            n,
            (c2 / d).sqrt(),
            (w2 / d).sqrt(),
            100.0 * recall,
            false_points
        );
    }
}

/// Peak resident memory of the process (MB), where the system tells.
pub(crate) fn peak_rss_mb() -> Option<f64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024.0)
}

fn large_image_table(config: &EdgeConfig) -> Result<()> {
    println!("\n1920 × 1080 image (2.07 MP), 60 shapes; times in ms, best of 3");
    let sc = random_scene(5, 1920, 1080, 60, &ALL_KINDS);
    let clean = sc.image();
    let noisy = quantize(&noise(&blur(&sc.render(), 0.7), 0.03, 5));
    let compressed = through_jpeg(&clean, 60)?;
    for (name, image) in [("sharp", &clean), ("blur 0.7 + noise 3%", &noisy), ("JPEG q60", &compressed)] {
        let before = peak_rss_mb();
        let mut best: Option<Vec<(&'static str, f64)>> = None;
        let mut summary = String::new();
        for _ in 0..3 {
            let start = Instant::now();
            let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
            let (analysis, mut timings) = analyze(image, &mut clock);
            let (edges, t) = detect(image, &analysis, config, &mut clock);
            timings.extend(t);
            let total: f64 = timings.iter().map(|t| t.1).sum();
            if best.as_ref().is_none_or(|b| total < b.iter().map(|t| t.1).sum()) {
                best = Some(timings);
            }
            let planes = f64::from(image.width()) * f64::from(image.height()) * 4.0 / 1e6;
            let pyramid: f64 = analysis.pyramids[0]
                .levels
                .iter()
                .skip(1)
                .map(|l| f64::from(l.width() * l.height()))
                .sum::<f64>()
                * 12.0
                / 1e6;
            summary = format!(
                "{} points, {} chains, {} ridge points, {:.0}% of tiles skipped, threshold scale {:.2}\n    \
                 memory: source {:.0} MB, Oklab + smoothed {:.0} MB, pyramid {:.0} MB, edge transients {:.1} MB, \
                 result {:.1} MB",
                edges.points.len(),
                edges.chains.len(),
                edges.ridges.len(),
                100.0 * edges.stats.skipped,
                edges.stats.threshold_scale,
                planes,
                6.0 * planes,
                pyramid,
                edges.stats.transient_bytes as f64 / 1e6,
                edges.stats.result_bytes as f64 / 1e6,
            );
        }
        let timings = best.context("no run")?;
        let stages: Vec<String> = timings.iter().map(|(k, ms)| format!("{k} {ms:.0}")).collect();
        println!(
            "  {name}: {} — total {:.0} ms\n    {summary}",
            stages.join(", "),
            timings.iter().map(|t| t.1).sum::<f64>()
        );
        if let (Some(a), Some(b)) = (before, peak_rss_mb()) {
            println!("    process peak resident memory: {b:.0} MB (before: {a:.0} MB)");
        }
    }
    Ok(())
}

/// One line per alternative: the conditions that decide (§18.2).
fn comparison(scenes: u32, size: u32) -> Result<()> {
    let base = EdgeConfig::default();
    let variants: Vec<(&str, EdgeConfig, bool)> = vec![
        ("default", base.clone(), false),
        (
            "whitened Oklab detection (doc §5.2)",
            EdgeConfig { detection: Detection::Oklab, ..base.clone() },
            true,
        ),
        ("stabilized detection (M1)", EdgeConfig { detection: Detection::Stabilized, ..base.clone() }, true),
        ("no measured scale (M2 off)", EdgeConfig { calibrate_thresholds: false, ..base.clone() }, false),
        ("trace bound (M3 off)", EdgeConfig { exact_tail: false, ..base.clone() }, false),
        ("Devernay on ln (M4, position)", EdgeConfig { log_devernay: true, ..base.clone() }, true),
        (
            "blur from the curvature of ln (M4, blur)",
            EdgeConfig { blur: BlurMethod::LogParabola, ..base.clone() },
            false,
        ),
        ("profiles along the normal (R5 off)", EdgeConfig { axis_profiles: false, ..base.clone() }, true),
        ("localization in Oklab", EdgeConfig { loc_space: LocSpace::Oklab, ..base.clone() }, true),
        ("no tile skipping (R2 off)", EdgeConfig { tile_skip: false, ..base.clone() }, false),
        ("JPEG: position on L only (doc §5.5)", EdgeConfig { jpeg_lightness: true, ..base.clone() }, false),
        ("Devernay only", EdgeConfig { force_localizer: Some(Localizer::Devernay), ..base.clone() }, false),
        (
            "partial area only",
            EdgeConfig { force_localizer: Some(Localizer::PartialArea), ..base.clone() },
            false,
        ),
        ("erf only", EdgeConfig { force_localizer: Some(Localizer::ErfFit), ..base.clone() }, false),
    ];
    let conditions = [
        CONDITIONS[0],
        CONDITIONS[2],
        CONDITIONS[3],
        CONDITIONS[5],
        CONDITIONS[7],
        CONDITIONS[10],
        CONDITIONS[13],
    ];
    print!("\n{:<40}", "variant (RMS px | σ_b)");
    for c in conditions {
        print!(" {:>22}", c.name);
    }
    println!(" {:>10} {:>10} {:>9}", "false/MP", "ms/MP sharp", "ms/MP 20dB");
    for (name, mut config, recalibrate) in variants {
        if recalibrate {
            // Tables measured with the variant itself, at reduced effort.
            config.tables = generate(&config, 1, Some(&jpeg50), 0.0, &mut |_| {});
        }
        print!("{name:<40}");
        for c in conditions {
            let a = measure(c, Content::Shapes, Blend::Srgb, scenes, size, &config)?;
            print!(" {:>10.4} | {:>4.2}±{:<4.2}", a.rms(), a.blur_mean(), a.blur_rms(c.blur));
        }
        // False detections: points per MP over the images without edges.
        let mut false_points = 0;
        for kind in 0..EMPTY_KINDS {
            false_points += run(&empty_image(kind, 384, 3)?.1, &config).points.len();
        }
        let false_per_mp = false_points as f64 / (EMPTY_KINDS as f64 * megapixels(1, 384));
        // Time of stage C on a clean and on a noisy scene.
        let mut times = [0.0; 2];
        for (slot, c) in [CONDITIONS[0], CONDITIONS[3]].into_iter().enumerate() {
            let sc = scene(1, 1024, Content::Shapes, Blend::Srgb);
            let image = degrade(&sc, c, 1)?;
            let mut clock = || 0.0;
            let (analysis, _) = analyze(&image, &mut clock);
            let mut best = f64::INFINITY;
            for _ in 0..3 {
                let start = Instant::now();
                let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
                let (_, t) = detect(&image, &analysis, &config, &mut clock);
                best = best.min(t.iter().map(|t| t.1).sum::<f64>());
            }
            times[slot] = best / megapixels(1, 1024);
        }
        println!(" {:>10.1} {:>10.1} {:>9.1}", false_per_mp, times[0], times[1]);
    }
    // The localization space on scenes blended in linear light (an optical system).
    for (name, space) in [("sRGB gamma", LocSpace::Srgb), ("Oklab", LocSpace::Oklab)] {
        let config = EdgeConfig { loc_space: space, ..base.clone() };
        let sharp = measure(CONDITIONS[0], Content::Shapes, Blend::Linear, scenes, size, &config)?;
        let soft = measure(CONDITIONS[5], Content::Shapes, Blend::Linear, scenes, size, &config)?;
        println!(
            "scenes blended in linear light, localization {name}: sharp {:.4} px, blur 1 {:.4} px",
            sharp.rms(),
            soft.rms()
        );
    }
    Ok(())
}

/// `openvectorizer edges`.
pub fn edges(scenes: u32, size: u32, compare: bool) -> Result<()> {
    let config = EdgeConfig::default();
    println!("Sub-pixel edges on synthetic scenes ({scenes} scenes of {size} px per condition)");
    accuracy_table(scenes, size, &config)?;
    false_edge_table(&config)?;
    ridge_table(scenes, size, &config);
    large_image_table(&config)?;
    if compare {
        comparison(scenes, size)?;
    }
    Ok(())
}

/// `openvectorizer calibrate`.
pub fn calibrate(write: bool, effort: u32) -> Result<()> {
    let base = EdgeConfig { tables: Tables::identity(), ..EdgeConfig::default() };
    let start = Instant::now();
    let tables = generate(&base, effort, Some(&jpeg50), 0.0, &mut |line| eprintln!("{line}"));
    eprintln!("calibrated in {:.1} s", start.elapsed().as_secs_f64());
    let strength = openvectorizer_core::raster::cleanup::CLEANED_STRENGTH;
    let cleaned = generate(&base, effort, Some(&jpeg50), strength, &mut |line| eprintln!("cleaned: {line}"));
    eprintln!("calibrated both sets in {:.1} s", start.elapsed().as_secs_f64());
    let source = to_rust(&tables, &cleaned);
    if write {
        let path = "crates/core/src/calib/tables.rs";
        fs::write(path, source).with_context(|| format!("writing {path} (run from the repository root)"))?;
        eprintln!("wrote {path}");
    } else {
        print!("{source}");
    }
    Ok(())
}

/// `openvectorizer seams`: seams of the complaint-suite scenes (Oklab distance; the perceptual floor is 0.02).
pub fn seams() {
    use openvectorizer_core::Options;
    use openvectorizer_core::synth::complaints::{measure_seams, seam_scenes};
    println!(
        "{:<26} {:>5} {:>7}  {:<21}  {:<21}",
        "scene", "scale", "pixels", "gap filler: mean, p95", "without: mean, p95"
    );
    for (name, scene) in seam_scenes() {
        let image = scene.image();
        for scale in [1, 4] {
            let (drawn, bare) = measure_seams(&image, &Options::default(), scale);
            println!(
                "{name:<26} {scale:>4}× {:>7}  {:>8.4} / {:<8.4}  {:>8.4} / {:<8.4}",
                drawn.pixels, drawn.mean, drawn.p95, bare.mean, bare.p95
            );
        }
    }
}
