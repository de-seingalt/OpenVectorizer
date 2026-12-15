//! `openvectorizer perf`: time of the whole vectorization by stage on 2 MP scenes (docs/ALGORITHM.md
//! §14.2, §16 P7), best of N runs, and on image files.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use openvectorizer_core::synth::degrade::{blur, noise};
use openvectorizer_core::synth::quantize;
use openvectorizer_core::synth::random::{ALL_KINDS, scene as random_scene};
use openvectorizer_core::{Options, RgbaImage, Session, vectorize_traced};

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
            let o = Options { scale: Some(scale), denoise: Some(denoise), ..options.clone() };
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

/// \[definition] The moves of Detail timed by `perf --detail-moves`, from the default (0.6): inside
/// the middle band, across into the detailed band, into the light band.
const DETAIL_MOVES: [f32; 3] = [0.65, 0.7, 0.3];

/// `perf --detail-moves`: the time of a move of Detail in an interactive session (a session at
/// the settings, then renewed to the new Detail and traced), best of `runs`, on the 2 MP scenes
/// and the given images; the whole first vectorization for reference
/// (docs/research/14-linear-chain.md §4.2).
pub(crate) fn detail_moves(runs: u32, options: &Options, images: &[PathBuf]) -> Result<()> {
    let mut all: Vec<(String, RgbaImage)> = if images.is_empty() {
        scenes()?.into_iter().map(|(n, i)| (n.to_owned(), i)).collect()
    } else {
        Vec::new()
    };
    for path in images {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        all.push((name, crate::bench::load_raster(path)?));
    }
    let moves: Vec<String> = DETAIL_MOVES.iter().map(|d| format!("→ {d}")).collect();
    println!("Detail {} → … (ms, best of {runs}): first run | {}", options.detail, moves.join(" | "));
    for (name, image) in &all {
        let (first, ..) = best_of(image, options, runs)?;
        let mut cells = Vec::new();
        for &detail in &DETAIL_MOVES {
            let to = Options { detail, ..options.clone() };
            let mut best = f64::INFINITY;
            for _ in 0..runs.max(1) {
                let session = Session::new(image, options, &mut || 0.0)?;
                let start = Instant::now();
                let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
                let session = session.renew(image, &to, &mut clock)?;
                session.trace(&to, false, &mut clock)?;
                best = best.min(start.elapsed().as_secs_f64() * 1000.0);
            }
            cells.push(format!("{best:.0}"));
        }
        println!("  {name:<28} {first:>6.0} | {}", cells.join(" | "));
    }
    Ok(())
}

