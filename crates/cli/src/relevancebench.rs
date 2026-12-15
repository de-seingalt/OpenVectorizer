//! `openvectorizer relevance`: the protocol of docs/research/13-relevance.md §3, kept so that the
//! score's constants can be measured again when the edge chains change (research 13 §7.1).
//!
//! The relevance of the edge chains is judged as a boundary classifier (Martin, Fowlkes & Malik
//! 2004), on chains: **recall**, the truth's edge weight covered by the kept chains within a
//! tolerance over the weight covered by all chains; **precision**, the share of the kept chains'
//! points that lie on the truth; and a **ranking** test, the precision of the most relevant
//! chains that reach 95 % of the truth the chains explain (independent of a minimum).
//!
//! Corpora: the ground-truth SVGs of the benchmark (pixel art left out) in five variants, against
//! every edge of their clean rendering; the photographs in four variants, against the chains of
//! the clean photograph; and the subject-over-texture scenes of `synth::texture`, against the
//! subject's outlines only.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use openvectorizer_core::raster::Plane;
use openvectorizer_core::relevance::{self, cues::Cues};
use openvectorizer_core::synth::texture::{Texture, study_set, subject_over_texture};
use openvectorizer_core::{Options, RgbaImage, Session};
use openvectorizer_eval::{render_svg_with, usvg};

use crate::bench::{Variant, load_raster, svg_size};

fn sq(v: f64) -> f64 {
    v * v
}

/// Minimums at which the selections are measured.
const MINIMUMS: [f32; 3] = [0.2, 0.35, 0.5];
/// The minimum of the classes (research 13 §6): the lowest class lies under half of it.
const CLASS_MINIMUM: f32 = 0.35;
/// Truth: a step of at least 1.5 ΔE (Oklab ×100) between neighboring pixels, weighted by its
/// size capped at 20 ΔE.
const TRUTH_STEP: f64 = 0.015;
const TRUTH_CAP: f64 = 0.2;
/// Tolerance of the matches (px of the reference), and at half size.
const TOLERANCE: f64 = 1.5;
const TOLERANCE_HALF: f64 = 2.5;
/// Share of the explained truth the ranking test reaches.
const RANKING_RECALL: f64 = 0.95;

/// Truth: edge items (x, y, weight) in the reference's pixels.
struct Truth {
    width: u32,
    height: u32,
    items: Vec<(f64, f64, f64)>,
}

/// The cracks of `image` whose visible step is at least [`TRUTH_STEP`].
fn image_truth(image: &RgbaImage) -> Truth {
    let lab = openvectorizer_core::raster::oklab::oklab_planes(image);
    let alpha = openvectorizer_core::raster::oklab::alpha_plane(image);
    let (w, h) = (image.width(), image.height());
    let step = |x0: u32, y0: u32, x1: u32, y1: u32| {
        let (a0, a1) = (f64::from(alpha.get(x0, y0)), f64::from(alpha.get(x1, y1)));
        let seen = a0.min(a1);
        let mut d2 = (a1 - a0) * (a1 - a0);
        for p in &lab {
            let d = f64::from(p.get(x1, y1)) - f64::from(p.get(x0, y0));
            d2 += seen * seen * d * d;
        }
        d2.sqrt()
    };
    let mut items = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if x + 1 < w {
                let d = step(x, y, x + 1, y);
                if d >= TRUTH_STEP {
                    items.push((f64::from(x) + 1.0, f64::from(y) + 0.5, d.min(TRUTH_CAP)));
                }
            }
            if y + 1 < h {
                let d = step(x, y, x, y + 1);
                if d >= TRUTH_STEP {
                    items.push((f64::from(x) + 0.5, f64::from(y) + 1.0, d.min(TRUTH_CAP)));
                }
            }
        }
    }
    Truth { width: w, height: h, items }
}

/// The cracks where the subject's coverage steps by a quarter or more.
fn coverage_truth(cov: &Plane<f64>) -> Truth {
    let (w, h) = (cov.width(), cov.height());
    let mut items = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if x + 1 < w && (cov.get(x + 1, y) - cov.get(x, y)).abs() >= 0.25 {
                items.push((f64::from(x) + 1.0, f64::from(y) + 0.5, 1.0));
            }
            if y + 1 < h && (cov.get(x, y + 1) - cov.get(x, y)).abs() >= 0.25 {
                items.push((f64::from(x) + 0.5, f64::from(y) + 1.0, 1.0));
            }
        }
    }
    Truth { width: w, height: h, items }
}

