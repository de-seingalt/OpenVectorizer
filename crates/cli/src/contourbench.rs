//! `openvectorizer contour`: the contour-quality prototype (docs/research/16-contour-quality.md)
//! on the benchmark, or on given SVGs against a ground truth.
//!
//! Benchmark mode vectorizes each case like `eval` (one source at a time) and writes one JSON line
//! per case: the `eval` metrics and [`openvectorizer_eval::contour::ContourMetrics`]. With
//! `--save DIR` the SVGs (and each input once) are kept for side-by-side sheets.

use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use openvectorizer_core::{Options, RgbaImage, vectorize};
use openvectorizer_eval::contour::{self, ContourMetrics};
use openvectorizer_eval::{Metrics, evaluate, render_svg_with, usvg};
use serde::Serialize;

use crate::bench::{self, Variant};

pub struct ContourArgs<'a> {
    pub corpus: &'a Path,
    pub filter: Option<&'a str>,
    pub variants: &'a [Variant],
    pub options: &'a Options,
    pub out: &'a Path,
    pub save: Option<&'a Path>,
    /// Ground-truth sources only (skip photos and other rasters).
    pub truth_only: bool,
}

#[derive(Serialize)]
struct Line<'a> {
    key: &'a str,
    category: &'a str,
    variant: &'a str,
    #[serde(flatten)]
    metrics: Metrics,
    contour: ContourMetrics,
    ms: f64,
    contour_ms: f64,
}

fn svg_options(corpus: &Path) -> usvg::Options<'static> {
    let mut o = usvg::Options::default();
    let fonts = corpus.join("fonts");
    if fonts.is_dir() {
        o.fontdb_mut().load_fonts_dir(&fonts);
    }
    o
}

pub fn run(args: &ContourArgs) -> Result<()> {
    let mut sources = Vec::new();
    bench::collect(args.corpus, args.corpus, &mut sources)?;
    sources.retain(|s| args.filter.is_none_or(|f| s.name.contains(f)));
    sources.retain(|s| !args.truth_only || s.ground_truth);
    sources.sort_by(|a, b| a.name.cmp(&b.name));
    if sources.is_empty() {
        bail!("no images found in {}", args.corpus.display());
    }
    let opts = svg_options(args.corpus);
    if let Some(dir) = args.out.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut out = fs::File::create(args.out).with_context(|| format!("creating {}", args.out.display()))?;
    for src in &sources {
        let truth = if src.ground_truth { Some(fs::read_to_string(&src.path)?) } else { None };
        let reference = match &truth {
            Some(svg) => {
                let (w, h) = bench::svg_size(svg)
                    .with_context(|| format!("{}: root <svg> needs width and height", src.path.display()))?;
                render_svg_with(svg, w, h, &opts)?
            }
            None => bench::load_raster(&src.path)?,
        };
        let degradable = src.ground_truth || src.category == "photos";
        for variant in args.variants.iter().copied().filter(|v| degradable || *v == Variant::Clean) {
            let key = format!("{}@{}", src.name, variant.name());
            let input = variant.apply(&reference)?;
            let t = Instant::now();
            let result = vectorize(&input, args.options).with_context(|| key.clone())?;
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let metrics = evaluate(&reference, &result.svg)?;
            let t = Instant::now();
            let c = contour::measure(&reference, truth.as_deref(), &result.svg, &opts)
                .with_context(|| format!("contour of {key}"))?;
            let contour_ms = t.elapsed().as_secs_f64() * 1000.0;
            if let Some(dir) = args.save {
                save(dir, &key, &input, &result.svg)?;
            }
            println!("{}", summary_row(&key, &metrics, &c));
            let line = Line {
                key: &key,
                category: &src.category,
                variant: variant.name(),
                metrics,
                contour: c,
                ms,
                contour_ms,
            };
            writeln!(out, "{}", serde_json::to_string(&line)?)?;
        }
    }
    Ok(())
}

