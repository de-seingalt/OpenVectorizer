//! `openvectorizer perf`: time of the whole vectorization by stage on 2 MP scenes (docs/ALGORITHME.md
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
        "  {name:<28} {total:>6.0} ms  ({}) ; {points} points de bord ; SVG {:.0} ko",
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
        ("nette", clean),
        ("floue 0,7 + bruit 3 %", noisy),
        ("JPEG q60", compressed),
        ("floue, bruitée, JPEG q50", noisy_jpeg),
    ])
}

/// The reduction above the pixel cap (docs/ALGORITHME.md §12.5, §13.5): large synthetic scenes
/// (clean, and blurred, noisy and saved as JPEG) vectorized under several caps; ΔE against the
/// clean scene, nodes, time and memory.
pub(crate) fn caps(runs: u32, options: &Options) -> Result<()> {
    let caps: [u32; 5] = [1 << 20, 2 << 20, 4 << 20, 8 << 20, u32::MAX];
    for (seed, (w, h)) in [(11, (3840u32, 2160u32)), (12, (4000, 4000))] {
        let sc = random_scene(seed, w, h, 160, &ALL_KINDS);
        let clean = sc.image();
        let degraded = through_jpeg(&quantize(&noise(&blur(&sc.render(), 0.7), 0.02, seed)), 75)?;
        let mp = f64::from(w) * f64::from(h) / 1e6;
        println!("\nScène de {w} × {h} ({mp:.1} MP), 160 formes ; meilleur de {runs}");
        println!("{:<22} {:>10} {:>8} {:>8} {:>9} {:>9}", "image", "plafond", "ΔE", "p95", "nœuds", "ms");
        for (name, image) in [("nette", &clean), ("floue, bruitée, JPEG", &degraded)] {
            for cap in caps {
                let o = Options { max_pixels: cap, ..options.clone() };
                let (ms, _, _, _) = best_of(image, &o, runs)?;
                let out = openvectorizer_core::vectorize(image, &o)?;
                let m = openvectorizer_eval::evaluate(&clean, &out.svg)?;
                let label = if cap == u32::MAX { "aucun".to_owned() } else { format!("{} Mi px", cap >> 20) };
                println!(
                    "{name:<22} {label:>10} {:>8.3} {:>8.2} {:>9} {:>9.0}",
                    m.delta_e_mean, m.delta_e_p95, m.nodes, ms
                );
            }
        }
    }
    if let Some(b) = peak_rss_mb() {
        println!("  pic de mémoire résidente : {b:.0} Mo");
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
        println!("Images de 1920 × 1080 (2,07 MP), 60 formes ; meilleur de {runs}");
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
        println!("  pic de mémoire résidente : {b:.0} Mo (avant : {a:.0} Mo)");
    }
    Ok(())
}
