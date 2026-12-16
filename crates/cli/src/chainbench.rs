//! `openvectorizer chain`: measurements of the linear chain (docs/research/14-linear-chain.md).
//! For every case of the benchmark: the signals measured before the clean-up (classification,
//! noise model, cheap statistics of the image), and the edges found on the image before the
//! clean-up and on its clean-up at a few strengths (the noise model of the image before it).
//! Also the adaptive strength of the study's rule, which `eval --pre-clean auto` applies.

use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use openvectorizer_core::analysis::analyze_levels;
use openvectorizer_core::edges::{EdgeConfig, detect};
use openvectorizer_core::raster::oklab::{decode, decode_slope};
use openvectorizer_core::{Options, RgbaImage, clean_up, clean_up_signature, cleaned_reading, pixel};
use openvectorizer_eval::{render_svg_with, usvg};
use serde::Serialize;

use crate::bench::{Variant, collect, load_raster, svg_size};

/// Signals measured on an image before any clean-up.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct Signals {
    pub(crate) megapixels: f64,
    pub(crate) jpeg_score: f64,
    pub(crate) jpeg_significance: f64,
    pub(crate) jpeg: bool,
    pub(crate) transparent: bool,
    pub(crate) pixel_art: bool,
    /// Noise at mid gray and its largest value over the levels (8-bit codes, mean of R, G, B).
    pub(crate) noise_mid: f64,
    pub(crate) noise_max: f64,
    /// Local noise factor of the tiles: median and 90th percentile.
    pub(crate) tile_median: f64,
    pub(crate) tile_p90: f64,
    /// Share of the 8 × 8 tiles made of one color, and of those spanning at most 2 codes.
    pub(crate) flat_tiles: f64,
    pub(crate) near_flat_tiles: f64,
    /// Share of the pixels in the 16 most frequent colors; distinct colors per megapixel.
    pub(crate) top16: f64,
    pub(crate) colors_per_mp: f64,
    /// Strong steps (luma ≥ 40 codes between neighbors) per megapixel, and the share of them
    /// with flat pixels on both sides within 2 px (a crisp drawn edge).
    pub(crate) steps_per_mp: f64,
    pub(crate) crisp: f64,
    /// Share of the pixels 2 to 5 px from a strong step that are a local extremum of at least
    /// 2 codes along the line (ringing of a compressed edge; a blurred or drawn edge is monotone).
    pub(crate) ringing: f64,
}

