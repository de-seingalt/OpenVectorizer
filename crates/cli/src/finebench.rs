//! `openvectorizer finedetail`: measurements of research 15 (fine detail and the clean-up,
//! docs/research/15-fine-detail.md). Per case of the benchmark: the thin structures (Steger ridges)
//! before the clean-up and what each clean-up strength leaves of them; per ridge chain, signals
//! measured before the clean-up and, where a ground truth exists, whether the chain is real; the
//! noise of the image away from its steps and at its clipped levels (the two-level noise model);
//! and a protection mask that keeps the significant ridges out of the clean-up.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use openvectorizer_core::analysis::{Analysis, analyze_classified, analyze_levels};
use openvectorizer_core::edges::{EdgeConfig, Edges, detect};
use openvectorizer_core::raster::resample::reduce;
use openvectorizer_core::{Options, RgbaImage, clean_up, clean_up_signature, vectorize};
use openvectorizer_eval::{evaluate, render_svg_with, usvg};
use serde::Serialize;

use crate::bench::{Variant, collect, load_raster, svg_size};

/// Oklab lightness of each pixel, composited over white.
pub(crate) fn lightness(img: &RgbaImage) -> Vec<f32> {
    let lin = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let mut table = [0.0f64; 256];
    for (i, t) in table.iter_mut().enumerate() {
        *t = lin(i as f64 / 255.0);
    }
    img.data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let a = f64::from(p[3]) / 255.0;
            let [r, g, b] = [0, 1, 2].map(|c| table[usize::from(p[c])] * a + (1.0 - a));
            let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
            let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
            let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;
            let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
            (0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s) as f32
        })
        .collect()
}

fn blur(p: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let r = (3.0 * sigma).ceil() as i64;
    let k: Vec<f32> = (-r..=r).map(|d| (-((d * d) as f32) / (2.0 * sigma * sigma)).exp()).collect();
    let sum: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|v| v / sum).collect();
    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (i, kv) in k.iter().enumerate() {
                let xx = (x as i64 + i as i64 - r).clamp(0, w as i64 - 1) as usize;
                acc += kv * p[y * w + xx];
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0;
            for (i, kv) in k.iter().enumerate() {
                let yy = (y as i64 + i as i64 - r).clamp(0, h as i64 - 1) as usize;
                acc += kv * tmp[yy * w + x];
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Per pixel, the largest |eigenvalue| of the Hessian of L at σ = 1 (line response), and the
/// coherence of the structure tensor (gradient at σ = 1, integration at σ = 2).
pub(crate) struct Maps {
    w: usize,
    h: usize,
    l: Vec<f32>,
    resp: Vec<f32>,
    coh: Vec<f32>,
    sorted: Vec<f32>,
}

impl Maps {
    fn new(img: &RgbaImage) -> Maps {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let l = lightness(img);
        let g = blur(&l, w, h, 1.0);
        let at =
            |x: i64, y: i64| g[(y.clamp(0, h as i64 - 1) as usize) * w + x.clamp(0, w as i64 - 1) as usize];
        let mut resp = vec![0.0f32; w * h];
        let (mut jxx, mut jyy, mut jxy) = (vec![0.0f32; w * h], vec![0.0f32; w * h], vec![0.0f32; w * h]);
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let c = at(x, y);
                let lxx = at(x + 1, y) - 2.0 * c + at(x - 1, y);
                let lyy = at(x, y + 1) - 2.0 * c + at(x, y - 1);
                let lxy = (at(x + 1, y + 1) - at(x - 1, y + 1) - at(x + 1, y - 1) + at(x - 1, y - 1)) / 4.0;
                let m = f32::midpoint(lxx, lyy);
                let d = (((lxx - lyy) / 2.0).powi(2) + lxy * lxy).sqrt();
                let i = y as usize * w + x as usize;
                resp[i] = (m + d).abs().max((m - d).abs());
                let gx = (at(x + 1, y) - at(x - 1, y)) / 2.0;
                let gy = (at(x, y + 1) - at(x, y - 1)) / 2.0;
                jxx[i] = gx * gx;
                jyy[i] = gy * gy;
                jxy[i] = gx * gy;
            }
        }
        let (jxx, jyy, jxy) = (blur(&jxx, w, h, 2.0), blur(&jyy, w, h, 2.0), blur(&jxy, w, h, 2.0));
        let coh = (0..w * h)
            .map(|i| {
                let tr = jxx[i] + jyy[i];
                let d = ((jxx[i] - jyy[i]).powi(2) + 4.0 * jxy[i] * jxy[i]).sqrt();
                if tr > 1e-12 { d / tr } else { 0.0 }
            })
            .collect();
        let mut sorted = resp.clone();
        sorted.sort_by(f32::total_cmp);
        Maps { w, h, l, resp, coh, sorted }
    }

    fn idx(&self, x: f64, y: f64) -> usize {
        let xi = (x.floor() as i64).clamp(0, self.w as i64 - 1) as usize;
        let yi = (y.floor() as i64).clamp(0, self.h as i64 - 1) as usize;
        yi * self.w + xi
    }

    /// Share of the pixels whose line response is at least `v`.
    fn tail(&self, v: f32) -> f64 {
        let below = self.sorted.partition_point(|&r| r < v);
        ((self.sorted.len() - below) as f64 / self.sorted.len() as f64).max(1.0 / self.sorted.len() as f64)
    }
}

