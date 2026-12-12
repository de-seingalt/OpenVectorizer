//! The grid of a pixel-art image (docs/ALGORITHM.md §4.1): cell size and phase per axis, not
//! necessarily whole numbers, and the slow drift of the cell boundaries.
//!
//! Tolerates images that are not pixel-perfect (upscaled by a non-integer factor, blurred,
//! saved as JPEG, drawn by a generator with drifting cells): the boundaries are found on the
//! projection of the color steps along each axis, whose dominant period is the comb with the
//! strongest response (a Fourier coefficient, so the period need not be an integer), then each
//! boundary is placed at the centroid of the steps near where the comb expects it, and a line
//! fitted through them gives the regular grid, the residuals the drift.

use crate::RgbaImage;
use crate::num::math::{atan2, sin_cos};

/// \[taste] Largest cell the automatic detection looks for (px), and the fewest cells per axis.
pub const MAX_AUTO_CELL: f64 = 128.0;
pub const MIN_CELLS: f64 = 8.0;
/// \[definition] Smallest cell (px): a 1 px grid is every image.
pub const MIN_CELL: f64 = 2.0;
/// \[taste] Comb responses kept as candidates: at least this share of the strongest one, and this
/// much in absolute terms (1 for a perfect pulse train).
const CANDIDATE_SHARE: f64 = 0.3;
const MIN_COMB: f64 = 0.15;
/// \[budget] Comb peaks measured per axis (the strongest).
const MAX_PEAKS: usize = 24;
/// \[taste] Half-width of the window around an expected boundary where its steps are looked for,
/// as a share of the cell.
const WINDOW: f64 = 1.0 / 3.0;
/// \[taste] Band around a grid line, as a share of the cell (at least half a pixel), inside which
/// a step counts as on the grid.
const BAND: f64 = 0.2;
/// \[taste] Largest drift of a boundary from the regular grid, as a share of the cell.
const MAX_DRIFT: f64 = 0.15;
/// \[taste] Drifts smaller than this (px) are none: an exact grid stays exact.
const NO_DRIFT: f64 = 0.05;
/// \[taste] A sliver of a cell at an edge of the image, under this share of the cell (and 1 px), is
/// part of its neighbor.
const SLIVER: f64 = 0.15;
/// \[taste] A candidate period needs this share of the strongest comb response among the
/// candidates (a wrong period whose lines drift onto the steps responds weakly).
const MIN_RELATIVE_COMB: f64 = 0.5;
/// \[taste] Boundaries on each side whose drifts are pooled (median) for one boundary.
const DRIFT_REACH: i64 = 1;
/// \[taste] Snapping a grid from a selection: the cell searched within this factor of the
/// selection's (docs/UI.md, pixel art).
pub const SNAP_RANGE: f64 = 0.25;

/// The grid along one axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    /// Cell size (px) and the position of one boundary, in `0..cell`.
    pub cell: f64,
    pub offset: f64,
    /// Index (in cells from `offset`) of the first boundary, at or before 0.
    pub first: i64,
    /// Boundaries of the cells covering the image, drift included (`cells + 1` values, the
    /// first at or before 0, the last at or after the image's side).
    pub lines: Vec<f64>,
    /// Comb response at the cell (0..=1; 1: every step on a regular grid of pulses).
    pub comb: f64,
    /// Share of the steps (above the noise baseline) within the band of a line.
    pub on_grid: f64,
    /// Largest drift of a boundary from the regular grid (px).
    pub drift: f64,
    /// Share of the lines carrying steps between the first and the last that do (a few edges
    /// of large shapes that happen to fit a coarse grid leave most of its lines empty).
    pub occupancy: f64,
}

impl Axis {
    pub fn cells(&self) -> usize {
        self.lines.len() - 1
    }

    /// A regular axis of cells of `cell` px from 0 over `n` px, with no drift (no grid measured).
    pub fn even(cell: f64, n: usize) -> Axis {
        let cells = ((n as f64 / cell) - 1e-9).ceil().max(1.0) as usize;
        let lines = (0..=cells).map(|i| (i as f64 * cell).min(n as f64)).collect();
        Axis { cell, offset: 0.0, first: 0, lines, comb: 1.0, on_grid: 1.0, drift: 0.0, occupancy: 1.0 }
    }