pub(crate) fn perf(runs: u32, options: &Options, images: &[PathBuf], dump: Option<&Path>) -> Result<()> {
    if let Some(dir) = dump {
        // Raw RGBA of the scenes, or of the given images (decoded as the CLI does), for the WASM
        // measurement (scripts/perf-wasm.mjs).
        std::fs::create_dir_all(dir)?;
        if images.is_empty() {
            for (k, (_, image)) in scenes()?.iter().enumerate() {
                let name = format!("scene{k}-{}x{}.rgba", image.width(), image.height());
                std::fs::write(dir.join(name), image.data())?;
            }
        }
        for path in images {
            let image = crate::bench::load_raster(path)?;
            let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let name = format!("{stem}-{}x{}.rgba", image.width(), image.height());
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

/// A heap measurement of one vectorization: per clock reading of the engine, its time (ms), the
/// live heap bytes and their highest value since the previous reading. The fitting reads the clock
/// a few times per boundary: the readings are allocated beforehand, so that they are not counted
/// in what the stages hold.
struct Readings(Vec<(f64, usize, usize)>);

/// \[technique] Readings allocated beforehand (24 bytes each, touched only when used).
const READINGS: usize = 8 << 20;

impl Readings {
    /// The readings that close a lap of `ms` (the engine computes a lap as the difference of two
    /// readings it got from the clock, so the same difference is found again bit for bit): the
    /// index of the first and of the last reading.
    #[allow(clippy::float_cmp)] // the lap is this very difference, bit for bit
    fn window(&self, ms: f64) -> Option<(usize, usize)> {
        let r = &self.0;
        (1..r.len()).find_map(|j| {
            // The readings are in increasing time: the first is near `t_j - ms`.
            let near = r.partition_point(|x| x.0 < r[j].0 - ms);
            (near.saturating_sub(2)..(near + 3).min(j)).find(|&i| r[j].0 - r[i].0 == ms).map(|i| (i, j))
        })
    }
}

const MB: f64 = 1e6;

/// With the sites: a reading, the peak of the heap since the previous profile, and the largest
/// allocation sites at that peak (estimated bytes).
type Window = (usize, usize, Vec<(String, usize)>);

/// \[technique] Allocation sites listed under each stage by `perf --memory --sites`.
#[cfg(feature = "heap-sites")]
const STAGE_SITES: usize = 6;
/// \[technique] Shortest time between two profiles of the sites (ms): the boundaries read the
/// clock too often to profile at each reading.
#[cfg(feature = "heap-sites")]
const PROFILE_EVERY: f64 = 50.0;

/// The peak and held heap of each lap of `timings` (MB above `base`), with the sites of the
/// highest profile taken during it.
fn stage_table(timings: &[(&'static str, f64)], readings: &Readings, windows: &[Window], base: usize) {
    println!("  {:<28} {:>8} {:>9} {:>9}", "stage", "ms", "peak MB", "held MB");
    // The "fit: …" laps are sums over the boundaries, not windows of time.
    for (stage, lap_ms) in timings.iter().filter(|t| !t.0.starts_with("fit:")) {
        let Some((i, j)) = readings.window(*lap_ms) else { continue };
        let top = readings.0[i + 1..=j].iter().map(|r| r.2).max().unwrap_or(0);
        println!(
            "  {stage:<28} {lap_ms:>8.0} {:>9.0} {:>9.0}",
            (top.saturating_sub(base)) as f64 / MB,
            (readings.0[j].1.saturating_sub(base)) as f64 / MB
        );
        if let Some((_, _, profile)) = windows.iter().filter(|w| w.0 > i && w.0 <= j).max_by_key(|w| w.1) {
            for (site, bytes) in profile {
                println!("  {:>39.1} MB  {site}", *bytes as f64 / MB);
            }
        }
    }
}

/// `perf --memory`: one vectorization of each image (the 2 MP scenes without images), with the
/// heap counted by the CLI's allocator (crates/cli/src/memory.rs): the peak of each stage, what is
/// held at its end, and with the feature `heap-sites` the largest allocation sites at the end of
/// stages A to F″ (what the session keeps) and at the peak.
pub(crate) fn memory(options: &Options, images: &[PathBuf], sites: usize) -> Result<()> {
    let list: Vec<(String, RgbaImage)> = if images.is_empty() {
        scenes()?.into_iter().map(|(n, i)| (n.to_owned(), i)).collect()
    } else {
        images
            .iter()
            .map(|p| {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                Ok((name, crate::bench::load_raster(p)?))
            })
            .collect::<Result<_>>()?
    };
    let cap = options.pixel_cap();
    println!(
        "Heap (MB = 10^6 bytes), pixel cap {}; the input image is held before the engine starts",
        if cap >= u64::from(u32::MAX) {
            "none".to_owned()
        } else {
            format!("{:.2} Mi px", cap as f64 / f64::from(1 << 20))
        }
    );
    for (name, image) in list {
        let mp = f64::from(image.width()) * f64::from(image.height()) / 1e6;
        let mut readings = Readings(Vec::with_capacity(READINGS));
        // With the sites: at some readings, the reading, the peak since the previous profile and
        // the largest sites at that peak.
        #[allow(unused_mut)]
        let mut windows: Vec<Window> = Vec::new();
        #[cfg(feature = "heap-sites")]
        let mut window = (f64::NEG_INFINITY, 0usize);
        #[cfg(feature = "heap-sites")]
        if sites > 0 {
            crate::memory::enable();
        }
        let base = crate::memory::current();
        crate::memory::lap();
        let start = Instant::now();
        let mut clock = || {
            let t = start.elapsed().as_secs_f64() * 1000.0;
            let (now, peak) = crate::memory::lap();
            readings.0.push((t, now, peak));
            #[cfg(feature = "heap-sites")]
            if sites > 0 {
                window.1 = window.1.max(peak);
                if t - window.0 >= PROFILE_EVERY {
                    windows.push((
                        readings.0.len() - 1,
                        window.1,
                        crate::memory::window_profile(STAGE_SITES),
                    ));
                    window = (t, 0);
                }
            }
            t
        };
        let session = Session::new(&image, options, &mut clock)?;
        let (held, session_peak) = crate::memory::lap();
        #[cfg(feature = "heap-sites")]
        let at_session = (sites > 0).then(crate::memory::profile);
        let (out, trace) = session.trace(options, false, &mut clock)?;
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        if readings.0.len() > READINGS {
            eprintln!(
                "warning: {} clock readings, more than allocated: the heap counts them",
                readings.0.len()
            );
        }
        let (_, trace_peak) = crate::memory::lap();
        let peak = readings.0.iter().map(|r| r.2).max().unwrap_or(0).max(session_peak).max(trace_peak);
        drop(session);
        let nodes = openvectorizer_eval::segments(&out.svg)?;
        println!(
            "\n{name} ({mp:.2} MP): peak {:.0} MB above the input, session {:.0} MB, {nodes} segments, estimate {:.0} MB, SVG {:.1} MB, {ms:.0} ms",
            (peak - base) as f64 / MB,
            (held - base) as f64 / MB,
            trace.memory_estimate as f64 / MB,
            out.svg.len() as f64 / MB,
        );
        stage_table(&trace.timings, &readings, &windows, base);
        #[cfg(feature = "heap-sites")]
        if let Some(at_session) = at_session {
            for (title, profile) in
                [("held by the session", at_session), ("at the peak", crate::memory::peak_profile())]
            {
                let total: usize = profile.iter().map(|p| p.1).sum();
                println!("  allocation sites {title} (sampled, {:.0} MB in all):", total as f64 / MB);
                for (site, bytes) in profile.iter().take(sites) {
                    println!("    {:>7.1} MB  {site}", *bytes as f64 / MB);
                }
            }
        }
    }
    #[cfg(not(feature = "heap-sites"))]
    if sites > 0 {
        eprintln!("--sites needs a build with `--features heap-sites` (and line tables for the file names)");
    }
    if let Some(b) = peak_rss_mb() {
        println!("\npeak resident memory of the process: {b:.0} MiB");
    }
    Ok(())
}
