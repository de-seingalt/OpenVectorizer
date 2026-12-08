//! `openvectorizer perf`: time of the whole vectorization by stage on 2 MP scenes (docs/ALGORITHM.md
//! §14.2, §16 P7), best of N runs, and on image files.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use openvectorizer_core::synth::degrade::{blur, noise};
use openvectorizer_core::synth::quantize;
use openvectorizer_core::synth::random::{ALL_KINDS, scene as random_scene};
use openvectorizer_core::{Options, RgbaImage, vectorize_traced};

use crate::edgebench::{peak_rss_mb, through_jpeg};

/// Total time, laps, SVG size and edge points of the fastest run.
type Best = (f64, Vec<(&'static str, f64)>, usize, u32);

/// Best of `runs` vectorizations of `image`: total and per-stage laps (ms).
fn best_of(image: &RgbaImage, options: &Options, runs: u32) -> Result<Best> {
    let mut best: Option<Best> = None;
    for _ in 0..runs.max(1) {
        let start = Instant::now();
        let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
        let (out, trace) = vectorize_traced(image, options, false, &mut clock)?;
        let total = start.elapsed().as_secs_f64() * 1000.0;
        if best.as_ref().is_none_or(|b| total < b.0) {
            best = Some((total, trace.timings, out.svg.len(), trace.edge_points));
        }
    }
    Ok(best.unwrap_or_default())
}

fn print(name: &str, (total, laps, bytes, points): &Best) {
    // The laps inside the stages ("stage: lap") only with PERF_LAPS set.
    let stages: Vec<String> = laps
        .iter()
        .filter(|(k, _)| !k.contains(':') || std::env::var_os("PERF_LAPS").is_some())
        .map(|(k, ms)| format!("{k} {ms:.0}"))
        .collect();
    println!(
        "  {name:<28} {total:>6.0} ms  ({}); {points} edge points; SVG {:.0} kB",
        stages.join(", "),
        *bytes as f64 / 1e3
    );
}

/// The 2 MP scenes of the time budget: clean, blurred and noisy, JPEG, noise saved as JPEG.
fn scenes() -> Result<Vec<(&'static str, RgbaImage)>> {
    let sc = random_scene(5, 1920, 1080, 60, &ALL_KINDS);
    let clean = sc.image();
    let noisy = quantize(&noise(&blur(&sc.render(), 0.7), 0.03, 7));
    let compressed = through_jpeg(&clean, 60)?;
    let noisy_jpeg = through_jpeg(&noisy, 50)?;
    Ok(vec![
        ("sharp", clean),
        ("blur 0.7 + noise 3%", noisy),
        ("JPEG q60", compressed),
        ("blurred, noisy, JPEG q50", noisy_jpeg),
    ])
}

/// FNV-1a hash of a text (the golden test of §13.6; the same function as scripts/perf-wasm.mjs).
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Small scenes of the golden test: clean, blurred and noisy, JPEG, noisy JPEG, transparent, and
/// fake pixel art (a sprite upscaled ×7.6, blurred, through JPEG).
fn golden_scenes() -> Result<Vec<RgbaImage>> {
    use openvectorizer_core::synth::pixel::{Upscale, render, sprite};
    let sc = random_scene(21, 400, 300, 12, &ALL_KINDS);
    let clean = sc.image();
    let noisy = quantize(&noise(&blur(&sc.render(), 0.7), 0.03, 3));
    let jpeg = through_jpeg(&clean, 60)?;
    let noisy_jpeg = through_jpeg(&noisy, 50)?;
    // Transparent background: the clean scene with its background color cut out.
    let bg = [clean.data()[0], clean.data()[1], clean.data()[2]];
    let mut cut = clean.data().to_vec();
    for p in cut.as_chunks_mut::<4>().0 {
        if p[..3] == bg {
            p[3] = 0;
        }
    }
    let transparent = RgbaImage::new(clean.width(), clean.height(), cut)?;
    let (cells, palette) = sprite(24, 18, 6, 21);
    let up = Upscale { cell: (7.6, 7.6), offset: (0.0, 0.0), drift: 0.0, blur: 0.7, noise: 0.01 };
    let pixel_art = through_jpeg(&render(&cells, 24, &palette, 182, 136, up, 21), 75)?;
    Ok(vec![clean, noisy, jpeg, noisy_jpeg, transparent, pixel_art])
}

/// The golden test of §13.6: writes the small scenes as raw RGBA in `dir` and prints the hash of
/// the SVG of each (scripts/golden-wasm.sh compares them with the WASM build's).
pub(crate) fn golden(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for (k, image) in golden_scenes()?.iter().enumerate() {
        let name = format!("golden{k}-{}x{}.rgba", image.width(), image.height());
        std::fs::write(dir.join(&name), image.data())?;
        let svg = openvectorizer_core::vectorize(image, &Options::default())?.svg;
        println!("{name} {:016x}", fnv1a(&svg));
    }
    Ok(())
}

/// "JPEG artifacts" (§13.2) and the strength of the clean-up (M11): the petals saved as JPEG
/// q50, at Scale 0 and 0.3, for several clean-up strengths: shapes against the PNG's (a parasite
/// zone is a shape more), and ΔE against the clean scene, as a ratio to the PNG's.
pub(crate) fn jpeg_case(options: &Options) -> Result<()> {
    let sc = openvectorizer_core::synth::complaints::petals();
    let png = sc.image();
    let jpeg = through_jpeg(&png, 50)?;
    println!("\"JPEG artifacts\": petals as JPEG q50 (shapes and ΔE relative to the PNG)");
    println!(
        "{:>7} {:>10} {:>11} {:>12} {:>8} {:>9} {:>9}",
        "scale", "cleanup", "PNG shapes", "JPEG shapes", "ΔE PNG", "ΔE JPEG", "ratio"
    );
    for scale in [0.0f32, 0.3] {
        for denoise in [0.0f32, 0.15, 0.3, 0.5, 0.7, 1.0] {
            let o = Options { scale, denoise: Some(denoise), ..options.clone() };
            let a = openvectorizer_core::vectorize(&png, &o)?;
            let b = openvectorizer_core::vectorize(&jpeg, &o)?;
            let (ma, mb) =
                (openvectorizer_eval::evaluate(&png, &a.svg)?, openvectorizer_eval::evaluate(&png, &b.svg)?);
            println!(
                "{scale:>7.1} {denoise:>10.2} {:>11} {:>12} {:>8.3} {:>9.3} {:>9.2}",
                a.stats.path_count,
                b.stats.path_count,
                ma.delta_e_mean,
                mb.delta_e_mean,
                mb.delta_e_mean / ma.delta_e_mean.max(1e-9)
            );
        }
    }
    Ok(())
}

/// The reduction above the pixel cap (docs/ALGORITHM.md §12.5, §13.5): large synthetic scenes
/// (clean, and blurred, noisy and saved as JPEG) vectorized under several caps; ΔE against the
/// clean scene, nodes, time and memory.
pub(crate) fn caps(runs: u32, options: &Options) -> Result<()> {
    let caps: [u32; 5] = [1 << 20, 2 << 20, 4 << 20, 8 << 20, u32::MAX];
    for (seed, (w, h)) in [(11, (3840u32, 2160u32)), (12, (4000, 4000))] {
        let sc = random_scene(seed, w, h, 160, &ALL_KINDS);
        let clean = sc.image();
        let degraded = through_jpeg(&quantize(&noise(&blur(&sc.render(), 0.7), 0.02, seed)), 75)?;
        let mp = f64::from(w) * f64::from(h) / 1e6;
        println!("\n{w} × {h} scene ({mp:.1} MP), 160 shapes; best of {runs}");
        println!("{:<22} {:>10} {:>8} {:>8} {:>9} {:>9}", "image", "cap", "ΔE", "p95", "nodes", "ms");
        for (name, image) in [("sharp", &clean), ("blurred, noisy, JPEG", &degraded)] {
            for cap in caps {
                let o = Options { max_pixels: cap, ..options.clone() };
                let (ms, _, _, _) = best_of(image, &o, runs)?;
                let out = openvectorizer_core::vectorize(image, &o)?;
                let m = openvectorizer_eval::evaluate(&clean, &out.svg)?;
                let label = if cap == u32::MAX { "none".to_owned() } else { format!("{} Mi px", cap >> 20) };
                println!(
                    "{name:<22} {label:>10} {:>8.3} {:>8.2} {:>9} {:>9.0}",
                    m.delta_e_mean, m.delta_e_p95, m.nodes, ms
                );
            }
        }
    }
    if let Some(b) = peak_rss_mb() {
        println!("  peak resident memory: {b:.0} MB");
    }
    Ok(())
}

pub(crate) fn perf(runs: u32, options: &Options, images: &[PathBuf], dump: Option<&Path>) -> Result<()> {
    if let Some(dir) = dump {
        // Raw RGBA of the scenes, for the WASM measurement (scripts/perf-wasm.mjs).
        std::fs::create_dir_all(dir)?;
        for (k, (_, image)) in scenes()?.iter().enumerate() {
            let name = format!("scene{k}-{}x{}.rgba", image.width(), image.height());
            std::fs::write(dir.join(name), image.data())?;
        }
        return Ok(());
    }
    let before = peak_rss_mb();
    if images.is_empty() {
        println!("1920 × 1080 images (2.07 MP), 60 shapes; best of {runs}");
        for (name, image) in scenes()? {
            print(name, &best_of(&image, options, runs)?);
        }
    }
    for path in images {
        let image = crate::bench::load_raster(path)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mp = f64::from(image.width()) * f64::from(image.height()) / 1e6;
        print(&format!("{name} ({mp:.2} MP)"), &best_of(&image, options, runs)?);
    }
    if let (Some(a), Some(b)) = (before, peak_rss_mb()) {
        println!("  peak resident memory: {b:.0} MB (before: {a:.0} MB)");
    }
    Ok(())
}
