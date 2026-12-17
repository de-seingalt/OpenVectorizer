//! Contour quality (docs/research/16-contour-quality.md, prototype): what mean ΔE cannot see.
//!
//! A staircase outline and a smooth one differ by a few tenths of a pixel of area, so the color
//! error barely tells them apart, while the eye reads one as jagged and the other as clean. These
//! measures compare the **shape of the boundaries** instead, on renders supersampled `scale` times
//! (an outline's steps, notches and corners are sub-pixel at the source's resolution):
//!
//! - **boundaries** of a render: the color edges of the supersampled image (Di Zenzo gradient of
//!   Oklab ×100 after a Gaussian of one supersampled pixel, non-maximum suppressed, at least a
//!   step of [`EDGE_CONTRAST`]);
//! - **against a truth** (graphics with a ground-truth SVG): the distance between the output's and
//!   the truth's boundaries (symmetric chamfer, p95, the share of each farther than one source
//!   pixel: missed and spurious boundaries, and the spurious pieces counted), the **normal error**
//!   (angle between each output boundary pixel's normal and the nearest truth boundary's: a
//!   staircase on a slanted edge alternates 0° and 90° against a constant truth), the **corners**
//!   of the geometry (recall, position, angle, spurious corners per 100 source pixels of
//!   boundary), and the **flat colors** of the truth that the output keeps (a color whose area
//!   vanishes or turns into another is lost);
//! - **without a truth** (photographs): the angle between each output boundary pixel's normal and
//!   the orientation of the reference raster's own edge there (structure tensor at the source's
//!   resolution, where it is coherent): steps the image's sub-pixel edges do not support.
//!
//! Prototype, for measurement only: nothing in the engine reads it.

use std::collections::HashMap;

use openvectorizer_core::RgbaImage;
use resvg::tiny_skia;
use serde::{Deserialize, Serialize};

use crate::{Error, oklab, over_white, render_svg_with, usvg};

/// \[budget] Largest supersampled render (pixels): the scale is the largest integer that keeps
/// the render under it, at most [`MAX_SCALE`].
pub const MAX_HIRES_PIXELS: f64 = 4.0e6;
/// \[budget] Largest supersampling factor: 8 makes a source pixel's step 8 render pixels wide.
pub const MAX_SCALE: u32 = 8;
/// \[numeric] Gaussian of the boundary detection, in supersampled pixels: the antialiasing of the
/// render is one pixel wide, well under a source pixel's step at scales ≥ 2.
const EDGE_SIGMA: f64 = 1.0;
/// \[perception] Smallest color step (Oklab ×100, two JNDs) whose boundary is measured.
pub const EDGE_CONTRAST: f64 = 4.0;
/// \[definition] Distance (source pixels) beyond which a boundary has no counterpart: missed
/// (truth) or spurious (output).
const MATCH: f64 = 1.0;
/// \[definition] Distances are truncated here (source pixels) in the chamfer mean: a lost or
/// spurious boundary counts once, as [`TruthTerms::missed`] and [`TruthTerms::spurious`] say,
/// not by how far the nearest other boundary happens to be.
const TRUNCATE: f64 = 3.0;
/// \[taste] A matched output boundary pixel is notched when its normal is this far (degrees)
/// from the truth's (or the reference's).
const NOTCH_DEG: f64 = 20.0;
/// \[numeric] Arc-length step of the resampled geometry (source pixels).
const STEP: f64 = 0.1;
/// \[taste] Chord length (source pixels) on either side of a point for its turning angle: half a
/// pixel, so that each step of a one-pixel staircase is its own pair of corners (with chords as
/// long as the steps, the turning is a constant 90° plateau with no maximum).
const CHORD: f64 = 0.5;
/// \[taste] A corner turns by at least this much (degrees) over two chords; a fillet of radius 4
/// px turns about 7°.
const CORNER_DEG: f64 = 45.0;
/// \[taste] A kink turns by at least this much (degrees) and less than a corner: the joint of two
/// facets where the truth is a smooth curve (a polygonized arc).
const KINK_DEG: f64 = 12.0;
/// \[definition] A truth corner is found when an output corner lies within this distance
/// (source pixels).
const CORNER_MATCH: f64 = 1.5;
/// \[definition] A corner of the geometry is visible when a boundary of its own render lies
/// within this distance (source pixels).
const CORNER_VISIBLE: f64 = 0.5;
/// \[perception] Two truth colors closer than this (Oklab ×100) are one color.
const COLOR_MERGE: f64 = 4.0;
/// \[definition] A truth color is flat when its most frequent exact value covers this share of
/// its pixels (gradients spread over many values).
const FLAT_SHARE: f64 = 0.8;
/// \[taste] Smallest flat color measured (source pixels² of interior).
const COLOR_MIN_AREA: f64 = 3.0;
/// \[perception] Tolerance of a kept color: half the distance to the nearest other truth color,
/// clamped to these (Oklab ×100).
const COLOR_TOL: (f64, f64) = (2.0, 10.0);
/// \[taste] A truth color is lost when the output keeps less than this share of its area.
const COLOR_LOST: f64 = 0.5;
/// \[perception] Reference orientation for the truth-free measure: Gaussian of the gradient and of
/// the tensor (source pixels), smallest edge strength and coherence.
const REF_SIGMA: f64 = 1.0;
const REF_RHO: f64 = 1.0;
const REF_STRENGTH: f64 = 1.0;
const REF_COHERENCE: f64 = 0.6;