/// `--pre-clean auto`: the sessions read the input cleaned by the adaptive rule of
/// docs/research/14-linear-chain.md, as `eval --pre-clean auto` does.
pub(crate) static PRE_CLEAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `--raw`: the sessions read the image without the Preparation clean-up (the measurements of
/// research 13, before the linear chain of research 14).
pub(crate) static RAW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn session(image: &RgbaImage) -> Result<Session> {
    if PRE_CLEAN.load(std::sync::atomic::Ordering::Relaxed) {
        let (prepared, options, _) = crate::bench::pre_clean(image, &Options::default(), -1.0, "relevance");
        return Session::new(prepared.as_ref().unwrap_or(image), &options, &mut || 0.0).context("session");
    }
    let mut options = Options::default();
    if RAW.load(std::sync::atomic::Ordering::Relaxed) {
        options.preprocessing.clean_strength = Some(0.0);
    } else {
        let strength = openvectorizer_core::clean_up_signature(image, &options).strength(&options);
        eprintln!("chain\trelevance\t{strength}");
    }
    Session::new(image, &options, &mut || 0.0).context("session")
}

/// The chains of a session for the measurements: points in the reference's pixels, relevance,
/// guard, length.
struct Chains {
    points: Vec<Vec<(f64, f64)>>,
    relevance: Vec<f32>,
    guarded: Vec<bool>,
    length: Vec<f64>,
    sparse: bool,
    per_mp: f64,
}

fn chains(s: &Session, reference: (u32, u32)) -> Chains {
    let (edges, cues, (w, _)) = s.relevance_inputs();
    let k = f64::from(reference.0) / f64::from(w);
    chains_of(edges, cues, k)
}

fn chains_of(edges: &openvectorizer_core::edges::Edges, cues: &Cues, k: f64) -> Chains {
    let p = &edges.points;
    let mut out = Chains {
        points: Vec::new(),
        relevance: Vec::new(),
        guarded: Vec::new(),
        length: Vec::new(),
        sparse: false,
        per_mp: 0.0,
    };
    for (i, c) in edges.chains.iter().enumerate() {
        let (_, r, g) = relevance::measured_score(&relevance::chain_measured(cues, i), &cues.image);
        out.points.push(c.range().map(|j| (p.x[j] * k, p.y[j] * k)).collect());
        out.relevance.push(r);
        out.guarded.push(g);
        out.length.push(f64::from(cues.chains[i].length) * k);
    }
    out.sparse = relevance::sparse(&cues.image);
    out.per_mp = f64::from(cues.image.chains_per_mp);
    out
}

/// Pixel offsets within `r`.
fn disc(r: f64) -> Vec<(i64, i64)> {
    let n = r.ceil() as i64;
    let mut v = Vec::new();
    for dy in -n..=n {
        for dx in -n..=n {
            if ((dx * dx + dy * dy) as f64) <= r * r {
                v.push((dx, dy));
            }
        }
    }
    v
}

struct Grid {
    w: i64,
    h: i64,
}

impl Grid {
    fn at(&self, x: f64, y: f64) -> Option<usize> {
        let (i, j) = (x.floor() as i64, y.floor() as i64);
        (i >= 0 && j >= 0 && i < self.w && j < self.h).then(|| (j * self.w + i) as usize)
    }
}

/// Per case: for each minimum, (chains kept, length kept, recall, precision); the class recall;
/// the ranking precision; the precision of all chains.
#[derive(Debug, Clone, Default)]
pub(crate) struct CaseStats {
    kept: [f64; 3],
    length: [f64; 3],
    recall: [f64; 3],
    precision: [f64; 3],
    class_recall: f64,
    ranking: f64,
    precision_all: f64,
    chains: usize,
    sparse: bool,
    per_mp: f64,
}

#[allow(clippy::too_many_lines)] // coverage, selections, classes and ranking of one case
fn measure(truth: &Truth, ch: &Chains, tol: f64) -> CaseStats {
    let grid = Grid { w: i64::from(truth.width), h: i64::from(truth.height) };
    let n = (truth.width as usize) * (truth.height as usize);
    let offsets = disc(tol);
    // Nearest chain to each pixel within the tolerance (squared distance, chain).
    let mut nearest = vec![(f64::MAX, u32::MAX); n];
    for (c, pts) in ch.points.iter().enumerate() {
        for &(x, y) in pts {
            for &(dx, dy) in &offsets {
                let (px, py) = (x.floor() + dx as f64, y.floor() + dy as f64);
                if let Some(k) = grid.at(px, py) {
                    let d = sq(px + 0.5 - x) + sq(py + 0.5 - y);
                    if d <= tol * tol && d < nearest[k].0 {
                        nearest[k] = (d, c as u32);
                    }
                }
            }
        }
    }
    // Truth near each pixel.
    let mut on_truth = vec![false; n];
    for &(x, y, _) in &truth.items {
        for &(dx, dy) in &offsets {
            if let Some(k) = grid.at(x + dx as f64, y + dy as f64) {
                on_truth[k] = true;
            }
        }
    }
    // Each truth item: the chains near it (for coverage by a selection) and its nearest one.
    let mut near: Vec<Vec<u32>> = Vec::with_capacity(truth.items.len());
    let mut owner: Vec<Option<u32>> = Vec::with_capacity(truth.items.len());
    {
        // Chains whose points lie within the tolerance of each pixel: a list per truth item.
        let mut cover: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        let truth_pixels: std::collections::BTreeSet<usize> =
            truth.items.iter().filter_map(|&(x, y, _)| grid.at(x, y)).collect();
        for (c, pts) in ch.points.iter().enumerate() {
            for &(x, y) in pts {
                for &(dx, dy) in &offsets {
                    let (px, py) = (x.floor() + dx as f64, y.floor() + dy as f64);
                    if let Some(k) = grid.at(px, py)
                        && truth_pixels.contains(&k)
                        && sq(px + 0.5 - x) + sq(py + 0.5 - y) <= tol * tol
                    {
                        let v = cover.entry(k).or_default();
                        if v.last() != Some(&(c as u32)) {
                            v.push(c as u32);
                        }
                    }
                }
            }
        }
        for &(x, y, _) in &truth.items {
            let k = grid.at(x, y);
            near.push(k.and_then(|k| cover.get(&k).cloned()).unwrap_or_default());
            owner.push(k.and_then(|k| (nearest[k].1 != u32::MAX).then_some(nearest[k].1)));
        }
    }
    let covered = |keep: &dyn Fn(usize) -> bool| -> f64 {
        truth
            .items
            .iter()
            .zip(&near)
            .filter(|(_, cs)| cs.iter().any(|&c| keep(c as usize)))
            .map(|(t, _)| t.2)
            .sum()
    };
    // No truth found by any chain (a gradient-only image at half size): nothing to lose.
    let all = covered(&|_| true);
    let share = |v: f64| if all > 0.0 { v / all } else { 1.0 };
    let on =
        |c: usize| ch.points[c].iter().filter(|&&(x, y)| grid.at(x, y).is_some_and(|k| on_truth[k])).count();
    let on_counts: Vec<usize> = (0..ch.points.len()).map(on).collect();
    let total_points: usize = ch.points.iter().map(Vec::len).sum();
    let total_length: f64 = ch.length.iter().sum::<f64>().max(1e-12);
    let mut s =
        CaseStats { chains: ch.points.len(), sparse: ch.sparse, per_mp: ch.per_mp, ..CaseStats::default() };
    s.precision_all = on_counts.iter().sum::<usize>() as f64 / total_points.max(1) as f64;
    for (t, &m) in MINIMUMS.iter().enumerate() {
        let keep = |c: usize| ch.relevance[c] >= m;
        let kept: Vec<usize> = (0..ch.points.len()).filter(|&c| keep(c)).collect();
        s.kept[t] = kept.len() as f64 / ch.points.len().max(1) as f64;
        s.length[t] = kept.iter().map(|&c| ch.length[c]).sum::<f64>() / total_length;
        s.recall[t] = share(covered(&keep));
        let pts: usize = kept.iter().map(|&c| ch.points[c].len()).sum();
        s.precision[t] =
            if pts > 0 { kept.iter().map(|&c| on_counts[c]).sum::<usize>() as f64 / pts as f64 } else { 1.0 };
    }
    s.class_recall =
        share(covered(&|c| ch.sparse || ch.guarded[c] || ch.relevance[c] >= 0.5 * CLASS_MINIMUM));
    // Ranking: each truth item belongs to its nearest chain; the most relevant chains first
    // until 95 % of the claimed weight.
    let mut claimed = vec![0.0f64; ch.points.len()];
    for (t, o) in truth.items.iter().zip(&owner) {
        if let Some(c) = o {
            claimed[*c as usize] += t.2;
        }
    }
    let total: f64 = claimed.iter().sum();
    let mut order: Vec<usize> = (0..ch.points.len()).collect();
    order.sort_by(|&a, &b| ch.relevance[b].total_cmp(&ch.relevance[a]).then(a.cmp(&b)));
    let (mut acc, mut on_sum, mut pts) = (0.0, 0usize, 0usize);
    for &c in &order {
        if total <= 0.0 || acc >= RANKING_RECALL * total {
            break;
        }
        acc += claimed[c];
        on_sum += on_counts[c];
        pts += ch.points[c].len();
    }
    s.ranking = if pts > 0 { on_sum as f64 / pts as f64 } else { 1.0 };
    s
}

/// Mean of the case statistics of a group.
#[derive(Default)]
struct Group {
    n: usize,
    sum: CaseStats,
}

impl Group {
    fn add(&mut self, s: &CaseStats) {
        self.n += 1;
        for t in 0..3 {
            self.sum.kept[t] += s.kept[t];
            self.sum.length[t] += s.length[t];
            self.sum.recall[t] += s.recall[t];
            self.sum.precision[t] += s.precision[t];
        }
        self.sum.class_recall += s.class_recall;
        self.sum.ranking += s.ranking;
        self.sum.precision_all += s.precision_all;
        self.sum.chains += s.chains;
    }
}

fn print_groups(title: &str, groups: &BTreeMap<String, Group>) {
    println!("\n{title}");
    println!(
        "{:<34} {:>4} {:>7} {:>6} | {:>21} | {:>21} | {:>21} | {:>6} {:>6}",
        "group",
        "n",
        "chains",
        "prec",
        "R≥0.20 len/rec/prec",
        "R≥0.35 len/rec/prec",
        "R≥0.50 len/rec/prec",
        "class",
        "rank"
    );
    for (name, g) in groups {
        let n = g.n.max(1) as f64;
        let pc = |v: f64| 100.0 * v / n;
        let sel = |t: usize| {
            format!(
                "{:>5.1} {:>5.1} {:>5.1}",
                pc(g.sum.length[t]),
                pc(g.sum.recall[t]),
                pc(g.sum.precision[t])
            )
        };
        println!(
            "{:<34} {:>4} {:>7.0} {:>6.1} | {:>21} | {:>21} | {:>21} | {:>6.2} {:>6.1}",
            name,
            g.n,
            g.sum.chains as f64 / n,
            pc(g.sum.precision_all),
            sel(0),
            sel(1),
            sel(2),
            pc(g.sum.class_recall),
            pc(g.sum.ranking)
        );
    }
}

pub struct RelevanceArgs<'a> {
    pub corpus: &'a Path,
    pub filter: Option<&'a str>,
    pub graphics: bool,
    pub photos: bool,
    pub texture: bool,
}