    /// Position of the boundary `i` (0 = the first) on the regular grid.
    pub fn regular(&self, i: usize) -> f64 {
        self.offset + (self.first + i as i64) as f64 * self.cell
    }
}

/// Sum of the color steps (RGBA, codes) across each boundary between two columns (`horizontal`)
/// or rows: value `x` is the boundary between pixels `x − 1` and `x` (0 and the side: none).
pub fn projection(image: &RgbaImage, horizontal: bool) -> Vec<f64> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let px = image.data().as_chunks::<4>().0;
    let step = |a: [u8; 4], b: [u8; 4]| -> u64 { (0..4).map(|c| u64::from(a[c].abs_diff(b[c]))).sum() };
    let n = if horizontal { w } else { h };
    let mut sums = vec![0u64; n + 1];
    for y in 0..h {
        for x in 0..w {
            let p = px[y * w + x];
            if horizontal && x > 0 {
                sums[x] += step(p, px[y * w + x - 1]);
            } else if !horizontal && y > 0 {
                sums[y] += step(p, px[(y - 1) * w + x]);
            }
        }
    }
    sums.into_iter().map(|v| v as f64).collect()
}

/// The projection less its noise baseline (its median), floored at 0.
fn excess(p: &[f64]) -> Vec<f64> {
    let mut sorted = p[1..p.len().saturating_sub(1)].to_vec();
    if sorted.is_empty() {
        return vec![0.0; p.len()];
    }
    sorted.sort_unstable_by(f64::total_cmp);
    let base = sorted[sorted.len() / 2];
    p.iter().map(|&v| (v - base).max(0.0)).collect()
}

/// Comb response of `q` at frequency `f` (normalized magnitude) and its phase.
fn comb(q: &[f64], total: f64, f: f64) -> (f64, f64) {
    let (s, c) = sin_cos(2.0 * std::f64::consts::PI * f);
    // e^{−iωx}, by rotation from x = 0.
    let (mut re, mut im) = (1.0f64, 0.0f64);
    let (mut sr, mut si) = (0.0, 0.0);
    for &v in q {
        sr += v * re;
        si += v * im;
        (re, im) = (re * c + im * s, im * c - re * s);
    }
    ((sr * sr + si * si).sqrt() / total, atan2(si, sr))
}

/// Periods (px) whose comb response is a local maximum, strong enough, largest first; each with
/// its response.
fn candidates(q: &[f64], range: (f64, f64)) -> Vec<(f64, f64)> {
    let total: f64 = q.iter().sum();
    let n = q.len() as f64;
    if total <= 0.0 || range.1 < range.0 {
        return Vec::new();
    }
    let df = 1.0 / (2.0 * n);
    let (f0, f1) = (1.0 / range.1, 1.0 / range.0);
    let steps = ((f1 - f0) / df).ceil() as usize + 1;
    let freqs: Vec<f64> = (0..=steps).map(|k| (f0 + k as f64 * df).min(f1)).collect();
    let s: Vec<f64> = freqs.iter().map(|&f| comb(q, total, f).0).collect();
    let mut peaks = Vec::new();
    for k in 0..s.len() {
        let left = k == 0 || s[k] >= s[k - 1];
        let right = k + 1 == s.len() || s[k] > s[k + 1];
        if left && right {
            // Refine the maximum between the neighbors by narrowing (golden section).
            let (mut a, mut b) = (freqs[k.saturating_sub(1)], freqs[(k + 1).min(s.len() - 1)]);
            let g = 0.618_033_988_749_895;
            for _ in 0..24 {
                let (c, d) = (b - g * (b - a), a + g * (b - a));
                if comb(q, total, c).0 >= comb(q, total, d).0 {
                    b = d;
                } else {
                    a = c;
                }
            }
            let f = f64::midpoint(a, b);
            peaks.push((1.0 / f, comb(q, total, f).0));
        }
    }
    let best = peaks.iter().fold(0.0f64, |m, p| m.max(p.1));
    peaks.retain(|p| p.1 >= MIN_COMB && p.1 >= CANDIDATE_SHARE * best);
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    peaks.truncate(MAX_PEAKS);
    peaks.sort_by(|a, b| b.0.total_cmp(&a.0));
    peaks.dedup_by(|a, b| (a.0 - b.0).abs() < 0.01 * b.0);
    peaks
}