/// Bilinear sample of a plane at SVG coordinates (pixel centers at +0.5).
fn sample(p: &[f32], w: usize, h: usize, x: f64, y: f64) -> f32 {
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = ((fx - x0) as f32, (fy - y0) as f32);
    let at = |xx: f64, yy: f64| {
        p[(yy as i64).clamp(0, h as i64 - 1) as usize * w + (xx as i64).clamp(0, w as i64 - 1) as usize]
    };
    let a = at(x0, y0) * (1.0 - tx) + at(x0 + 1.0, y0) * tx;
    let b = at(x0, y0 + 1.0) * (1.0 - tx) + at(x0 + 1.0, y0 + 1.0) * tx;
    a * (1.0 - ty) + b * ty
}

/// Line contrast across a ridge point: center minus the mean of the two sides at 2 px.
fn profile(l: &[f32], w: usize, h: usize, x: f64, y: f64, nx: f32, ny: f32) -> f32 {
    let (nx, ny) = (f64::from(nx) * 2.0, f64::from(ny) * 2.0);
    sample(l, w, h, x, y) - f32::midpoint(sample(l, w, h, x + nx, y + ny), sample(l, w, h, x - nx, y - ny))
}

/// Pixels within one pixel (3 × 3) of the ridge points `pts`.
fn near_mask(w: usize, h: usize, pts: impl Iterator<Item = (f64, f64)>, r: i64) -> Vec<bool> {
    let mut m = vec![false; w * h];
    for (x, y) in pts {
        let (xi, yi) = (x.floor() as i64, y.floor() as i64);
        for dy in -r..=r {
            for dx in -r..=r {
                let (xx, yy) = (xi + dx, yi + dy);
                if xx >= 0 && yy >= 0 && (xx as usize) < w && (yy as usize) < h {
                    m[yy as usize * w + xx as usize] = true;
                }
            }
        }
    }
    m
}

/// Signals of one ridge chain, measured before the clean-up.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ChainSignals {
    pub(crate) len: u32,
    pub(crate) closed: bool,
    pub(crate) contrast: f32,
    pub(crate) width: f32,
    pub(crate) coherence: f32,
    /// −log₁₀ NFA of the chain (research 13 §4.5 on the line response).
    pub(crate) nfa: f64,
    /// Mean |contrast| over the noise of L at mid gray, times √len.
    pub(crate) snr: f64,
    /// Share of the points found again on the image halved.
    pub(crate) persist: f32,
    /// Share of the points with a truth ridge within one pixel (`None`: no truth).
    pub(crate) truth: Option<f32>,
}

/// Noise of L at mid gray (Oklab L units), from the noise at mid gray in codes.
fn sigma_l(noise_codes: f64) -> f64 {
    // dL/dcode at mid gray: L = cbrt(lin), lin(0.5) = 0.214, d lin/d code = 0.0039 · 1.0.
    let lin = 0.214f64;
    let dl_dlin = 1.0 / (3.0 * lin.powf(2.0 / 3.0));
    noise_codes / 255.0 * 1.04 * dl_dlin * 0.99
}