fn sources(dir: &Path, acc: &mut Vec<PathBuf>) -> Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    entries.sort();
    for p in entries {
        if p.is_dir() {
            sources(&p, acc)?;
        } else {
            acc.push(p);
        }
    }
    Ok(())
}

fn family(path: &Path) -> String {
    let cat = path
        .parent()
        .and_then(Path::file_name)
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    match cat.as_str() {
        "logos" | "icons" | "flags" | "illustrations" | "synthetic" => cat,
        _ => "other graphics".into(),
    }
}

/// One graphics source: its clean rendering is the truth of every variant.
pub(crate) fn graphics_case(
    svg_path: &Path,
    svg_options: &usvg::Options,
    variant: Variant,
) -> Result<CaseStats> {
    let svg = fs::read_to_string(svg_path)?;
    let (w, h) = svg_size(&svg).context("root <svg> needs width and height")?;
    let reference = render_svg_with(&svg, w, h, svg_options)?;
    let truth = image_truth(&reference);
    let input = variant.apply(&reference)?;
    let s = session(&input)?;
    let tol = if variant == Variant::Half { TOLERANCE_HALF } else { TOLERANCE };
    Ok(measure(&truth, &chains(&s, (w, h)), tol))
}

pub fn run(args: &RelevanceArgs) -> Result<()> {
    let mut svg_options = usvg::Options::default();
    let fonts = args.corpus.join("fonts");
    if fonts.is_dir() {
        svg_options.fontdb_mut().load_fonts_dir(&fonts);
    }
    let mut all = Vec::new();
    sources(args.corpus, &mut all)?;
    let wanted = |p: &Path| args.filter.is_none_or(|f| p.to_string_lossy().contains(f));
    if args.graphics {
        let mut groups: BTreeMap<String, Group> = BTreeMap::new();
        let variants = [Variant::Clean, Variant::Jpeg35, Variant::Noise, Variant::Blur, Variant::Half];
        for path in all.iter().filter(|p| {
            p.extension().is_some_and(|e| e == "svg")
                && !p.to_string_lossy().contains("pixelart")
                && !p.to_string_lossy().contains("/fonts/")
                && wanted(p)
        }) {
            for v in variants {
                let s = graphics_case(path, &svg_options, v).with_context(|| path.display().to_string())?;
                if s.class_recall < 0.995 || std::env::var_os("RELEVANCE_CASES").is_some() {
                    eprintln!(
                        "  {} {}: class recall {:.2} %, {} chains, {:.0} per MP{}",
                        path.display(),
                        v.name(),
                        100.0 * s.class_recall,
                        s.chains,
                        s.per_mp,
                        if s.sparse { ", sparse" } else { "" }
                    );
                }
                groups.entry(format!("graphics {}", v.name())).or_default().add(&s);
                groups.entry(format!("{} {}", family(path), v.name())).or_default().add(&s);
            }
            eprintln!("{}", path.display());
        }
        print_groups("Graphics (truth: every edge of the clean rendering)", &groups);
    }
    if args.photos {
        photos(&all, &wanted)?;
    }
    if args.texture {
        let mut groups: BTreeMap<String, Group> = BTreeMap::new();
        for t in study_set() {
            let (planes, coverage) = subject_over_texture(&t);
            let truth = coverage_truth(&coverage);
            let clean = openvectorizer_core::synth::quantize(&planes);
            for v in [Variant::Clean, Variant::Jpeg35, Variant::Noise] {
                let input = v.apply(&clean)?;
                let s = session(&input)?;
                let st = measure(&truth, &chains(&s, (t.width, t.height)), TOLERANCE);
                groups.entry(format!("texture {}", v.name())).or_default().add(&st);
                groups.entry(format!("{} {}", texture_name(&t), v.name())).or_default().add(&st);
            }
        }
        print_groups("Subject over texture (truth: the subject's outlines)", &groups);
    }
    Ok(())
}