/// The measures against a truth.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TruthTerms {
    /// Symmetric chamfer distance between the boundaries, truncated at [`TRUNCATE`] (source
    /// pixels).
    pub edge_mean: f64,
    /// The larger of the two directed 95th percentiles (source pixels).
    pub edge_p95: f64,
    /// Share of the truth's boundary length with no output boundary within [`MATCH`].
    pub missed: f64,
    /// Share of the output's boundary length with no truth boundary within [`MATCH`].
    pub spurious: f64,
    /// Connected pieces of spurious boundary at least one source pixel long.
    pub spurious_pieces: u32,
    /// Mean angle (degrees) between the matched output boundary normals and the truth's.
    pub normal_err: f64,
    /// Share of the matched output boundary whose normal is off by more than [`NOTCH_DEG`].
    pub notched: f64,
    /// Visible corners of the truth geometry.
    pub corners: u32,
    /// Share of them with an output corner within [`CORNER_MATCH`].
    pub corner_recall: f64,
    /// Mean distance (source pixels) and turning-angle difference (degrees) of the matched ones.
    pub corner_pos_err: f64,
    pub corner_angle_err: f64,
    /// Unmatched visible output corners per 100 source pixels of output boundary.
    pub spurious_corners: f64,
    /// Unmatched visible output kinks (turning [`KINK_DEG`]..[`CORNER_DEG`], no truth corner or
    /// kink within [`CORNER_MATCH`]) per 100 source pixels of output boundary.
    pub spurious_kinks: f64,
    /// RMS turning (degrees, chords of [`CHORD`]) of the visible output geometry away from
    /// corners, minus the truth's: the wiggle of the outlines.
    pub bend_excess: f64,
    /// Flat colors of the truth measured, how many the output lost, and the mean share of their
    /// area lost (each color counts alike, a small fin as much as the background).
    pub colors: u32,
    pub colors_lost: u32,
    pub color_loss: f64,
}

/// The measures without a truth.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct FreeTerms {
    /// Mean angle (degrees) between output boundary normals and the reference raster's coherent
    /// edge orientation, and the share above [`NOTCH_DEG`].
    pub jag_ref: f64,
    pub jag_ref_notched: f64,
    /// Share of the output boundary that the reference orientation could judge.
    pub jag_ref_cover: f64,
    /// Visible corners and kinks of the output geometry per 100 source pixels of its boundary.
    pub corners_per_100: f64,
    pub kinks_per_100: f64,
    /// RMS turning (degrees) of the visible output geometry away from corners.
    pub bend: f64,
    /// Output boundary length (source pixels).
    pub boundary: f64,
}

/// Contour quality of one output.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ContourMetrics {
    pub scale: u32,
    pub truth: Option<TruthTerms>,
    pub free: FreeTerms,
}

/// The supersampling factor for a source of `width` × `height`.
pub fn scale_for(width: u32, height: u32) -> u32 {
    let k = (MAX_HIRES_PIXELS / (f64::from(width) * f64::from(height))).sqrt().floor();
    (k as u32).clamp(1, MAX_SCALE)
}

/// Everything measured on one render.
#[derive(Debug)]
struct Side {
    w: usize,
    h: usize,
    edges: Edges,
    dist: Vec<f32>,
    nearest: Vec<u32>,
    /// Visible corners and kinks of the geometry (source pixels; x, y, turning in degrees).
    corners: Vec<[f64; 3]>,
    kinks: Vec<[f64; 3]>,
    /// RMS turning of the visible samples under [`CORNER_DEG`].
    bend: f64,
    img: RgbaImage,
}

/// Measure `output` (an SVG) against `reference` (the raster the eval compares with) and, when
/// given, the ground-truth SVG. `options` parses the truth (its fonts).
///
/// # Errors
/// Fails if an SVG cannot be parsed.
pub fn measure(
    reference: &RgbaImage,
    truth: Option<&str>,
    output: &str,
    options: &usvg::Options,
) -> Result<ContourMetrics, Error> {
    let (w, h) = (reference.width(), reference.height());
    let k = scale_for(w, h);
    let out = side(output, w, h, k, &usvg::Options::default())?;
    let free = free_terms(reference, &out, k);
    let truth = match truth {
        Some(svg) => {
            let t = side(svg, w, h, k, options)?;
            Some(truth_terms(&t, &out, k))
        }
        None => None,
    };
    Ok(ContourMetrics { scale: k, truth, free })
}