/// The grid of period `cell` along an axis of `n` px: phase from the comb (unless `offset` is
/// given), boundaries refined where the steps are, regular grid fitted through them (unless
/// `fixed`), drift from the residuals.
#[allow(clippy::too_many_lines)] // one pass per step: boundaries, regular grid, drift, share on the lines
fn fit(q: &[f64], n: usize, cell: f64, offset: Option<f64>, fixed: bool) -> Axis {
    let total: f64 = q.iter().sum();
    let tau = 2.0 * std::f64::consts::PI;
    let (comb_value, phase) = if total > 0.0 { comb(q, total, 1.0 / cell) } else { (0.0, 0.0) };
    let mut x0 = offset.unwrap_or(-phase / tau * cell).rem_euclid(cell);
    let mut p = cell;
    let nf = n as f64;
    // Measured boundaries: (index, centroid, weight).
    let kmin = (-x0 / p).floor() as i64 - 1;
    let kmax = ((nf - x0) / p).ceil() as i64 + 1;
    let mut measured = Vec::new();
    for k in kmin..=kmax {
        let b = x0 + k as f64 * p;
        let (lo, hi) = ((b - WINDOW * p).ceil().max(1.0), (b + WINDOW * p).floor().min(nf - 1.0));
        if hi < lo {
            continue;
        }
        let (mut sw, mut sx) = (0.0, 0.0);
        for (x, &v) in q.iter().enumerate().take(hi as usize + 1).skip(lo as usize) {
            sw += v;
            sx += v * x as f64;
        }
        if sw > 0.0 {
            measured.push((k, sx / sw, sw));
        }
    }
    let mut weights: Vec<f64> = measured.iter().map(|m| m.2).collect();
    weights.sort_unstable_by(f64::total_cmp);
    let strong = weights.get(weights.len() / 2).copied().unwrap_or(0.0) * 0.1;
    measured.retain(|m| m.2 >= strong);
    if !fixed && measured.len() >= 2 {
        // Weighted least squares: centroid = a + k·p.
        let sw: f64 = measured.iter().map(|m| m.2).sum();
        let mk = measured.iter().map(|m| m.2 * m.0 as f64).sum::<f64>() / sw;
        let mc = measured.iter().map(|m| m.2 * m.1).sum::<f64>() / sw;
        let skk: f64 = measured.iter().map(|m| m.2 * crate::num::sq(m.0 as f64 - mk)).sum();
        let skc: f64 = measured.iter().map(|m| m.2 * (m.0 as f64 - mk) * (m.1 - mc)).sum();
        if skk > 0.0 {
            let slope = skc / skk;
            if slope >= MIN_CELL && (slope - cell).abs() < 0.25 * cell {
                p = slope;
                x0 = mc - mk * p;
            }
        }
        // An exact grid stays exact.
        if (p - p.round()).abs() < 1e-4 && (x0 - x0.round()).abs() < 1e-3 {
            p = p.round();
            x0 = x0.round();
        }
    }
    let offset = x0.rem_euclid(p);
    let shift = ((x0 - offset) / p).round() as i64;
    // Drift of each measured boundary, pooled over its neighbors.
    let residual: Vec<(i64, f64)> =
        measured.iter().map(|m| (m.0 + shift, m.1 - (offset + (m.0 + shift) as f64 * p))).collect();
    let exact = residual.iter().all(|r| r.1.abs() < NO_DRIFT);
    let drift_at = |k: i64| -> f64 {
        if exact || residual.is_empty() {
            return 0.0;
        }
        let mut near: Vec<f64> =
            residual.iter().filter(|r| (r.0 - k).abs() <= DRIFT_REACH).map(|r| r.1).collect();
        if near.is_empty() {
            // The nearest measured boundary's.
            let r = residual.iter().min_by_key(|r| (r.0 - k).abs()).expect("not empty");
            near.push(r.1);
        }
        near.sort_unstable_by(f64::total_cmp);
        near[near.len() / 2].clamp(-MAX_DRIFT * p, MAX_DRIFT * p)
    };
    let slack = (SLIVER * p).min(1.0);
    let first = ((slack - offset) / p).floor() as i64;
    let last = ((nf - offset - slack) / p).ceil() as i64;
    let mut lines: Vec<f64> = (first..=last.max(first + 1))
        .map(|k| {
            let regular = offset + k as f64 * p;
            // The outer lines stay outside the image.
            let v = regular + drift_at(k);
            if k == first {
                v.min(0.0)
            } else if k >= last {
                v.max(nf)
            } else {
                v
            }
        })
        .collect();
    // With the drift, a sliver may remain at an edge: part of its neighbor.
    let mut first = first;
    while lines.len() > 2 && lines[1] < slack {
        lines.remove(1);
        lines[0] = lines[0].min(0.0);
        first += 1;
    }
    while lines.len() > 2 && lines[lines.len() - 2] > nf - slack {
        let n = lines.len();
        lines.remove(n - 2);
    }
    let drift = (first..first + lines.len() as i64).map(|k| drift_at(k).abs()).fold(0.0, f64::max);
    // Share of the steps on the lines.
    let band = (BAND * p).max(0.5);
    let mut on = 0.0;
    let mut j = 0;
    for (x, &v) in q.iter().enumerate() {
        let xf = x as f64;
        while j + 1 < lines.len() && lines[j + 1] <= xf {
            j += 1;
        }
        let d = (xf - lines[j]).abs().min(lines.get(j + 1).map_or(f64::INFINITY, |l| (l - xf).abs()));
        if d <= band {
            on += v;
        }
    }
    // Lines carrying steps: a window mass of at least a tenth of the strongest line's.
    let mass: Vec<f64> = lines[1..lines.len() - 1]
        .iter()
        .map(|&l| {
            let (lo, hi) = (
                (l - band).ceil().max(0.0) as usize,
                ((l + band).floor().max(0.0) as usize).min(q.len() - 1),
            );
            q[lo..=hi.max(lo)].iter().sum()
        })
        .collect();
    let top = mass.iter().fold(0.0f64, |m, &v| m.max(v));
    let carrying: Vec<usize> = (0..mass.len()).filter(|&i| top > 0.0 && mass[i] >= 0.1 * top).collect();
    let occupancy = match (carrying.first(), carrying.last()) {
        (Some(&a), Some(&b)) => carrying.len() as f64 / (b - a + 1) as f64,
        _ => 0.0,
    };
    Axis {
        cell: p,
        offset,
        first,
        lines,
        comb: comb_value,
        on_grid: if total > 0.0 { on / total } else { 0.0 },
        drift,
        occupancy,
    }
}