/// The photographs, against the chains of each clean photo.
fn photos(all: &[PathBuf], wanted: &dyn Fn(&Path) -> bool) -> Result<()> {
    let mut groups: BTreeMap<String, Group> = BTreeMap::new();
    for path in all.iter().filter(|p| {
        p.to_string_lossy().contains("/photos/")
            && p.extension().is_some_and(|e| e != "md" && e != "tsv")
            && wanted(p)
    }) {
        let reference = load_raster(path)?;
        let size = (reference.width(), reference.height());
        // Truth: the chains of the clean photo.
        let clean = session(&reference)?;
        let (edges, _, (w, _)) = clean.relevance_inputs();
        let k = f64::from(size.0) / f64::from(w);
        let p = &edges.points;
        let truth = Truth {
            width: size.0,
            height: size.1,
            items: (0..p.len())
                .map(|i| {
                    (
                        p.x[i] * k,
                        p.y[i] * k,
                        openvectorizer_core::relevance::cues::point_contrast(edges, i).min(TRUTH_CAP),
                    )
                })
                .collect(),
        };
        let clean_chains = chains(&clean, size);
        eprintln!(
            "  {}: {} chains, {:.0} per MP",
            path.display(),
            clean_chains.points.len(),
            clean_chains.per_mp
        );
        groups.entry("photos clean".into()).or_default().add(&measure(&truth, &clean_chains, TOLERANCE));
        drop((clean_chains, clean));
        for v in [Variant::Jpeg35, Variant::Noise, Variant::Half] {
            let input = v.apply(&reference)?;
            let s = session(&input)?;
            let tol = if v == Variant::Half { TOLERANCE_HALF } else { TOLERANCE };
            groups.entry(format!("photos {}", v.name())).or_default().add(&measure(
                &truth,
                &chains(&s, size),
                tol,
            ));
        }
        eprintln!("{}", path.display());
    }
    print_groups("Photos (truth: the chains of the clean photo)", &groups);
    Ok(())
}

fn texture_name(t: &Texture) -> String {
    let density = match t.density {
        d if d <= 0.0 => "no texture",
        d if d < 30.0 => "sparse texture",
        _ => "dense texture",
    };
    let bg = if t.background_blur > 0.0 { "blurred background" } else { "sharp" };
    format!("{density}, {bg}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every truth edge of three logos (one on a transparent background) lies outside the lowest
    /// class (research 13 §7 item 4).
    #[test]
    fn logos_keep_their_outlines_out_of_the_lowest_class() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/corpus/logos");
        let options = usvg::Options::default();
        for name in ["logo-nike.svg", "ford-logo-vector.svg", "ibm-logo.svg"] {
            let s = graphics_case(&root.join(name), &options, Variant::Clean).expect(name);
            assert!(s.class_recall >= 0.995, "{name}: {s:?}");
        }
    }
}