fn side(svg: &str, w: u32, h: u32, k: u32, options: &usvg::Options) -> Result<Side, Error> {
    let img = render_svg_with(svg, w * k, h * k, options)?;
    let (ww, hh) = ((w * k) as usize, (h * k) as usize);
    let edges = edges(&lab(&img), ww, hh, EDGE_SIGMA, EDGE_CONTRAST * gaussian_peak(EDGE_SIGMA));
    let (dist, nearest) = distance_transform(&edges.mask, ww, hh);
    let kf = f64::from(k);
    let visible = |c: &[f64; 3]| {
        let (x, y) = ((c[0] * kf) as usize, (c[1] * kf) as usize);
        x < ww && y < hh && f64::from(dist[y * ww + x]) <= CORNER_VISIBLE * kf
    };
    let (samples, maxima) = geometry(svg, w, h, options)?;
    let (mut corners, mut kinks) = (Vec::new(), Vec::new());
    for c in maxima.into_iter().filter(|c| visible(c)) {
        if c[2] >= CORNER_DEG { corners.push(c) } else { kinks.push(c) }
    }
    let (mut sq, mut n) = (0.0, 0usize);
    for c in samples.iter().filter(|c| c[2] < CORNER_DEG && visible(c)) {
        sq += c[2] * c[2];
        n += 1;
    }
    let bend = if n > 0 { (sq / n as f64).sqrt() } else { 0.0 };
    Ok(Side { w: ww, h: hh, edges, dist, nearest, corners, kinks, bend, img })
}

/// Peak of the derivative of a unit step blurred by a Gaussian of `sigma`.
fn gaussian_peak(sigma: f64) -> f64 {
    1.0 / (sigma * (2.0 * std::f64::consts::PI).sqrt())
}

fn lab(img: &RgbaImage) -> Vec<[f32; 3]> {
    img.data().as_chunks::<4>().0.iter().map(|p| oklab(over_white(p)).map(|v| (v * 100.0) as f32)).collect()
}

/// Boundary pixels with their normal orientation (radians, modulo π).
#[derive(Debug)]
struct Edges {
    mask: Vec<bool>,
    theta: Vec<f32>,
    count: usize,
}

fn gauss_kernel(sigma: f64) -> Vec<f32> {
    let r = (3.0 * sigma).ceil() as i64;
    let k: Vec<f64> = (-r..=r).map(|i| (-(i * i) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let s: f64 = k.iter().sum();
    k.iter().map(|v| (v / s) as f32).collect()
}

/// Separable Gaussian of `n`-channel pixels, edges clamped.
fn blur<const N: usize>(px: &[[f32; N]], w: usize, h: usize, sigma: f64) -> Vec<[f32; N]> {
    let k = gauss_kernel(sigma);
    let r = (k.len() / 2) as i64;
    let mut tmp = vec![[0f32; N]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; N];
            for (j, kv) in k.iter().enumerate() {
                let xx = (x as i64 + j as i64 - r).clamp(0, w as i64 - 1) as usize;
                let p = px[y * w + xx];
                for c in 0..N {
                    acc[c] += kv * p[c];
                }
            }
            tmp[y * w + x] = acc;
        }
    }
    let mut out = vec![[0f32; N]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; N];
            for (j, kv) in k.iter().enumerate() {
                let yy = (y as i64 + j as i64 - r).clamp(0, h as i64 - 1) as usize;
                let p = tmp[yy * w + x];
                for c in 0..N {
                    acc[c] += kv * p[c];
                }
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Di Zenzo structure tensor (jxx, jxy, jyy) of a smoothed color image, central differences.
fn tensor(s: &[[f32; 3]], w: usize, h: usize) -> Vec<[f32; 3]> {
    let mut t = vec![[0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let (xl, xr) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let (yu, yd) = (y.saturating_sub(1), (y + 1).min(h - 1));
            let mut j = [0f32; 3];
            for c in 0..3 {
                let gx = (s[y * w + xr][c] - s[y * w + xl][c]) * 0.5;
                let gy = (s[yd * w + x][c] - s[yu * w + x][c]) * 0.5;
                j[0] += gx * gx;
                j[1] += gx * gy;
                j[2] += gy * gy;
            }
            t[y * w + x] = j;
        }
    }
    t
}

/// Largest eigenvalue, smallest, and the orientation of the first eigenvector (the normal).
fn eigen(j: [f32; 3]) -> (f64, f64, f64) {
    let [a, b, c] = j.map(f64::from);
    let m = f64::midpoint(a, c);
    let d = (((a - c) * 0.5).powi(2) + b * b).sqrt();
    (m + d, m - d, 0.5 * (2.0 * b).atan2(a - c))
}

fn edges(lab: &[[f32; 3]], w: usize, h: usize, sigma: f64, threshold: f64) -> Edges {
    let t = tensor(&blur(lab, w, h, sigma), w, h);
    let mag: Vec<f32> = t.iter().map(|j| eigen(*j).0.sqrt() as f32).collect();
    let sample = |x: f64, y: f64| -> f32 {
        let (x, y) = (x.clamp(0.0, (w - 1) as f64), y.clamp(0.0, (h - 1) as f64));
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
        let top = mag[y0 * w + x0] * (1.0 - fx) + mag[y0 * w + x1] * fx;
        let bottom = mag[y1 * w + x0] * (1.0 - fx) + mag[y1 * w + x1] * fx;
        top * (1.0 - fy) + bottom * fy
    };
    let mut mask = vec![false; w * h];
    let mut theta = vec![0f32; w * h];
    let mut count = 0;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if f64::from(mag[i]) < threshold {
                continue;
            }
            let th = eigen(t[i]).2;
            let (dx, dy) = (th.cos(), th.sin());
            let (before, after) =
                (sample(x as f64 - dx, y as f64 - dy), sample(x as f64 + dx, y as f64 + dy));
            if mag[i] >= before && mag[i] > after {
                mask[i] = true;
                theta[i] = th.rem_euclid(std::f64::consts::PI) as f32;
                count += 1;
            }
        }
    }
    Edges { mask, theta, count }
}