/// The ridge chains of `edges` with their signals.
pub(crate) fn chain_signals(
    edges: &Edges,
    maps: &Maps,
    half: Option<&Edges>,
    noise_codes: f64,
    truth: Option<&[bool]>,
) -> Vec<ChainSignals> {
    let r = &edges.ridges;
    let n = r.chains.len().max(1) as f64;
    let half_mask = half.map(|e| {
        near_mask(maps.w, maps.h, (0..e.ridges.len()).map(|i| (e.ridges.x[i] * 2.0, e.ridges.y[i] * 2.0)), 2)
    });
    let sl = sigma_l(noise_codes).max(1e-4);
    r.chains
        .iter()
        .map(|&(start, len, closed)| {
            let ids: Vec<usize> = (start as usize..(start + len) as usize).collect();
            let mean =
                |f: &dyn Fn(usize) -> f32| ids.iter().map(|&i| f(i)).sum::<f32>() / ids.len().max(1) as f32;
            let contrast = mean(&|i| r.contrast[i].abs());
            let mut resp: Vec<f32> = ids.iter().map(|&i| maps.resp[maps.idx(r.x[i], r.y[i])]).collect();
            resp.sort_by(f32::total_cmp);
            let mu = resp[(resp.len() - 1) / 10];
            let nfa = -n.log10() - (f64::from(len) / 2.0) * maps.tail(mu).log10();
            let count =
                |m: &[bool]| ids.iter().filter(|&&i| m[maps.idx(r.x[i], r.y[i])]).count() as f32 / len as f32;
            ChainSignals {
                len,
                closed,
                contrast,
                width: mean(&|i| r.width[i]),
                coherence: mean(&|i| maps.coh[maps.idx(r.x[i], r.y[i])]),
                nfa,
                snr: f64::from(contrast) / sl * f64::from(len).sqrt(),
                persist: half_mask.as_ref().map_or(f32::NAN, |m| count(m)),
                truth: truth.map(count),
            }
        })
        .collect()
}

/// Which ridge chains the protection keeps out of the clean-up.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Rule {
    /// Every ridge chain.
    All,
    /// −log₁₀ NFA at least this.
    Nfa(f64),
    /// SNR·√len at least this and coherence at least this.
    Snr(f64, f32),
}

impl Rule {
    pub(crate) fn parse(s: &str) -> Result<Rule> {
        let parts: Vec<&str> = s.split(':').collect();
        Ok(match parts.as_slice() {
            ["all"] => Rule::All,
            ["nfa", k] => Rule::Nfa(k.parse()?),
            ["snr", k, c] => Rule::Snr(k.parse()?, c.parse()?),
            _ => bail!("protection rule: all | nfa:K | snr:K:C"),
        })
    }

    fn keeps(self, c: &ChainSignals) -> bool {
        match self {
            Rule::All => true,
            Rule::Nfa(k) => c.nfa >= k,
            Rule::Snr(k, coh) => c.snr >= k && c.coherence >= coh,
        }
    }
}

/// The protection mask of `input`: the pixels within `reach` of the points of the ridge chains
/// the rule keeps (measured on `input` with its own analysis, before any clean-up).
pub(crate) fn protection(
    input: &RgbaImage,
    analysis: &Analysis,
    rule: Rule,
    noise_codes: f64,
) -> (Vec<bool>, usize) {
    let (e, _) = detect(input, analysis, &EdgeConfig::default(), &mut || 0.0);
    let maps = Maps::new(input);
    let sig = chain_signals(&e, &maps, None, noise_codes, None);
    let r = &e.ridges;
    let mut pts = Vec::new();
    let mut kept = 0;
    for (c, &(start, len, _)) in sig.iter().zip(&r.chains) {
        if rule.keeps(c) {
            kept += 1;
            pts.extend((start as usize..(start + len) as usize).map(|i| (r.x[i], r.y[i])));
        }
    }
    (near_mask(maps.w, maps.h, pts.into_iter(), 1), kept)
}

/// Per pixel within one pixel of a kept ridge point, the unit tangent of the ridge (NaN
/// elsewhere): the direction of the oriented clean-up of [`protect_along`].
pub(crate) fn protection_tangents(
    input: &RgbaImage,
    analysis: &Analysis,
    rule: Rule,
    noise_codes: f64,
) -> Vec<[f32; 2]> {
    let (e, _) = detect(input, analysis, &EdgeConfig::default(), &mut || 0.0);
    let maps = Maps::new(input);
    let sig = chain_signals(&e, &maps, None, noise_codes, None);
    let r = &e.ridges;
    let (w, h) = (maps.w as i64, maps.h as i64);
    let mut t = vec![[f32::NAN; 2]; maps.w * maps.h];
    for (c, &(start, len, _)) in sig.iter().zip(&r.chains) {
        if !rule.keeps(c) {
            continue;
        }
        for i in start as usize..(start + len) as usize {
            let (xi, yi) = (r.x[i].floor() as i64, r.y[i].floor() as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (xx, yy) = (xi + dx, yi + dy);
                    if xx >= 0 && yy >= 0 && xx < w && yy < h {
                        t[(yy * w + xx) as usize] = [-r.ny[i], r.nx[i]];
                    }
                }
            }
        }
    }
    t
}