fn quantile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// The signals of `image` (the image analyzed: the source, or its reduction to the cap).
pub(crate) fn signals(image: &RgbaImage) -> Signals {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let px = image.data();
    let (a, _) = analyze_levels(image, false, &mut || 0.0);
    let codes = |v: f64| {
        let lin = decode(v);
        a.noise.channels.iter().map(|lf| lf.sigma(lin, 1.0) / decode_slope(v) * 255.0).sum::<f64>() / 3.0
    };
    let noise_mid = codes(0.5);
    let noise_max = (1..10).map(|k| codes(f64::from(k) / 10.0)).fold(0.0, f64::max);
    let (_, _, tiles) = a.noise.tile_factors();
    let mut tiles: Vec<f64> = tiles.iter().map(|&t| f64::from(t)).collect();
    let tile_median = quantile(&mut tiles, 0.5);
    let tile_p90 = quantile(&mut tiles, 0.9);

    let (mut flat, mut near_flat, mut all) = (0usize, 0usize, 0usize);
    for ty in 0..h / 8 {
        for tx in 0..w / 8 {
            let (mut lo, mut hi) = ([255u8; 4], [0u8; 4]);
            for y in ty * 8..ty * 8 + 8 {
                for x in tx * 8..tx * 8 + 8 {
                    let p = &px[4 * (y * w + x)..4 * (y * w + x) + 4];
                    for c in 0..4 {
                        lo[c] = lo[c].min(p[c]);
                        hi[c] = hi[c].max(p[c]);
                    }
                }
            }
            all += 1;
            let span = (0..4).map(|c| hi[c] - lo[c]).max().unwrap_or(0);
            flat += usize::from(span == 0);
            near_flat += usize::from(span <= 2);
        }
    }
    let mut counts: HashMap<u32, u32> = HashMap::new();
    for p in px.as_chunks::<4>().0 {
        *counts.entry(u32::from_le_bytes(*p)).or_default() += 1;
    }
    let mut freq: Vec<u32> = counts.values().copied().collect();
    freq.sort_unstable_by(|a, b| b.cmp(a));
    let n = (w * h) as f64;
    let top16 = freq.iter().take(16).map(|&c| f64::from(c)).sum::<f64>() / n;
    let colors_per_mp = counts.len() as f64 / (n / 1e6);
    drop(counts);

    let luma: Vec<i32> = px
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (77 * i32::from(p[0]) + 150 * i32::from(p[1]) + 29 * i32::from(p[2])) >> 8)
        .collect();
    let (mut strong, mut crisp, mut around, mut extrema) = (0usize, 0usize, 0usize, 0usize);
    let mut line = |get: &dyn Fn(usize) -> i32, len: usize| {
        for x in 2..len.saturating_sub(3) {
            if (get(x + 1) - get(x)).abs() >= 40 {
                strong += 1;
                let left = (get(x) - get(x - 1)).abs() <= 3 || (get(x - 1) - get(x - 2)).abs() <= 3;
                let right = (get(x + 2) - get(x + 1)).abs() <= 3 || (get(x + 3) - get(x + 2)).abs() <= 3;
                crisp += usize::from(left && right);
                for d in 2..=5 {
                    for p in [x.checked_sub(d), Some(x + 1 + d)].into_iter().flatten() {
                        if p >= 1 && p + 1 < len {
                            around += 1;
                            let (a, b, c) = (get(p - 1), get(p), get(p + 1));
                            let peak = b - a.max(c) >= 2 || a.min(c) - b >= 2;
                            extrema += usize::from(peak);
                        }
                    }
                }
            }
        }
    };
    for y in 0..h {
        line(&|x| luma[y * w + x], w);
    }
    for x in 0..w {
        line(&|y| luma[y * w + x], h);
    }
    Signals {
        megapixels: n / 1e6,
        jpeg_score: a.info.jpeg_score,
        jpeg_significance: a.info.jpeg_significance,
        jpeg: a.info.jpeg,
        transparent: a.info.transparent,
        pixel_art: pixel::cells(image, &Options::default()).is_some(),
        noise_mid,
        noise_max,
        tile_median,
        tile_p90,
        flat_tiles: flat as f64 / all.max(1) as f64,
        near_flat_tiles: near_flat as f64 / all.max(1) as f64,
        top16,
        colors_per_mp,
        steps_per_mp: strong as f64 / (n / 1e6),
        crisp: if strong == 0 { 1.0 } else { crisp as f64 / strong as f64 },
        ringing: if around == 0 { 0.0 } else { extrema as f64 / around as f64 },
    }
}

/// The clean-up strength of the study's rule (docs/research/14-linear-chain.md §3), decided once
/// from the signals measured before the clean-up.
pub(crate) fn auto_strength(s: &Signals) -> f32 {
    if s.pixel_art {
        return 0.0;
    }
    if s.jpeg || s.noise_mid >= NOISY_CODES { CLEANED_STRENGTH } else { 0.0 }
}

/// \[calibration] Noise at mid gray (codes) from which an image is cleaned (research 14 §3.4).
const NOISY_CODES: f64 = 3.0;
/// \[calibration] Strength of the clean-up of a JPEG or noisy image (research 14 §3.4).
const CLEANED_STRENGTH: f32 = 0.7;

/// Strengths of the edge measurement of `chain`.
const STRENGTHS: [f32; 4] = [0.0, 0.35, 0.7, 1.0];

#[derive(Serialize)]
struct EdgeCount {
    strength: f32,
    points: usize,
    chains: usize,
    long_chains: usize,
    threshold_scale: f64,
    /// Noise at mid gray measured again on the cleaned image (codes).
    noise_after: f64,
    cleanup_ms: f64,
}