/// Exact Euclidean distance transform (Felzenszwalb and Huttenlocher 2012) of `mask`, with the
/// index of the nearest set pixel; distances in pixels (a huge value without any set pixel).
fn distance_transform(mask: &[bool], w: usize, h: usize) -> (Vec<f32>, Vec<u32>) {
    const FAR: f64 = 1e12;
    let n = w.max(h);
    let (mut f, mut d, mut arg) = (vec![0f64; n], vec![0f64; n], vec![0usize; n]);
    let (mut v, mut z) = (vec![0usize; n], vec![0f64; n + 1]);
    // Columns: squared vertical distance and the row of the nearest set pixel.
    let mut col_d = vec![0f64; w * h];
    let mut col_row = vec![0u32; w * h];
    for x in 0..w {
        for y in 0..h {
            f[y] = if mask[y * w + x] { 0.0 } else { FAR };
        }
        dt1d(&f[..h], &mut d, &mut arg, &mut v, &mut z);
        for y in 0..h {
            col_d[y * w + x] = d[y];
            col_row[y * w + x] = arg[y] as u32;
        }
    }
    let mut dist = vec![0f32; w * h];
    let mut nearest = vec![0u32; w * h];
    for y in 0..h {
        f[..w].copy_from_slice(&col_d[y * w..(y + 1) * w]);
        dt1d(&f[..w], &mut d, &mut arg, &mut v, &mut z);
        for x in 0..w {
            dist[y * w + x] = d[x].sqrt() as f32;
            let xx = arg[x];
            nearest[y * w + x] = col_row[y * w + xx] * w as u32 + xx as u32;
        }
    }
    (dist, nearest)
}

fn dt1d(f: &[f64], d: &mut [f64], arg: &mut [usize], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    let sq = |q: usize| (q * q) as f64;
    for q in 1..n {
        loop {
            let p = v[k];
            let s = ((f[q] + sq(q)) - (f[p] + sq(p))) / (2.0 * (q as f64 - p as f64));
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                // k == 0: replace the first parabola.
                v[0] = q;
                z[0] = f64::NEG_INFINITY;
                z[1] = f64::INFINITY;
                break;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f64::INFINITY;
            break;
        }
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k];
        d[q] = (q as f64 - p as f64).powi(2) + f[p];
        arg[q] = p;
    }
}

/// Angle between two orientations modulo π, in degrees (0..90).
fn angle_between(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(std::f64::consts::PI);
    d.min(std::f64::consts::PI - d).to_degrees()
}

fn percentile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() as f64 * q) as usize).min(v.len() - 1)]
}

fn truth_terms(t: &Side, o: &Side, k: u32) -> TruthTerms {
    let kf = f64::from(k);
    let (w, h) = (t.w, t.h);
    let mut tt = TruthTerms::default();
    // Output → truth.
    let mut d_ot = Vec::with_capacity(o.edges.count);
    let (mut matched, mut angle_sum, mut notched) = (0usize, 0.0, 0usize);
    let mut spurious_mask = vec![false; w * h];
    for i in 0..w * h {
        if !o.edges.mask[i] {
            continue;
        }
        let d = f64::from(t.dist[i]) / kf;
        d_ot.push(d.min(1e3));
        if d <= MATCH {
            let a =
                angle_between(f64::from(o.edges.theta[i]), f64::from(t.edges.theta[t.nearest[i] as usize]));
            matched += 1;
            angle_sum += a;
            if a > NOTCH_DEG {
                notched += 1;
            }
        } else {
            spurious_mask[i] = true;
        }
    }
    // Truth → output.
    let mut d_to = Vec::with_capacity(t.edges.count);
    for i in 0..w * h {
        if t.edges.mask[i] {
            d_to.push((f64::from(o.dist[i]) / kf).min(1e3));
        }
    }
    let mean = |v: &[f64]| {
        if v.is_empty() { 0.0 } else { v.iter().map(|d| d.min(TRUNCATE)).sum::<f64>() / v.len() as f64 }
    };
    tt.edge_mean = f64::midpoint(mean(&d_ot), mean(&d_to));
    tt.missed = d_to.iter().filter(|&&d| d > MATCH).count() as f64 / d_to.len().max(1) as f64;
    tt.spurious = d_ot.iter().filter(|&&d| d > MATCH).count() as f64 / d_ot.len().max(1) as f64;
    tt.edge_p95 = percentile(&mut d_ot, 0.95).max(percentile(&mut d_to, 0.95));
    tt.normal_err = if matched > 0 { angle_sum / matched as f64 } else { 0.0 };
    tt.notched = notched as f64 / matched.max(1) as f64;
    tt.spurious_pieces = pieces(&spurious_mask, w, h, k as usize);
    // Corners.
    let (found, pos, ang, unmatched_out) = match_corners(&t.corners, &o.corners);
    tt.corners = t.corners.len() as u32;
    tt.corner_recall = if t.corners.is_empty() { 1.0 } else { found as f64 / t.corners.len() as f64 };
    tt.corner_pos_err = pos;
    tt.corner_angle_err = ang;
    let out_len = o.edges.count as f64 / kf;
    tt.spurious_corners = if out_len > 0.0 { 100.0 * unmatched_out as f64 / out_len } else { 0.0 };
    let truth_maxima: Vec<[f64; 3]> = t.corners.iter().chain(&t.kinks).copied().collect();
    let (_, _, _, unmatched_kinks) = match_corners(&truth_maxima, &o.kinks);
    tt.spurious_kinks = if out_len > 0.0 { 100.0 * unmatched_kinks as f64 / out_len } else { 0.0 };
    tt.bend_excess = o.bend - t.bend;
    // Flat colors.
    (tt.colors, tt.colors_lost, tt.color_loss) = color_terms(&t.img, &o.img, &t.dist, kf);
    tt
}