/// Candidate grids along one axis of the projection `p` with at least `min_on_grid` of the steps
/// on their lines, largest cell first. A comb also responds at the fractions of the cell (every
/// line of the cell is a line of the half cell): the largest period that explains the steps is
/// the cell.
pub fn axis_candidates(p: &[f64], min_on_grid: f64) -> Vec<Axis> {
    let n = p.len().saturating_sub(1);
    let q = excess(p);
    let range = (MIN_CELL, MAX_AUTO_CELL.min(n as f64 / MIN_CELLS));
    let found = candidates(&q, range);
    let best = found.iter().fold(0.0f64, |m, c| m.max(c.1));
    found
        .into_iter()
        .filter(|c| c.1 >= MIN_RELATIVE_COMB * best)
        .map(|(cell, _)| fit(&q, n, cell, None, false))
        .filter(|a| a.on_grid >= min_on_grid)
        .collect()
}

/// The grid along one axis around a guess (`cell` within ±[`SNAP_RANGE`], any phase): the best
/// comb in that range, refined.
pub fn snap_axis(p: &[f64], cell: f64) -> Axis {
    let n = p.len().saturating_sub(1);
    let q = excess(p);
    let range = ((cell * (1.0 - SNAP_RANGE)).max(MIN_CELL), cell * (1.0 + SNAP_RANGE));
    let best = candidates(&q, range).into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
    match best {
        Some((c, _)) => fit(&q, n, c, None, false),
        None => fit(&q, n, cell, None, true),
    }
}

/// The grid along one axis as given (`cell`, `offset`): only the drift is measured.
pub fn fixed_axis(p: &[f64], cell: f64, offset: f64) -> Axis {
    let n = p.len().saturating_sub(1);
    fit(&excess(p), n, cell, Some(offset), true)
}
