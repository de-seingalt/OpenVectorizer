//! `openvectorizer detect`: measurement of the primitive detectors of stage D on synthetic
//! scenes with an exact ground truth (docs/ALGORITHME.md §13.1): segments, corners, circles,
//! ellipses, false detections on images without structure, timings.

use std::time::Instant;

use anyhow::Result;
use openvectorizer_core::analysis::analyze;
use openvectorizer_core::detect::eval::{Accuracy, counts, measure, mismatches, run};
use openvectorizer_core::detect::{DetectConfig, detect};
use openvectorizer_core::edges::eval::{Content, scene};
use openvectorizer_core::edges::{EdgeConfig, detect as edges};
use openvectorizer_core::synth::Blend;
use openvectorizer_core::synth::random::{ALL_KINDS, scene as random_scene};
use openvectorizer_core::{Options, Tracer, vectorize_traced};

use crate::edgebench::{
    CONDITIONS, Condition, EMPTY_KINDS, degrade, empty_image, megapixels, peak_rss_mb, through_jpeg,
};

fn conditions() -> Vec<Condition> {
    // net, 30 dB, 20 dB, blur 1, blur 2, JPEG q90, JPEG q50, JPEG q50 + blur 1, JPEG q30 + blur 1.
    [0, 2, 3, 5, 6, 8, 9, 10, 11].iter().map(|&k| CONDITIONS[k]).collect()
}

fn accuracy_table(scenes: u32, size: u32, config: &DetectConfig) -> Result<()> {
    println!(
        "\n{:<20} {:>12} {:>8} | {:>12} {:>8} {:>8} {:>8} | {:>9} {:>8} {:>8} | {:>9} {:>8} {:>8} {:>7} | {:>12}",
        "condition",
        "segments",
        "bouts px",
        "coins",
        "pos px",
        "vif/arr",
        "rayon",
        "cercles",
        "centre",
        "rayon",
        "ellipses",
        "centre",
        "axes",
        "angle°",
        "en trop s/c/a/t"
    );
    for c in conditions() {
        let mut total = Accuracy::default();
        for k in 0..u64::from(scenes) {
            let sc = scene(1 + k, size, Content::Shapes, Blend::Srgb);
            let image = degrade(&sc, c, 1 + k)?;
            total.merge(&measure(&run(&image, config), &sc));
        }
        let a = total;
        println!(
            "{:<20} {:>4}/{:<3} {:>3.0}% {:>8.3} | {:>4}/{:<3} {:>3.0}% {:>8.3} {:>7.1}% {:>7.1}% | {:>3}/{:<3}  {:>8.3} {:>7.2}% | {:>3}/{:<3}  {:>8.3} {:>7.2}% {:>7.2} | {:>4}/{:>3}/{:>3}/{:>3}",
            c.name,
            a.segments_found,
            a.segments,
            100.0 * a.segment_recall(),
            a.end_rms(),
            a.corners_found,
            a.corners,
            100.0 * a.corner_rate(),
            a.corner_rms(),
            100.0 * a.kind_rate(),
            100.0 * a.radius_error(),
            a.circles_found,
            a.circles,
            a.circle_rms(),
            100.0 * a.circle_radius_error(),
            a.ellipses_found,
            a.ellipses,
            a.ellipse_rms(),
            100.0 * a.axes_error(),
            a.angle_error(),
            a.extra_segments,
            a.extra_corners,
            a.extra_conics,
            a.blobs,
        );
    }
    Ok(())
}

fn false_table(config: &DetectConfig) -> Result<()> {
    const SIZE: u32 = 512;
    const IMAGES: u32 = 4;
    println!(
        "\n{:<38} {:>10} {:>10} {:>10} {:>10} {:>10}",
        "image sans structure (repères par MP)", "segments", "coins", "arcs", "taches", "total"
    );
    let mut grand = 0usize;
    for kind in 0..EMPTY_KINDS {
        let mut c = [0usize; 4];
        let mut name = "";
        for k in 0..u64::from(IMAGES) {
            let (n, image) = empty_image(kind, SIZE, 7 + k)?;
            name = n;
            let found = counts(&run(&image, config));
            for (t, f) in c.iter_mut().zip(found) {
                *t += f;
            }
        }
        let mp = megapixels(IMAGES, SIZE);
        let total: usize = c.iter().sum();
        grand += total;
        println!(
            "{:<38} {:>10.1} {:>10.1} {:>10.1} {:>10.1} {:>10.1}",
            name,
            c[0] as f64 / mp,
            c[1] as f64 / mp,
            c[2] as f64 / mp,
            c[3] as f64 / mp,
            total as f64 / mp
        );
    }
    println!(
        "toutes images : {:.2} repères par MP",
        grand as f64 / megapixels(IMAGES * EMPTY_KINDS as u32, SIZE)
    );
    Ok(())
}