fn save(dir: &Path, key: &str, input: &RgbaImage, svg: &str) -> Result<()> {
    let stem = key.replace(".svg@", "@").replace(".png@", "@").replace(".jpg@", "@").replace('/', "__");
    fs::create_dir_all(dir)?;
    fs::write(dir.join(format!("{stem}.svg")), svg)?;
    let input_path = dir.join(format!("{stem}.in.png"));
    if !input_path.exists() {
        image::save_buffer(
            &input_path,
            input.data(),
            input.width(),
            input.height(),
            image::ExtendedColorType::Rgba8,
        )?;
    }
    Ok(())
}

fn summary_row(key: &str, m: &Metrics, c: &ContourMetrics) -> String {
    let mut s = format!("{key:<48} ΔE {:>6.3} p95 {:>6.2} ×{} ", m.delta_e_mean, m.delta_e_p95, c.scale);
    if let Some(t) = &c.truth {
        let _ = write!(
            s,
            "dist {:.3} p95 {:.2} miss {:.3} spur {:.3} ({}) normal {:.1}° notched {:.3} corners {}: recall {:.2} pos {:.2} ang {:.1}° spur/100 {:.1} kinks/100 {:.1} bend+ {:.2}° colors {} lost {} loss {:.3} ",
            t.edge_mean,
            t.edge_p95,
            t.missed,
            t.spurious,
            t.spurious_pieces,
            t.normal_err,
            t.notched,
            t.corners,
            t.corner_recall,
            t.corner_pos_err,
            t.corner_angle_err,
            t.spurious_corners,
            t.spurious_kinks,
            t.bend_excess,
            t.colors,
            t.colors_lost,
            t.color_loss
        );
    }
    let f = &c.free;
    let _ = write!(
        s,
        "jag {:.1}° ({:.3}, cover {:.2}) corners/100 {:.1} kinks/100 {:.1} bend {:.2}°",
        f.jag_ref, f.jag_ref_notched, f.jag_ref_cover, f.corners_per_100, f.kinks_per_100, f.bend
    );
    s
}

/// Score given SVGs against a ground-truth SVG (rendered at its size: the reference), or a raster
/// reference alone (truth-free terms only). `dump`: the boundary maps at the measure's scale.
pub fn files(
    truth: Option<&Path>,
    reference: Option<&Path>,
    svgs: &[PathBuf],
    dump: Option<&Path>,
) -> Result<()> {
    let opts = svg_options(Path::new("testdata"));
    let truth_svg = truth.map(fs::read_to_string).transpose()?;
    let reference = match (reference, &truth_svg) {
        (Some(p), _) => bench::load_raster(p)?,
        (None, Some(svg)) => {
            let (w, h) = bench::svg_size(svg).context("truth: root <svg> needs width and height")?;
            render_svg_with(svg, w, h, &opts)?
        }
        (None, None) => bail!("give --truth or --reference"),
    };
    let k = contour::scale_for(reference.width(), reference.height());
    let mut all: Vec<(String, String)> =
        svgs.iter().map(|p| Ok((p.display().to_string(), fs::read_to_string(p)?))).collect::<Result<_>>()?;
    if let (Some(t), Some(p)) = (&truth_svg, truth) {
        all.insert(0, (format!("{} (truth)", p.display()), t.clone()));
    }
    for (i, (name, svg)) in all.iter().enumerate() {
        let m = evaluate(&reference, svg)?;
        let c = contour::measure(&reference, truth_svg.as_deref(), svg, &opts)?;
        println!("{}", summary_row(name, &m, &c));
        if let Some(dir) = dump {
            fs::create_dir_all(dir)?;
            let map = contour::boundary_map(svg, reference.width(), reference.height(), k, &opts)?;
            let path = dir.join(format!("{i}.edges.png"));
            image::save_buffer(
                &path,
                map.data(),
                map.width(),
                map.height(),
                image::ExtendedColorType::Rgba8,
            )?;
            let render = render_svg_with(svg, reference.width() * k, reference.height() * k, &opts)?;
            let path = dir.join(format!("{i}.render.png"));
            image::save_buffer(
                &path,
                render.data(),
                render.width(),
                render.height(),
                image::ExtendedColorType::Rgba8,
            )?;
        }
    }
    Ok(())
}