/// `cleaned`, with each pixel near a kept ridge replaced by the mean of the input along the
/// ridge's tangent (±2 px): the noise along the line is averaged, its profile across is kept.
pub(crate) fn protect_along(input: &RgbaImage, cleaned: &RgbaImage, tangents: &[[f32; 2]]) -> RgbaImage {
    let (w, h) = (input.width() as usize, input.height() as usize);
    let src = input.data();
    let mut data = cleaned.data().to_vec();
    let at = |x: f32, y: f32, c: usize| -> f32 {
        let (x0, y0) = (x.floor(), y.floor());
        let (tx, ty) = (x - x0, y - y0);
        let px = |xx: f32, yy: f32| {
            let (xx, yy) =
                ((xx as i64).clamp(0, w as i64 - 1) as usize, (yy as i64).clamp(0, h as i64 - 1) as usize);
            f32::from(src[(yy * w + xx) * 4 + c])
        };
        let a = px(x0, y0) * (1.0 - tx) + px(x0 + 1.0, y0) * tx;
        let b = px(x0, y0 + 1.0) * (1.0 - tx) + px(x0 + 1.0, y0 + 1.0) * tx;
        a * (1.0 - ty) + b * ty
    };
    for (i, t) in tangents.iter().enumerate() {
        if t[0].is_nan() {
            continue;
        }
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        for c in 0..3 {
            let sum: f32 = (-2..=2).map(|k| at(x + k as f32 * t[0], y + k as f32 * t[1], c)).sum();
            data[i * 4 + c] = (sum / 5.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    RgbaImage::new(cleaned.width(), cleaned.height(), data).expect("same size")
}

/// One part of Detail set by hand.
type SetPart = fn(&mut Options);

/// `cleaned` with the pixels of `mask` taken back from `input`.
pub(crate) fn protect(input: &RgbaImage, cleaned: &RgbaImage, mask: &[bool]) -> RgbaImage {
    let mut data = cleaned.data().to_vec();
    for (i, &m) in mask.iter().enumerate() {
        if m {
            data[i * 4..i * 4 + 4].copy_from_slice(&input.data()[i * 4..i * 4 + 4]);
        }
    }
    RgbaImage::new(cleaned.width(), cleaned.height(), data).expect("same size")
}

/// Noise of the luma away from strong steps (≥ 40 codes, dilated by 2 px), unclipped, by the
/// Immerkær MAD (codes); and the median standard deviation of the 8 × 8 tiles lying at a clipped
/// level (all ≤ 40 or all ≥ 215) without a strong step.
pub(crate) fn two_level_noise(img: &RgbaImage) -> (f64, f64, f64) {
    let (w, h) = (img.width() as usize, img.height() as usize);
    let y: Vec<i32> = img
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| (77 * i32::from(p[0]) + 150 * i32::from(p[1]) + 29 * i32::from(p[2])) >> 8)
        .collect();
    let mut step = vec![false; w * h];
    for yy in 0..h {
        for xx in 0..w {
            let i = yy * w + xx;
            if (xx + 1 < w && (y[i] - y[i + 1]).abs() >= 40) || (yy + 1 < h && (y[i] - y[i + w]).abs() >= 40)
            {
                step[i] = true;
            }
        }
    }
    let near = {
        let mut m = vec![false; w * h];
        for yy in 0..h {
            for xx in 0..w {
                if step[yy * w + xx] {
                    for dy in -2i64..=3 {
                        for dx in -2i64..=3 {
                            let (a, b) = (xx as i64 + dx, yy as i64 + dy);
                            if a >= 0 && b >= 0 && (a as usize) < w && (b as usize) < h {
                                m[b as usize * w + a as usize] = true;
                            }
                        }
                    }
                }
            }
        }
        m
    };
    let mut resp = Vec::new();
    let n_px = (w * h) as f64;
    for yy in 1..h.saturating_sub(1) {
        for xx in 1..w.saturating_sub(1) {
            let i = yy * w + xx;
            if near[i] {
                continue;
            }
            let mut clipped = false;
            let mut r = 0;
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let v = y[(yy as i64 + dy) as usize * w + (xx as i64 + dx) as usize];
                    clipped |= v <= 0 || v >= 255;
                    let k = [[1, -2, 1], [-2, 4, -2], [1, -2, 1]][(dy + 1) as usize][(dx + 1) as usize];
                    r += k * v;
                }
            }
            if !clipped {
                resp.push(r.unsigned_abs());
            }
        }
    }
    let far = if resp.len() < 64 {
        0.0
    } else {
        resp.sort_unstable();
        f64::from(resp[resp.len() / 2]) / (0.674_489_75 * 6.0)
    };
    let mut tiles = Vec::new();
    for ty in 0..h / 8 {
        for tx in 0..w / 8 {
            let (mut lo, mut hi, mut s, mut s2, mut st) = (255, 0, 0.0f64, 0.0f64, false);
            for yy in ty * 8..ty * 8 + 8 {
                for xx in tx * 8..tx * 8 + 8 {
                    let v = y[yy * w + xx];
                    lo = lo.min(v);
                    hi = hi.max(v);
                    s += f64::from(v);
                    s2 += f64::from(v * v);
                    st |= step[yy * w + xx];
                }
            }
            if !st && (hi <= 40 || lo >= 215) {
                let m = s / 64.0;
                tiles.push((s2 / 64.0 - m * m).max(0.0).sqrt());
            }
        }
    }
    let clip = if tiles.len() < 4 {
        0.0
    } else {
        tiles.sort_by(f64::total_cmp);
        tiles[tiles.len() / 2]
    };
    (far, clip, resp.len() as f64 / n_px)
}