fn timing_table(config: &DetectConfig) -> Result<()> {
    println!("\nImage de 1920 × 1080 (2,07 MP), 60 formes ; temps en ms, meilleur de 3");
    let sc = random_scene(5, 1920, 1080, 60, &ALL_KINDS);
    let clean = sc.image();
    let compressed = through_jpeg(&clean, 60)?;
    for (name, image) in [("nette", &clean), ("JPEG q60", &compressed)] {
        let mut clock = || 0.0;
        let (analysis, _) = analyze(image, &mut clock);
        let (e, _) = edges(image, &analysis, &EdgeConfig::default(), &mut clock);
        let mut best: Option<Vec<(&'static str, f64)>> = None;
        let mut summary = String::new();
        for _ in 0..3 {
            let start = Instant::now();
            let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
            let (d, t) = detect(image, &analysis, &e, config, &mut clock);
            if best.as_ref().is_none_or(|b| t.iter().map(|x| x.1).sum::<f64>() < b.iter().map(|x| x.1).sum())
            {
                best = Some(t);
            }
            let s = d.stats;
            summary = format!(
                "{} points de bord ; {} segments ({} poussés, {} fusions), {} coins dont {} arrondis, {} arcs/cercles/ellipses ({} regroupements), {} taches ; {} tests par paires{}",
                e.points.len(),
                s.segments,
                s.grown,
                s.fused,
                s.corners,
                s.rounded,
                s.arcs,
                s.grouped,
                s.blobs,
                s.pair_tests,
                if s.capped { " (plafond atteint)" } else { "" }
            );
        }
        let t = best.unwrap_or_default();
        let stages: Vec<String> = t.iter().map(|(k, ms)| format!("{k} {ms:.1}")).collect();
        println!(
            "  {name} : étape D {} — total {:.1} ms\n    {summary}",
            stages.join(", "),
            t.iter().map(|x| x.1).sum::<f64>()
        );
    }
    // The whole vectorization, with the stage-D and tracing laps (best of 3), for both tracers.
    let before = peak_rss_mb();
    for (name, tracer) in [("tracé segmenté", Tracer::Segmented), ("ancien tracé", Tracer::Legacy)] {
        let mut options = Options::default();
        options.experimental.tracer = tracer;
        let mut best = f64::INFINITY;
        let (mut lap, mut tracing) = (0.0, 0.0);
        for _ in 0..3 {
            let start = Instant::now();
            let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
            let (out, trace) = vectorize_traced(&clean, &options, false, &mut clock)?;
            let total: f64 = trace.timings.iter().map(|t| t.1).sum();
            if total < best {
                best = total;
                lap =
                    trace.timings.iter().filter(|t| t.0 == "detect" || t.0 == "junctions").map(|t| t.1).sum();
                tracing = trace.timings.iter().filter(|t| t.0 == "tracing").map(|t| t.1).sum();
            }
            let _ = out;
        }
        println!(
            "  vectorisation complète (nette, {name}) : {best:.0} ms, dont étape D {lap:.0} ms et tracé {tracing:.0} ms"
        );
    }
    if let (Some(a), Some(b)) = (before, peak_rss_mb()) {
        println!("  pic de mémoire résidente du processus : {b:.0} Mo (avant : {a:.0} Mo)");
    }
    Ok(())
}

/// What the detectors miss on the scenes of condition `k` (debugging aid).
fn dump(k: usize, scenes: u32, size: u32, config: &DetectConfig) -> Result<()> {
    let c = conditions()[k];
    println!("{}", c.name);
    for s in 0..u64::from(scenes) {
        let sc = scene(1 + s, size, Content::Shapes, Blend::Srgb);
        let image = degrade(&sc, c, 1 + s)?;
        for line in mismatches(&run(&image, config), &sc) {
            println!("  scène {} : {line}", 1 + s);
        }
    }
    Ok(())
}

/// Stage D on image files: counts and timings (best of 3).
fn on_images(paths: &[std::path::PathBuf], config: &DetectConfig) -> Result<()> {
    for path in paths {
        let image = crate::bench::load_raster(path)?;
        let mut clock = || 0.0;
        let (analysis, _) = analyze(&image, &mut clock);
        let (e, _) = edges(&image, &analysis, &EdgeConfig::default(), &mut clock);
        let mut best: Option<(f64, String)> = None;
        for _ in 0..3 {
            let start = Instant::now();
            let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
            let (d, t) = detect(&image, &analysis, &e, config, &mut clock);
            let total: f64 = t.iter().map(|x| x.1).sum();
            if best.as_ref().is_none_or(|b| total < b.0) {
                let stages: Vec<String> = t.iter().map(|(k, ms)| format!("{k} {ms:.1}")).collect();
                best = Some((total, format!("{} ; {:?}", stages.join(", "), d.stats)));
            }
        }
        let (total, line) = best.unwrap_or_default();
        println!(
            "{} ({}×{}, {} points) : {total:.0} ms — {line}",
            path.display(),
            image.width(),
            image.height(),
            e.points.len()
        );
    }
    Ok(())
}

/// `openvectorizer detect`.
pub fn detect_report(
    scenes: u32,
    size: u32,
    timings: bool,
    dump_condition: Option<usize>,
    images: &[std::path::PathBuf],
) -> Result<()> {
    let config = DetectConfig::default();
    if !images.is_empty() {
        return on_images(images, &config);
    }
    if let Some(k) = dump_condition {
        return dump(k, scenes, size, &config);
    }
    println!("Détecteurs de primitives sur scènes synthétiques ({scenes} scènes de {size} px par condition)");
    accuracy_table(scenes, size, &config)?;
    false_table(&config)?;
    if timings {
        timing_table(&config)?;
    }
    Ok(())
}