/// 8-connected pieces of `mask` with at least `min` pixels.
fn pieces(mask: &[bool], w: usize, h: usize, min: usize) -> u32 {
    let mut seen = vec![false; w * h];
    let mut stack = Vec::new();
    let mut count = 0;
    for s in 0..w * h {
        if !mask[s] || seen[s] {
            continue;
        }
        seen[s] = true;
        stack.push(s);
        let mut size = 0;
        while let Some(i) = stack.pop() {
            size += 1;
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if mask[j] && !seen[j] {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        if size >= min {
            count += 1;
        }
    }
    count
}

/// Greedy matching, closest pairs first: (truth corners found, mean distance, mean angle
/// difference, output corners unmatched).
fn match_corners(truth: &[[f64; 3]], out: &[[f64; 3]]) -> (usize, f64, f64, usize) {
    let cell = CORNER_MATCH;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (j, c) in out.iter().enumerate() {
        grid.entry(((c[0] / cell).floor() as i64, (c[1] / cell).floor() as i64)).or_default().push(j);
    }
    let mut pairs = Vec::new();
    for (i, t) in truth.iter().enumerate() {
        let (cx, cy) = ((t[0] / cell).floor() as i64, (t[1] / cell).floor() as i64);
        for gy in cy - 1..=cy + 1 {
            for gx in cx - 1..=cx + 1 {
                for &j in grid.get(&(gx, gy)).map_or(&[][..], Vec::as_slice) {
                    let d = (t[0] - out[j][0]).hypot(t[1] - out[j][1]);
                    if d <= CORNER_MATCH {
                        pairs.push((d, i, j));
                    }
                }
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut used_t, mut used_o) = (vec![false; truth.len()], vec![false; out.len()]);
    let (mut n, mut pos, mut ang) = (0usize, 0.0, 0.0);
    for (d, i, j) in pairs {
        if used_t[i] || used_o[j] {
            continue;
        }
        used_t[i] = true;
        used_o[j] = true;
        n += 1;
        pos += d;
        ang += (truth[i][2] - out[j][2]).abs();
    }
    let nf = n.max(1) as f64;
    (n, pos / nf, ang / nf, out.len() - n)
}

/// A greedy cluster of truth colors: its seed's Oklab, the seed's pixels and all of them.
struct Cluster {
    lab: [f64; 3],
    seed: usize,
    total: usize,
}

/// Flat colors of the truth and what the output keeps of them: (measured, lost, mean loss).
fn color_terms(truth: &RgbaImage, out: &RgbaImage, truth_dist: &[f32], k: f64) -> (u32, u32, f64) {
    let tp = truth.data().as_chunks::<4>().0;
    // Interior pixels: at least a source pixel from any truth boundary.
    let mut counts: HashMap<[u8; 4], usize> = HashMap::new();
    for (i, p) in tp.iter().enumerate() {
        if f64::from(truth_dist[i]) > k {
            *counts.entry(*p).or_default() += 1;
        }
    }
    let mut exact: Vec<([u8; 4], usize)> = counts.into_iter().collect();
    exact.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    // Greedy clusters in Oklab, seeded by the most frequent values; a bin grid finds neighbors.
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut bins: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let bin = |l: [f64; 3]| l.map(|v| (v / COLOR_MERGE).floor() as i64);
    let mut of_exact: HashMap<[u8; 4], usize> = HashMap::new();
    for (c, n) in &exact {
        let l = oklab(over_white(c)).map(|v| v * 100.0);
        let b = bin(l);
        let mut best: Option<(f64, usize)> = None;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    for &ci in bins.get(&[b[0] + dx, b[1] + dy, b[2] + dz]).map_or(&[][..], Vec::as_slice) {
                        let d = dist3(clusters[ci].lab, l);
                        if d < COLOR_MERGE && best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, ci));
                        }
                    }
                }
            }
        }
        let ci = if let Some((_, ci)) = best {
            clusters[ci].total += n;
            ci
        } else {
            clusters.push(Cluster { lab: l, seed: *n, total: *n });
            bins.entry(b).or_default().push(clusters.len() - 1);
            clusters.len() - 1
        };
        of_exact.insert(*c, ci);
    }
    let min_area = COLOR_MIN_AREA * k * k;
    let flat: Vec<usize> = (0..clusters.len())
        .filter(|&c| {
            clusters[c].total as f64 >= min_area
                && clusters[c].seed as f64 >= FLAT_SHARE * clusters[c].total as f64
        })
        .collect();
    if flat.is_empty() {
        return (0, 0, 0.0);
    }
    let tol: HashMap<usize, f64> = flat
        .iter()
        .map(|&c| {
            let nearest = flat
                .iter()
                .filter(|&&o| o != c)
                .map(|&o| dist3(clusters[c].lab, clusters[o].lab))
                .fold(f64::INFINITY, f64::min);
            (c, (0.5 * nearest).clamp(COLOR_TOL.0, COLOR_TOL.1))
        })
        .collect();
    let mut kept: HashMap<usize, (usize, usize)> = HashMap::new();
    let op = out.data().as_chunks::<4>().0;
    for (i, p) in tp.iter().enumerate() {
        if f64::from(truth_dist[i]) <= k {
            continue;
        }
        let c = of_exact[p];
        let Some(&t) = tol.get(&c) else { continue };
        let e = kept.entry(c).or_default();
        e.1 += 1;
        if dist3(oklab(over_white(&op[i])).map(|v| v * 100.0), clusters[c].lab) < t {
            e.0 += 1;
        }
    }
    let (mut vanished, mut lost_share) = (0, 0.0);
    for &c in &flat {
        let (kk, n) = kept[&c];
        let share = kk as f64 / n.max(1) as f64;
        lost_share += 1.0 - share;
        if share < COLOR_LOST {
            vanished += 1;
        }
    }
    (flat.len() as u32, vanished, lost_share / flat.len() as f64)
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The truth-free measure: output boundaries against the reference raster's coherent orientation.
fn free_terms(reference: &RgbaImage, o: &Side, k: u32) -> FreeTerms {
    let (w, h) = (reference.width() as usize, reference.height() as usize);
    let t = tensor(&blur(&lab(reference), w, h, REF_SIGMA), w, h);
    let t = blur(&t, w, h, REF_RHO);
    let kf = f64::from(k);
    let threshold = REF_STRENGTH * EDGE_CONTRAST * gaussian_peak(REF_SIGMA);
    let (mut judged, mut sum, mut notched) = (0usize, 0.0, 0usize);
    for i in 0..o.w * o.h {
        if !o.edges.mask[i] {
            continue;
        }
        let (u, v) = (((i % o.w) as f64 + 0.5) / kf - 0.5, ((i / o.w) as f64 + 0.5) / kf - 0.5);
        let (u, v) = (u.clamp(0.0, (w - 1) as f64), v.clamp(0.0, (h - 1) as f64));
        let (x0, y0) = (u.floor() as usize, v.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = ((u - x0 as f64) as f32, (v - y0 as f64) as f32);
        let mut j = [0f32; 3];
        for c in 0..3 {
            let top = t[y0 * w + x0][c] * (1.0 - fx) + t[y0 * w + x1][c] * fx;
            let bottom = t[y1 * w + x0][c] * (1.0 - fx) + t[y1 * w + x1][c] * fx;
            j[c] = top * (1.0 - fy) + bottom * fy;
        }
        let (l1, l2, th) = eigen(j);
        if l1.sqrt() < threshold || (l1 - l2) < REF_COHERENCE * (l1 + l2) {
            continue;
        }
        let a = angle_between(f64::from(o.edges.theta[i]), th);
        judged += 1;
        sum += a;
        if a > NOTCH_DEG {
            notched += 1;
        }
    }
    let boundary = o.edges.count as f64 / kf;
    FreeTerms {
        jag_ref: if judged > 0 { sum / judged as f64 } else { 0.0 },
        jag_ref_notched: notched as f64 / judged.max(1) as f64,
        jag_ref_cover: judged as f64 / o.edges.count.max(1) as f64,
        corners_per_100: if boundary > 0.0 { 100.0 * o.corners.len() as f64 / boundary } else { 0.0 },
        kinks_per_100: if boundary > 0.0 { 100.0 * o.kinks.len() as f64 / boundary } else { 0.0 },
        bend: o.bend,
        boundary,
    }
}

/// The geometry of an SVG in source pixels: every filled outline and stroke outline (strokes
/// expanded), text included, resampled every [`STEP`], each sample with its turning (degrees)
/// between the chords of [`CHORD`] before and after it; and the local maxima of the turning of at
/// least [`KINK_DEG`] (kinks, and corners from [`CORNER_DEG`]).
#[allow(clippy::type_complexity)] // two lists of (x, y, turning)
fn geometry(
    svg: &str,
    w: u32,
    h: u32,
    options: &usvg::Options,
) -> Result<(Vec<[f64; 3]>, Vec<[f64; 3]>), Error> {
    let tree = usvg::Tree::from_str(svg, options).map_err(|e| Error::Svg(e.to_string()))?;
    let size = tree.size();
    let to_px = tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    let mut lines = Vec::new();
    collect_paths(tree.root(), to_px, &mut lines);
    let (mut samples, mut maxima) = (Vec::new(), Vec::new());
    for (pts, closed) in lines {
        turning(&resample(&pts, closed), closed, &mut samples, &mut maxima);
    }
    Ok((samples, maxima))
}

fn collect_paths(g: &usvg::Group, to_px: tiny_skia::Transform, acc: &mut Vec<(Vec<[f64; 2]>, bool)>) {
    for node in g.children() {
        match node {
            usvg::Node::Group(g) => collect_paths(g, to_px, acc),
            usvg::Node::Text(t) => collect_paths(t.flattened(), to_px, acc),
            usvg::Node::Image(_) => {}
            usvg::Node::Path(p) => {
                if !p.is_visible() {
                    continue;
                }
                let ts = p.abs_transform().post_concat(to_px);
                if p.fill().is_some()
                    && let Some(path) = p.data().clone().transform(ts)
                {
                    flatten(&path, acc);
                }
                if let Some(stroke) = p.stroke()
                    && let Some(outline) = p.data().stroke(&stroke.to_tiny_skia(), 4.0)
                    && let Some(path) = outline.transform(ts)
                {
                    flatten(&path, acc);
                }
            }
        }
    }
}

fn flatten(path: &tiny_skia::Path, acc: &mut Vec<(Vec<[f64; 2]>, bool)>) {
    let pt = |p: tiny_skia::Point| [f64::from(p.x), f64::from(p.y)];
    let mut cur: Vec<[f64; 2]> = Vec::new();
    let mut flush = |cur: &mut Vec<[f64; 2]>, closed: bool| {
        if cur.len() >= 2 {
            acc.push((std::mem::take(cur), closed));
        }
        cur.clear();
    };
    for seg in path.segments() {
        match seg {
            tiny_skia::PathSegment::MoveTo(p) => {
                flush(&mut cur, false);
                cur.push(pt(p));
            }
            tiny_skia::PathSegment::LineTo(p) => cur.push(pt(p)),
            tiny_skia::PathSegment::QuadTo(c, p) => {
                let a = *cur.last().unwrap_or(&pt(c));
                let (c, p) = (pt(c), pt(p));
                let n = (((dist2(a, c) + dist2(c, p)) / 0.05).ceil() as usize).clamp(1, 2000);
                for s in 1..=n {
                    let t = s as f64 / n as f64;
                    let u = 1.0 - t;
                    cur.push([0, 1].map(|i| u * u * a[i] + 2.0 * u * t * c[i] + t * t * p[i]));
                }
            }
            tiny_skia::PathSegment::CubicTo(c1, c2, p) => {
                let a = *cur.last().unwrap_or(&pt(c1));
                let (c1, c2, p) = (pt(c1), pt(c2), pt(p));
                let n =
                    (((dist2(a, c1) + dist2(c1, c2) + dist2(c2, p)) / 0.05).ceil() as usize).clamp(1, 2000);
                for s in 1..=n {
                    let t = s as f64 / n as f64;
                    let u = 1.0 - t;
                    cur.push([0, 1].map(|i| {
                        u * u * u * a[i]
                            + 3.0 * u * u * t * c1[i]
                            + 3.0 * u * t * t * c2[i]
                            + t * t * t * p[i]
                    }));
                }
            }
            tiny_skia::PathSegment::Close => flush(&mut cur, true),
        }
    }
    flush(&mut cur, false);
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Points every [`STEP`] along the polyline (closing it when `closed`).
fn resample(pts: &[[f64; 2]], closed: bool) -> Vec<[f64; 2]> {
    let mut out = vec![pts[0]];
    let mut carry = 0.0;
    let mut segs: Vec<([f64; 2], [f64; 2])> = pts.windows(2).map(|s| (s[0], s[1])).collect();
    if closed {
        segs.push((pts[pts.len() - 1], pts[0]));
    }
    for (a, b) in segs {
        let len = dist2(a, b);
        if len <= 0.0 {
            continue;
        }
        let mut t = STEP - carry;
        while t <= len {
            out.push([a[0] + (b[0] - a[0]) * t / len, a[1] + (b[1] - a[1]) * t / len]);
            t += STEP;
        }
        carry = len - (t - STEP);
    }
    if closed && out.len() > 1 && dist2(out[0], out[out.len() - 1]) < STEP * 0.5 {
        out.pop();
    }
    out
}

fn turning(p: &[[f64; 2]], closed: bool, samples: &mut Vec<[f64; 3]>, acc: &mut Vec<[f64; 3]>) {
    let n = p.len();
    let m = (CHORD / STEP).round() as usize;
    if n < 2 * m + 1 {
        return;
    }
    let at = |i: i64| -> [f64; 2] { p[i.rem_euclid(n as i64) as usize] };
    let turn: Vec<f64> = (0..n as i64)
        .map(|i| {
            if !closed && (i < m as i64 || i + m as i64 >= n as i64) {
                return 0.0;
            }
            let (a, b, c) = (at(i - m as i64), at(i), at(i + m as i64));
            let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
            let (lu, lv) = (u[0].hypot(u[1]), v[0].hypot(v[1]));
            if lu < 1e-9 || lv < 1e-9 {
                return 0.0;
            }
            ((u[0] * v[0] + u[1] * v[1]) / (lu * lv)).clamp(-1.0, 1.0).acos().to_degrees()
        })
        .collect();
    for (i, q) in p.iter().enumerate() {
        if closed || (i >= m && i + m < n) {
            samples.push([q[0], q[1], turn[i]]);
        }
    }
    for i in 0..n as i64 {
        let ti = turn[i as usize];
        if ti < KINK_DEG {
            continue;
        }
        let is_max = (1..=m as i64).all(|d| {
            let (before, after) = (i - d, i + d);
            let ok = |j: i64, strict: bool| {
                if !closed && (j < 0 || j >= n as i64) {
                    return true;
                }
                let tj = turn[j.rem_euclid(n as i64) as usize];
                if strict { ti > tj } else { ti >= tj }
            };
            ok(before, true) && ok(after, false)
        });
        if is_max {
            let q = p[i as usize];
            acc.push([q[0], q[1], ti]);
        }
    }
}

/// A gray picture of the boundaries of an SVG rendered at `scale` (debugging and the study's
/// figures): black on white.
///
/// # Errors
/// Fails if the SVG cannot be parsed.
pub fn boundary_map(
    svg: &str,
    w: u32,
    h: u32,
    scale: u32,
    options: &usvg::Options,
) -> Result<RgbaImage, Error> {
    let img = render_svg_with(svg, w * scale, h * scale, options)?;
    let (ww, hh) = ((w * scale) as usize, (h * scale) as usize);
    let e = edges(&lab(&img), ww, hh, EDGE_SIGMA, EDGE_CONTRAST * gaussian_peak(EDGE_SIGMA));
    let data = e.mask.iter().flat_map(|&m| if m { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
    Ok(RgbaImage::new(w * scale, h * scale, data)?)
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    fn svg(body: &str) -> String {
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="#fff"/>{body}</svg>"##
        )
    }

    /// A slanted triangle, its exact copy, and a staircase of 1 px steps along the same slant.
    fn cases() -> (String, String) {
        let truth = svg(r##"<path d="M4 4 L28 4 L4 28 Z" fill="#000"/>"##);
        let mut d = String::from("M4 4 L28 4");
        for i in 0..24 {
            let x = 28 - i;
            let y = 4 + i;
            let _ = write!(d, " L{x} {} L{} {}", y + 1, x - 1, y + 1);
        }
        d.push_str(" Z");
        (truth, svg(&format!(r##"<path d="{d}" fill="#000"/>"##)))
    }

    #[test]
    fn identical_is_perfect_and_staircase_is_notched() {
        let (truth, stairs) = cases();
        let o = usvg::Options::default();
        let reference = crate::render_svg(&truth, 32, 32).expect("render");
        let same = measure(&reference, Some(&truth), &truth, &o).expect("measure");
        let t = same.truth.expect("truth");
        assert!(t.edge_mean < 0.05 && t.normal_err < 2.0 && t.missed < 0.01, "{t:?}");
        assert_eq!(t.corners, 3);
        assert!((t.corner_recall - 1.0).abs() < 1e-9 && t.spurious_corners < 1e-9, "{t:?}");
        assert!(t.colors == 2 && t.colors_lost == 0, "{t:?}");
        let jag = measure(&reference, Some(&truth), &stairs, &o).expect("measure");
        let j = jag.truth.expect("truth");
        assert!(j.edge_mean < 0.6, "the staircase stays close: {j:?}");
        assert!(j.normal_err > 10.0 && j.notched > 0.3 && j.spurious_corners > 20.0, "{j:?}");
        assert!(jag.free.jag_ref > same.free.jag_ref + 10.0, "{:?} vs {:?}", jag.free, same.free);
    }

    #[test]
    fn a_vanished_color_is_lost() {
        let truth = svg(
            r##"<rect x="4" y="4" width="10" height="10" fill="#888"/><rect x="18" y="18" width="10" height="10" fill="#000"/>"##,
        );
        let without = svg(r##"<rect x="18" y="18" width="10" height="10" fill="#000"/>"##);
        let o = usvg::Options::default();
        let reference = crate::render_svg(&truth, 32, 32).expect("render");
        let t = measure(&reference, Some(&truth), &without, &o).expect("measure").truth.expect("truth");
        assert_eq!((t.colors, t.colors_lost), (3, 1), "{t:?}");
        assert!(t.missed > 0.3, "{t:?}");
    }

    #[test]
    fn distance_transform_is_exact() {
        let (w, h) = (7, 5);
        let mut mask = vec![false; w * h];
        mask[2 * w + 3] = true;
        let (d, n) = distance_transform(&mask, w, h);
        assert!((d[0] - (13f32).sqrt()).abs() < 1e-5);
        assert!(n.iter().all(|&i| i as usize == 2 * w + 3));
    }
}