/// Line contrast (Oklab L) under which a reference point counts as faint.
const FAINT: f32 = 0.05;

#[derive(Serialize)]
struct CleanRow {
    mode: String,
    strength: f32,
    /// Share of the reference ridge points with a ridge point within one pixel after.
    recall: f64,
    /// The same on the significant reference points (chains kept by the rule).
    recall_sig: f64,
    /// Median of |line contrast after| / |before| on the reference points (and significant ones).
    contrast_kept: f64,
    contrast_kept_sig: f64,
    /// The same on the faint reference points (line contrast under [`FAINT`]).
    recall_faint: f64,
    contrast_kept_faint: f64,
    ridge_points: usize,
    edge_points: usize,
    long_chains: usize,
    protected_px: f64,
    ms: f64,
}

#[derive(Serialize)]
struct VectorRow {
    mode: String,
    delta_e: f64,
    p95: f64,
    nodes: u32,
    bytes: u32,
    salient_lost: u32,
    salient_zones: u32,
    /// Share of the reference ridge points (ROI) with a ridge of the rendered SVG within 1 px,
    /// and the median line contrast kept by the SVG there.
    recall: f64,
    recall_sig: f64,
    contrast_kept: f64,
    contrast_kept_sig: f64,
}

#[derive(Serialize)]
struct Row {
    key: String,
    category: String,
    variant: &'static str,
    width: u32,
    height: u32,
    jpeg: bool,
    noise_mid: f64,
    strength_light: f32,
    strength_default: f32,
    strength_detailed: f32,
    far_noise: f64,
    clip_noise: f64,
    far_share: f64,
    ref_points: usize,
    ref_sig_points: usize,
    sig_chains: usize,
    chains: usize,
    clean: Vec<CleanRow>,
    vector: Vec<VectorRow>,
}

pub(crate) struct FineArgs<'a> {
    pub(crate) corpus: &'a Path,
    pub(crate) files: &'a [PathBuf],
    pub(crate) filter: Option<&'a str>,
    pub(crate) variants: &'a [Variant],
    pub(crate) out: &'a Path,
    pub(crate) chains_out: Option<&'a Path>,
    pub(crate) rule: Rule,
    pub(crate) roi: Option<[f64; 4]>,
    pub(crate) vectorize: bool,
    pub(crate) dump: Option<&'a Path>,
    pub(crate) strengths: &'a [f32],
}

fn save(path: &Path, img: &RgbaImage, roi: Option<[f64; 4]>, scale: u32) -> Result<()> {
    let [x0, y0, x1, y1] = roi.unwrap_or([0.0, 0.0, f64::from(img.width()), f64::from(img.height())]);
    let (x0, y0, x1, y1) =
        (x0 as u32, y0 as u32, (x1 as u32).min(img.width()), (y1 as u32).min(img.height()));
    let (cw, ch) = ((x1 - x0) * scale, (y1 - y0) * scale);
    let mut data = Vec::with_capacity((cw * ch * 4) as usize);
    for y in 0..ch {
        for x in 0..cw {
            let i = (((y0 + y / scale) * img.width() + x0 + x / scale) * 4) as usize;
            data.extend_from_slice(&img.data()[i..i + 4]);
        }
    }
    image::save_buffer(path, &data, cw, ch, image::ExtendedColorType::Rgba8)?;
    Ok(())
}