#[derive(Serialize)]
struct Row<'a> {
    key: String,
    category: &'a str,
    variant: &'static str,
    signals: Signals,
    auto: f32,
    /// The strength the engine decides (`raster::cleanup`) with the default settings.
    engine: f32,
    /// The engine's two-level noise (research 15 §4): away from the steps, at the clipped levels.
    noise_far: f64,
    noise_clip: f64,
    edges: Vec<EdgeCount>,
}

/// `chain`: one JSON line per case on `out`.
pub(crate) fn run(
    corpus: &Path,
    filter: Option<&str>,
    variants: &[Variant],
    out: &Path,
    signals_only: bool,
) -> Result<()> {
    let mut sources = Vec::new();
    collect(corpus, corpus, &mut sources)?;
    sources.retain(|s| filter.is_none_or(|f| s.name.contains(f)));
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    if sources.is_empty() {
        bail!("no images found in {}", corpus.display());
    }
    let mut svg_options = usvg::Options::default();
    let fonts = corpus.join("fonts");
    if fonts.is_dir() {
        svg_options.fontdb_mut().load_fonts_dir(&fonts);
    }
    let mut file = fs::File::create(out).with_context(|| format!("creating {}", out.display()))?;
    for src in &sources {
        let reference = if src.ground_truth {
            let svg = fs::read_to_string(&src.path)?;
            let (w, h) = svg_size(&svg).context("root <svg> needs width and height")?;
            render_svg_with(&svg, w, h, &svg_options)?
        } else {
            load_raster(&src.path)?
        };
        let degradable = src.ground_truth || src.category == "photos";
        for &variant in variants.iter().filter(|v| degradable || **v == Variant::Clean) {
            let input = variant.apply(&reference)?;
            let signals = signals(&input);
            let auto = auto_strength(&signals);
            let sig = clean_up_signature(&input, &Options::default());
            let engine = sig.strength(&Options::default());
            let (analysis, _) = analyze_levels(&input, true, &mut || 0.0);
            let mut edges = Vec::new();
            for s in STRENGTHS.into_iter().filter(|_| !signals_only) {
                let t = Instant::now();
                let cleaned = if s > 0.0 && !signals.pixel_art { clean_up(&input, s) } else { None };
                let cleanup_ms = t.elapsed().as_secs_f64() * 1000.0;
                let (image, read, noise_after) = if let Some(c) = &cleaned {
                    let (_, read) = cleaned_reading(&input, &analysis, s).context("clean-up")?;
                    (c, read, signals_noise(c))
                } else {
                    let (a, _) = analyze_levels(&input, true, &mut || 0.0);
                    (&input, a, signals.noise_mid)
                };
                let (e, _) = detect(image, &read, &EdgeConfig::default(), &mut || 0.0);
                edges.push(EdgeCount {
                    strength: s,
                    points: e.points.len(),
                    chains: e.chains.len(),
                    long_chains: e.chains.iter().filter(|c| c.len >= 8).count(),
                    threshold_scale: e.stats.threshold_scale,
                    noise_after,
                    cleanup_ms,
                });
            }
            let row = Row {
                key: format!("{}@{}", src.name, variant.name()),
                category: &src.category,
                variant: variant.name(),
                signals,
                auto,
                engine,
                noise_far: sig.two_level.far,
                noise_clip: sig.two_level.clip,
                edges,
            };
            writeln!(file, "{}", serde_json::to_string(&row)?)?;
            eprintln!("{}", row.key);
        }
    }
    Ok(())
}

/// Noise at mid gray of `image` (codes).
pub(crate) fn signals_noise(image: &RgbaImage) -> f64 {
    let (a, _) = analyze_levels(image, false, &mut || 0.0);
    let lin = decode(0.5);
    a.noise.channels.iter().map(|lf| lf.sigma(lin, 1.0) / decode_slope(0.5) * 255.0).sum::<f64>() / 3.0
}