/// `finedetail`: one JSON line per case on `out`; the chain signals as CSV on `chains_out`.
// A measurement harness read top to bottom, one case at a time; splitting it would only move the
// shared per-case state into arguments.
#[allow(clippy::too_many_lines)]
pub(crate) fn run(a: &FineArgs) -> Result<()> {
    let mut cases: Vec<(String, String, bool, PathBuf)> = Vec::new();
    if a.files.is_empty() {
        let mut sources = Vec::new();
        collect(a.corpus, a.corpus, &mut sources)?;
        sources.retain(|s| a.filter.is_none_or(|f| s.name.contains(f)));
        sources.sort_by(|x, y| x.name.cmp(&y.name));
        cases.extend(sources.into_iter().map(|s| (s.name, s.category, s.ground_truth, s.path)));
    } else {
        for f in a.files {
            cases.push((f.display().to_string(), "file".into(), false, f.clone()));
        }
    }
    let mut svg_options = usvg::Options::default();
    let fonts = a.corpus.join("fonts");
    if fonts.is_dir() {
        svg_options.fontdb_mut().load_fonts_dir(&fonts);
    }
    let mut file = fs::File::create(a.out).with_context(|| format!("creating {}", a.out.display()))?;
    let mut chains_file = a.chains_out.map(fs::File::create).transpose()?;
    if let Some(f) = chains_file.as_mut() {
        writeln!(f, "key,category,variant,len,closed,contrast,width,coherence,nfa,snr,persist,truth")?;
    }
    if let Some(d) = a.dump {
        fs::create_dir_all(d)?;
    }
    for (name, category, gt, path) in &cases {
        let reference = if *gt {
            let svg = fs::read_to_string(path)?;
            let (w, h) = svg_size(&svg).context("root <svg> needs width and height")?;
            render_svg_with(&svg, w, h, &svg_options)?
        } else {
            load_raster(path)?
        };
        let degradable = *gt || category == "photos";
        let ref_edges = {
            let (ra, _) = analyze_levels(&reference, true, &mut || 0.0);
            detect(&reference, &ra, &EdgeConfig::default(), &mut || 0.0).0
        };
        for &variant in a.variants.iter().filter(|v| degradable || **v == Variant::Clean) {
            let key = format!("{name}@{}", variant.name());
            let input = variant.apply(&reference)?;
            let (w, h) = (input.width() as usize, input.height() as usize);
            let (analysis, _) = analyze_levels(&input, true, &mut || 0.0);
            let sig = clean_up_signature(&input, &Options::default());
            let strength_at = |d: f32| sig.strength(&Options { detail: d, ..Options::default() });
            let noise_mid = sig.noise_mid;
            let (far, clip, far_share) = two_level_noise(&input);
            let maps = Maps::new(&input);
            let (e0, _) = detect(&input, &analysis, &EdgeConfig::default(), &mut || 0.0);
            let half = {
                let hi = reduce(&input, (input.width() / 2).max(1), (input.height() / 2).max(1));
                let (ha, _) = analyze_levels(&hi, true, &mut || 0.0);
                detect(&hi, &ha, &EdgeConfig::default(), &mut || 0.0).0
            };
            // Truth: the ridges of the clean render, for a degraded variant of a ground truth (or
            // of a photo: its clean version's visible thin structures).
            let labeled = variant != Variant::Clean;
            let truth_mask = labeled.then(|| {
                let r = &ref_edges.ridges;
                near_mask(w, h, (0..r.len()).map(|i| (r.x[i], r.y[i])), 1)
            });
            let sigs = chain_signals(&e0, &maps, Some(&half), noise_mid, truth_mask.as_deref());
            if let Some(f) = chains_file.as_mut() {
                for c in &sigs {
                    writeln!(
                        f,
                        "{key},{category},{},{},{},{:.5},{:.3},{:.4},{:.3},{:.3},{:.3},{}",
                        variant.name(),
                        c.len,
                        u8::from(c.closed),
                        c.contrast,
                        c.width,
                        c.coherence,
                        c.nfa,
                        c.snr,
                        c.persist,
                        c.truth.map_or(String::new(), |t| format!("{t:.3}"))
                    )?;
                }
            }
            // Reference points: the truth ridges (labeled) or the input's own, in the ROI; with
            // their normal and line contrast on the input.
            let in_roi =
                |x: f64, y: f64| a.roi.is_none_or(|[x0, y0, x1, y1]| x >= x0 && x < x1 && y >= y0 && y < y1);
            let (rsrc, sig_of): (&Edges, Vec<bool>) = if labeled {
                (&ref_edges, vec![true; ref_edges.ridges.chains.len()])
            } else {
                (&e0, sigs.iter().map(|c| a.rule.keeps(c)).collect())
            };
            let mut refs: Vec<(f64, f64, f32, f32, f32, bool)> = Vec::new();
            for (ci, &(start, len, _)) in rsrc.ridges.chains.iter().enumerate() {
                for i in start as usize..(start + len) as usize {
                    let r = &rsrc.ridges;
                    if in_roi(r.x[i], r.y[i]) {
                        let c = profile(&maps.l, w, h, r.x[i], r.y[i], r.nx[i], r.ny[i]);
                        refs.push((r.x[i], r.y[i], r.nx[i], r.ny[i], c, sig_of[ci]));
                    }
                }
            }
            let (mask, kept) = protection(&input, &analysis, a.rule, noise_mid);
            let measure = |img: &RgbaImage, e: &Edges| -> (f64, f64, f64, f64, f64, f64) {
                let l = lightness(img);
                let m = near_mask(w, h, (0..e.ridges.len()).map(|i| (e.ridges.x[i], e.ridges.y[i])), 1);
                let (mut hit, mut n, mut hit_s, mut n_s) = (0usize, 0usize, 0usize, 0usize);
                let (mut ratios, mut ratios_s) = (Vec::new(), Vec::new());
                let (mut hit_f, mut n_f, mut ratios_f) = (0usize, 0usize, Vec::new());
                for &(x, y, nx, ny, c0, s) in &refs {
                    let i = maps.idx(x, y);
                    n += 1;
                    hit += usize::from(m[i]);
                    let ratio = if c0.abs() > 1e-4 {
                        f64::from(profile(&l, w, h, x, y, nx, ny) / c0)
                    } else {
                        f64::NAN
                    };
                    if c0.abs() < FAINT {
                        n_f += 1;
                        hit_f += usize::from(m[i]);
                        if ratio.is_finite() {
                            ratios_f.push(ratio);
                        }
                    }
                    if ratio.is_finite() {
                        ratios.push(ratio);
                    }
                    if s {
                        n_s += 1;
                        hit_s += usize::from(m[i]);
                        if ratio.is_finite() {
                            ratios_s.push(ratio);
                        }
                    }
                }
                let med = |v: &mut Vec<f64>| {
                    if v.is_empty() {
                        f64::NAN
                    } else {
                        v.sort_by(f64::total_cmp);
                        v[v.len() / 2]
                    }
                };
                (
                    hit as f64 / n.max(1) as f64,
                    hit_s as f64 / n_s.max(1) as f64,
                    med(&mut ratios),
                    med(&mut ratios_s),
                    hit_f as f64 / n_f.max(1) as f64,
                    med(&mut ratios_f),
                )
            };
            let mut clean = Vec::new();
            let mut modes: Vec<(String, f32, u8)> = Vec::new();
            for &s in a.strengths {
                modes.push((format!("s{s}"), s, 0));
                if s > 0.0 {
                    modes.push((format!("p{s}"), s, 1));
                    modes.push((format!("a{s}"), s, 2));
                }
            }
            let tangents = protection_tangents(&input, &analysis, a.rule, noise_mid);
            for (mode, s, prot) in modes {
                let t = Instant::now();
                let cleaned = if s > 0.0 { clean_up(&input, s) } else { None };
                let img = match (&cleaned, prot) {
                    (Some(c), 1) => protect(&input, c, &mask),
                    (Some(c), 2) => protect_along(&input, c, &tangents),
                    (Some(c), _) => c.clone(),
                    (None, _) => input.clone(),
                };
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let e = if s > 0.0 {
                    // The planes of the image read (cleaned, or protected), with the noise model
                    // of the image before the clean-up.
                    let (mut read, _) = analyze_classified(&img, analysis.info.clone(), true, &mut || 0.0);
                    read.noise = analysis.noise.clone();
                    detect(&img, &read, &EdgeConfig::default(), &mut || 0.0).0
                } else {
                    detect(&input, &analysis, &EdgeConfig::default(), &mut || 0.0).0
                };
                let (recall, recall_sig, ck, ck_s, recall_faint, ck_faint) = measure(&img, &e);
                if let Some(d) = a.dump {
                    let stem = key.replace(['/', '@'], "_");
                    save(&d.join(format!("{stem}-{mode}.png")), &img, a.roi, 4)?;
                }
                clean.push(CleanRow {
                    mode,
                    strength: s,
                    recall,
                    recall_sig,
                    contrast_kept: ck,
                    contrast_kept_sig: ck_s,
                    recall_faint,
                    contrast_kept_faint: ck_faint,
                    ridge_points: e.ridges.len(),
                    edge_points: e.points.len(),
                    long_chains: e.chains.iter().filter(|c| c.len >= 8).count(),
                    protected_px: if prot > 0 {
                        mask.iter().filter(|&&m| m).count() as f64 / (w * h) as f64
                    } else {
                        0.0
                    },
                    ms,
                });
            }
            let mut vector = Vec::new();
            if a.vectorize {
                let base = Options::default();
                let mut runs: Vec<(String, RgbaImage, Options)> = vec![
                    ("engine".into(), input.clone(), base.clone()),
                    ("engine-light".into(), input.clone(), Options { detail: 0.2, ..base.clone() }),
                    ("engine-detailed".into(), input.clone(), Options { detail: 0.9, ..base.clone() }),
                    ("uncleaned".into(), input.clone(), {
                        let mut o = base.clone();
                        o.preprocessing.clean_strength = Some(0.0);
                        o
                    }),
                ];
                for (label, detail, strength) in
                    [("light-clean0.7", 0.2f32, 0.7f32), ("default-clean1.0", 0.6, 1.0)]
                {
                    let mut o = Options { detail, ..base.clone() };
                    o.preprocessing.clean_strength = Some(if sig.base().0 > 0.0 { strength } else { 0.0 });
                    runs.push((label.into(), input.clone(), o));
                }
                // Light Detail with one of its parts set back to the default's (research 15 §1).
                let light = Options { detail: 0.2, ..base.clone() };
                let parts: [(&str, SetPart); 7] = [
                    ("light+clean0.7", |o| o.preprocessing.clean_strength = Some(0.7)),
                    ("light+denoise0.7", |o| o.denoise = Some(0.7)),
                    ("light+scale0.3", |o| o.scale = Some(0.3)),
                    ("light+minarea4.5", |o| o.min_area_px = Some(4.5)),
                    ("light+k0", |o| o.experimental.detail_k0 = Some(0.2)),
                    ("light+merge", |o| o.experimental.detail_merge = Some(1.25)),
                    ("light+tolerance", |o| o.experimental.detail_tolerance = Some(0.4)),
                ];
                for (label, set) in parts {
                    let mut o = light.clone();
                    set(&mut o);
                    if label == "light+clean0.7" && sig.base().0 == 0.0 {
                        continue;
                    }
                    runs.push((label.into(), input.clone(), o));
                }
                for (label, detail) in [("protected", 0.6f32), ("protected-light", 0.2)] {
                    let s = sig.strength(&Options { detail, ..base.clone() });
                    if let Some(c) = clean_up(&input, s) {
                        let mut o = Options { detail, ..base.clone() };
                        o.preprocessing.clean_strength = Some(0.0);
                        o.preprocessing.jpeg = Some(sig.jpeg);
                        let after = crate::chainbench::signals_noise(&c);
                        o.preprocessing.noise_scale =
                            Some(((noise_mid / after.max(1e-9)) as f32).clamp(0.25, 4.0));
                        runs.push((label.into(), protect(&input, &c, &mask), o));
                    }
                }
                for (mode, img, o) in runs {
                    let out = vectorize(&img, &o)?;
                    let m = evaluate(&reference, &out.svg)?;
                    let render = render_svg_with(&out.svg, input.width(), input.height(), &svg_options)?;
                    let (ra, _) = analyze_levels(&render, true, &mut || 0.0);
                    let (re, _) = detect(&render, &ra, &EdgeConfig::default(), &mut || 0.0);
                    let (recall, recall_sig, ck, ck_s, _, _) = measure(&render, &re);
                    if let Some(d) = a.dump {
                        let stem = key.replace(['/', '@'], "_");
                        save(&d.join(format!("{stem}-svg-{mode}.png")), &render, a.roi, 4)?;
                    }
                    vector.push(VectorRow {
                        mode,
                        delta_e: m.delta_e_mean,
                        p95: m.delta_e_p95,
                        nodes: m.nodes,
                        bytes: m.bytes,
                        salient_lost: m.salient_lost,
                        salient_zones: m.salient_zones,
                        recall,
                        recall_sig,
                        contrast_kept: ck,
                        contrast_kept_sig: ck_s,
                    });
                }
            }
            let row = Row {
                key: key.clone(),
                category: category.clone(),
                variant: variant.name(),
                width: input.width(),
                height: input.height(),
                jpeg: sig.jpeg,
                noise_mid,
                strength_light: strength_at(0.2),
                strength_default: strength_at(0.6),
                strength_detailed: strength_at(0.9),
                far_noise: far,
                clip_noise: clip,
                far_share,
                ref_points: refs.len(),
                ref_sig_points: refs.iter().filter(|r| r.5).count(),
                sig_chains: kept,
                chains: sigs.len(),
                clean,
                vector,
            };
            writeln!(file, "{}", serde_json::to_string(&row)?)?;
            eprintln!("{key}");
        }
    }
    Ok(())
}
