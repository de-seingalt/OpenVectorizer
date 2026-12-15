//! The measured cues of the relevance of the edge chains (docs/ALGORITHM.md §7.4; research 13
//! §4–§5): whether a chain is real (its a contrario number of false alarms), and how much it
//! looks like a main line (the length of its continuation group, its persistence on the ¼ level,
//! the edge energy around it, its sharpness), each relative to the image's own distributions.
//! Computed once by the raster stage, while the smoothed planes are alive; a few numbers per
//! chain and per point are kept.

use crate::edges::Edges;
use crate::edges::coarse::Coarse;
use crate::num::sq;
use crate::raster::Plane;

/// \[theory] ε of the a contrario test: a chain is meaningful when its expected number of false
/// alarms is under 1 (Desolneux, Moisan & Morel 2001).
pub const EPSILON: f64 = 1.0;
/// \[taste] Quantile of the gradient along a chain taken as its contrast μ in the test (the 10th
/// percentile: a few weak points do not sink a chain, research 13 §4.5).
pub const NFA_QUANTILE: f64 = 0.1;
/// \[taste] Continuation (Elder & Goldberg 2002): ends within this distance (px), tangents within
/// this angle (its cosine, 35°), contrasts within this ratio.
pub const JOIN_GAP: f64 = 4.0;
pub const JOIN_COS: f64 = 0.819_152_044_288_991_8;
pub const JOIN_CONTRAST: f64 = 2.0;
/// \[technique] Points back from an end that give its tangent.
const TANGENT_SPAN: usize = 3;
/// \[taste] Radius of the surround of the texture cue (px), research 13 §4.7 (Grigorescu et al.
/// 2003, with strengths instead of counts).
pub const SURROUND: f64 = 8.0;
/// \[technique] Cells of the surround's summed-area table (px): the surround is the square of
/// cells within `SURROUND / CELL` of the point's cell, scaled to the disc's area.
const CELL: u32 = 2;
/// \[technique] Points along its own chain, each way, whose contribution to its surround is removed.
const OWN_SPAN: usize = 24;
/// \[perception] Floor of the image's typical chain contrast c̃: two JNDs (research/10 §1).
pub const CONTRAST_FLOOR: f64 = 0.04;
/// \[taste] The sharpness factor acts when this share of the chains (and this many) has a
/// measured blur whose interquartile range is at least `SPREAD_MIN` px (research 13 §4.8).
pub const BLUR_MEASURED_SHARE: f64 = 0.15;
pub const BLUR_MEASURED_MIN: usize = 20;
pub const SPREAD_MIN: f64 = 0.5;

/// The cues of one edge chain.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChainCues {
    /// Length of the chain (px).
    pub length: f32,
    /// Length of its continuation group (px), doubled when the group closes.
    pub group: f32,
    pub closed: bool,
    /// −log₁₀ NFA (meaningful above 0).
    pub significance: f32,
    /// Share of its points found again on the ¼ level.
    pub persistence: f32,
    /// Edge energy of the other chains around it, relative to its own contrast (ρ).
    pub surround: f32,
    /// Mean visible step √(ΔE² + Δα²).
    pub contrast: f32,
    /// Median blur `σ_b` of its measured points (px).
    pub blur: Option<f32>,
}

/// What the factors compare a chain with: the image's own distributions.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ImageCues {
    /// The second head/tail break of the chain lengths (px): the line between medium and large.
    pub l_star: f32,
    /// The median chain contrast, at least [`CONTRAST_FLOOR`].
    pub c_tilde: f32,
    /// The quartiles of the measured chain blurs, when they spread (else the sharpness is 1).
    pub blur_quartiles: Option<(f32, f32)>,
    /// Edge chains, and per megapixel.
    pub chains: u32,
    pub chains_per_mp: f32,
    /// Image diagonal (px).
    pub diagonal: f32,
}

/// The cues of an image's edge chains, and per edge point what the base shapes need.
#[derive(Debug, Clone, Default)]
pub struct Cues {
    pub chains: Vec<ChainCues>,
    pub image: ImageCues,
    /// Per edge point: found again on the ¼ level.
    pub persists: Vec<bool>,
    /// Per edge point: the other chains' edge energy around it (sum of their visible steps).
    pub surround: Vec<f32>,
}

impl Cues {
    /// Bytes held.
    pub fn bytes(&self) -> usize {
        self.chains.len() * size_of::<ChainCues>() + self.persists.len() * 5
    }
}

/// Visible step of edge point `i`.
pub fn point_contrast(edges: &Edges, i: usize) -> f64 {
    let (c, a) = (edges.points.contrast[i], edges.points.alpha[i]);
    f64::from(c[0] * c[0] + c[1] * c[1] + c[2] * c[2] + a * a).sqrt()
}

/// \[budget] The histogram of the gradient reads every `HIST_STRIDE`-th pixel of every
/// `HIST_STRIDE`-th row: a share of the pixels, estimated on a regular sample.
const HIST_STRIDE: usize = 2;

/// Squared gradient norm of the σ₀-smoothed Oklab planes, with the opacity's, at pixel (x, y)
/// (central differences, mirrored at the borders).
fn gradient2(smoothed: &[Plane<f32>; 3], alpha: Option<&Plane<f32>>, x: u32, y: u32) -> f32 {
    let (x, y) = (i64::from(x), i64::from(y));
    let mut g = 0.0f32;
    for p in smoothed.iter().chain(alpha) {
        let gx = 0.5 * (p.get_mirrored(x + 1, y) - p.get_mirrored(x - 1, y));
        let gy = 0.5 * (p.get_mirrored(x, y + 1) - p.get_mirrored(x, y - 1));
        g += gx * gx + gy * gy;
    }
    g
}

/// Bin of a positive value on a log scale with 128 bins per octave: the top bits of its f32
/// pattern (exponent and 7 bits of mantissa), monotone and exact.
fn bin(v: f32) -> usize {
    /// \[technique] 2⁻³⁰: weaker squared gradients share bin 0.
    const LOW: u32 = 0x3080_0000 >> 16;
    if v <= 0.0 || !v.is_finite() { 0 } else { ((v.to_bits() >> 16).saturating_sub(LOW)) as usize }
}

/// Share of the pixels whose squared gradient is at least a value, from the tail sums of its
/// histogram.
struct Tail {
    above: Vec<u64>,
    total: f64,
}

impl Tail {
    fn new(smoothed: &[Plane<f32>; 3], alpha: Option<&Plane<f32>>) -> Self {
        let (w, h) = (smoothed[0].width() as usize, smoothed[0].height() as usize);
        let mut hist = vec![0u64; bin(f32::MAX) + 2];
        let mut total = 0u64;
        if w >= 3 && h >= 3 {
            let mut g2 = vec![0.0f32; w];
            for y in (1..h - 1).step_by(HIST_STRIDE) {
                g2.fill(0.0);
                for p in smoothed.iter().chain(alpha) {
                    let (up, row, down) = (p.row(y as u32 - 1), p.row(y as u32), p.row(y as u32 + 1));
                    for x in (1..w - 1).step_by(HIST_STRIDE) {
                        let gx = 0.5 * (row[x + 1] - row[x - 1]);
                        let gy = 0.5 * (down[x] - up[x]);
                        g2[x] += gx * gx + gy * gy;
                    }
                }
                for x in (1..w - 1).step_by(HIST_STRIDE) {
                    hist[bin(g2[x])] += 1;
                    total += 1;
                }
            }
        }
        // above[b] = samples in bins ≥ b.
        let mut above = vec![0u64; hist.len() + 1];
        for b in (0..hist.len()).rev() {
            above[b] = above[b + 1] + hist[b];
        }
        Tail { above, total: (total as f64).max(1.0) }
    }

    /// Share of the pixels with a squared gradient at least `mu2` (at least one sample).
    fn share(&self, mu2: f32) -> f64 {
        let b = bin(mu2).min(self.above.len() - 1);
        (self.above[b] as f64).max(1.0) / self.total
    }
}

/// Union-find with path halving.
fn find(parent: &mut [u32], mut a: u32) -> u32 {
    while parent[a as usize] != a {
        parent[a as usize] = parent[parent[a as usize] as usize];
        a = parent[a as usize];
    }
    a
}

/// Length of each chain's continuation group (doubled when the group closes) and whether it
/// closes: ends joined to the nearest compatible end of another chain (or of the same one).
fn groups(edges: &Edges, lengths: &[f64], contrasts: &[f64]) -> (Vec<f64>, Vec<bool>) {
    let p = &edges.points;
    let n = edges.chains.len();
    // Ends: (chain, x, y, outward tangent).
    let mut ends: Vec<(u32, f64, f64, f64, f64)> = Vec::new();
    for (k, c) in edges.chains.iter().enumerate() {
        if c.closed || c.len < 2 {
            continue;
        }
        let (s, e) = (c.start as usize, (c.start + c.len - 1) as usize);
        let span = TANGENT_SPAN.min(c.len as usize - 1);
        for (at, back) in [(s, s + span), (e, e - span)] {
            let (tx, ty) = (p.x[at] - p.x[back], p.y[at] - p.y[back]);
            let l = (tx * tx + ty * ty).sqrt();
            if l > 0.0 {
                ends.push((k as u32, p.x[at], p.y[at], tx / l, ty / l));
            }
        }
    }
    // Ends by cell of JOIN_GAP px.
    let cell = |v: f64| (v / JOIN_GAP).floor() as i64;
    let mut grid: std::collections::BTreeMap<(i64, i64), Vec<u32>> = std::collections::BTreeMap::new();
    for (i, e) in ends.iter().enumerate() {
        grid.entry((cell(e.1), cell(e.2))).or_default().push(i as u32);
    }
    let mut parent: Vec<u32> = (0..n as u32).collect();
    let mut closed = vec![false; n];
    for (k, c) in edges.chains.iter().enumerate() {
        closed[k] = c.closed;
    }
    let mut links = std::collections::BTreeSet::new();
    for (i, a) in ends.iter().enumerate() {
        let mut best: Option<(f64, usize)> = None;
        for gy in cell(a.2) - 1..=cell(a.2) + 1 {
            for gx in cell(a.1) - 1..=cell(a.1) + 1 {
                for &j in grid.get(&(gx, gy)).map_or(&[][..], Vec::as_slice) {
                    let j = j as usize;
                    let b = &ends[j];
                    if j == i || (b.0 == a.0 && lengths[a.0 as usize] < 2.0 * JOIN_GAP) {
                        continue;
                    }
                    let (dx, dy) = (b.1 - a.1, b.2 - a.2);
                    let d = (dx * dx + dy * dy).sqrt();
                    // Facing tangents, the gap ahead of both ends.
                    let facing = -(a.3 * b.3 + a.4 * b.4);
                    let ahead = d < 1.0 || (dx * a.3 + dy * a.4 >= 0.0 && -(dx * b.3 + dy * b.4) >= 0.0);
                    let (ca, cb) = (contrasts[a.0 as usize], contrasts[b.0 as usize]);
                    let similar = ca.max(cb) <= JOIN_CONTRAST * ca.min(cb);
                    if d <= JOIN_GAP
                        && facing >= JOIN_COS
                        && ahead
                        && similar
                        && best.is_none_or(|(bd, _)| d < bd)
                    {
                        best = Some((d, j));
                    }
                }
            }
        }
        if let Some((_, j)) = best {
            links.insert((i.min(j), i.max(j)));
        }
    }
    // Each pair once, in order: a link within a group closes it.
    for (i, j) in links {
        let (ra, rb) = (find(&mut parent, ends[i].0), find(&mut parent, ends[j].0));
        if ra == rb {
            closed[ra as usize] = true;
        } else {
            let (lo, hi) = (ra.min(rb), ra.max(rb));
            parent[hi as usize] = lo;
            closed[lo as usize] |= closed[hi as usize];
        }
    }
    let mut total = vec![0.0f64; n];
    let mut root_closed = vec![false; n];
    let roots: Vec<u32> = (0..n as u32).map(|k| find(&mut parent, k)).collect();
    for k in 0..n {
        total[roots[k] as usize] += lengths[k];
        root_closed[roots[k] as usize] |= closed[k];
    }
    let group = (0..n)
        .map(|k| {
            let r = roots[k] as usize;
            if root_closed[r] { 2.0 * total[r] } else { total[r] }
        })
        .collect();
    let in_closed = (0..n).map(|k| root_closed[roots[k] as usize]).collect();
    (group, in_closed)
}

/// The surround energy of every point: the visible steps of the other chains' points in a square
/// of about `SURROUND` px around it, scaled to the disc's area.
fn surround(edges: &Edges, contrast: &[f64], width: u32, height: u32) -> Vec<f32> {
    let p = &edges.points;
    let (cw, ch) = (width.div_ceil(CELL) as usize, height.div_ceil(CELL) as usize);
    let cell_of = |i: usize| -> (usize, usize) {
        let cx = (p.x[i].max(0.0) / f64::from(CELL)) as usize;
        let cy = (p.y[i].max(0.0) / f64::from(CELL)) as usize;
        (cx.min(cw - 1), cy.min(ch - 1))
    };
    // Summed-area table over (cw + 1) × (ch + 1).
    let mut sat = vec![0.0f64; (cw + 1) * (ch + 1)];
    for (i, c) in contrast.iter().enumerate() {
        let (cx, cy) = cell_of(i);
        sat[(cy + 1) * (cw + 1) + cx + 1] += c;
    }
    for y in 1..=ch {
        for x in 1..=cw {
            sat[y * (cw + 1) + x] +=
                sat[(y - 1) * (cw + 1) + x] + sat[y * (cw + 1) + x - 1] - sat[(y - 1) * (cw + 1) + x - 1];
        }
    }
    let r = (SURROUND / f64::from(CELL)).round() as usize;
    let side = f64::from(CELL) * (2 * r + 1) as f64;
    let disc = std::f64::consts::PI * SURROUND * SURROUND / (side * side);
    let mut out = vec![0.0f32; p.len()];
    for c in &edges.chains {
        let (s, n) = (c.start as usize, c.len as usize);
        for j in 0..n {
            let i = s + j;
            let (cx, cy) = cell_of(i);
            let (x0, x1) = (cx.saturating_sub(r), (cx + r + 1).min(cw));
            let (y0, y1) = (cy.saturating_sub(r), (cy + r + 1).min(ch));
            let at = |x: usize, y: usize| sat[y * (cw + 1) + x];
            let mut sum = at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0);
            // Its own chain's points in the same square, nearby along the chain.
            let span = OWN_SPAN.min(n / 2);
            let mut own = 0.0;
            let mut seen = |q: usize| {
                let (qx, qy) = cell_of(q);
                if (x0..x1).contains(&qx) && (y0..y1).contains(&qy) {
                    own += contrast[q];
                }
            };
            seen(i);
            for d in 1..=span {
                if c.closed {
                    seen(s + (j + d) % n);
                    if 2 * d != n {
                        seen(s + (j + n - d) % n);
                    }
                } else {
                    if j + d < n {
                        seen(i + d);
                    }
                    if j >= d {
                        seen(i - d);
                    }
                }
            }
            sum = (sum - own).max(0.0);
            out[i] = (sum * disc) as f32;
        }
    }
    out
}

/// The second head/tail break of `values` (Jiang 2013): the mean of those above the mean.
fn head_tail(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let head: Vec<f64> = values.iter().copied().filter(|&v| v > mean).collect();
    if head.is_empty() { mean } else { head.iter().sum::<f64>() / head.len() as f64 }
}

fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let k = ((sorted.len() - 1) as f64 * q).round() as usize;
    sorted[k.min(sorted.len() - 1)]
}

/// The cues of the chains of `edges`, found on an image whose σ₀-smoothed Oklab planes are
/// `smoothed` (with its opacity `alpha` when transparent) and whose ¼ level is `coarse`.
pub fn measure(
    edges: &Edges,
    smoothed: &[Plane<f32>; 3],
    alpha: Option<&Plane<f32>>,
    coarse: &Coarse,
) -> Cues {
    let p = &edges.points;
    let (width, height) = (smoothed[0].width(), smoothed[0].height());
    let n = edges.chains.len();
    let diagonal = (f64::from(width) * f64::from(width) + f64::from(height) * f64::from(height)).sqrt();
    if n == 0 || width == 0 || height == 0 {
        return Cues {
            image: ImageCues {
                diagonal: diagonal as f32,
                c_tilde: CONTRAST_FLOOR as f32,
                ..ImageCues::default()
            },
            ..Cues::default()
        };
    }
    let contrast: Vec<f64> = (0..p.len()).map(|i| point_contrast(edges, i)).collect();
    let persists: Vec<bool> =
        (0..p.len()).map(|i| coarse.persists(p.x[i], p.y[i], p.nx[i], p.ny[i], contrast[i] as f32)).collect();
    let tail = Tail::new(smoothed, alpha);
    let log_tests = crate::detect::log10(n as f64);
    let mut lengths = vec![0.0f64; n];
    let mut chain_contrast = vec![0.0f64; n];
    let mut chains = vec![ChainCues::default(); n];
    let mut grads: Vec<f32> = Vec::new();
    for (k, c) in edges.chains.iter().enumerate() {
        let r = c.range();
        let mut l = 0.0;
        for i in r.start + 1..r.end {
            l += (sq(p.x[i] - p.x[i - 1]) + sq(p.y[i] - p.y[i - 1])).sqrt();
        }
        if c.closed && r.len() > 2 {
            let (a, b) = (r.start, r.end - 1);
            l += (sq(p.x[a] - p.x[b]) + sq(p.y[a] - p.y[b])).sqrt();
        }
        lengths[k] = l;
        chain_contrast[k] = r.clone().map(|i| contrast[i]).sum::<f64>() / r.len() as f64;
        // A contrario: μ the low quantile of the gradient along the chain, L / 2 samples.
        grads.clear();
        grads.extend(r.clone().map(|i| {
            let x = (p.x[i].max(0.0) as u32).min(width - 1);
            let y = (p.y[i].max(0.0) as u32).min(height - 1);
            gradient2(smoothed, alpha, x, y)
        }));
        grads.sort_unstable_by(f32::total_cmp);
        let mu2 = grads[(((grads.len() - 1) as f64) * NFA_QUANTILE).round() as usize];
        let h = tail.share(mu2);
        let significance = -log_tests - 0.5 * l * crate::detect::log10(h) - crate::detect::log10(EPSILON);
        let persisted = r.clone().filter(|&i| persists[i]).count();
        let mut blurs: Vec<f32> =
            r.clone().filter(|&i| !p.blur_raw[i].is_nan()).map(|i| p.sigma_b[i]).collect();
        blurs.sort_unstable_by(f32::total_cmp);
        chains[k] = ChainCues {
            length: l as f32,
            significance: significance as f32,
            persistence: persisted as f32 / r.len() as f32,
            contrast: chain_contrast[k] as f32,
            blur: (!blurs.is_empty()).then(|| blurs[blurs.len() / 2]),
            ..ChainCues::default()
        };
    }
    let (group, closes) = groups(edges, &lengths, &chain_contrast);
    let point_surround = surround(edges, &contrast, width, height);
    for (k, c) in edges.chains.iter().enumerate() {
        let r = c.range();
        let own = (2.0 * SURROUND * chain_contrast[k]).max(1e-9);
        let rho = r.clone().map(|i| f64::from(point_surround[i])).sum::<f64>() / (r.len() as f64 * own);
        chains[k].group = group[k] as f32;
        chains[k].closed = closes[k];
        chains[k].surround = rho as f32;
    }
    // The image's own distributions.
    let l_star = head_tail(&lengths);
    let mut sorted = chain_contrast.clone();
    sorted.sort_unstable_by(f64::total_cmp);
    let c_tilde = quantile(&sorted, 0.5).max(CONTRAST_FLOOR);
    let mut blurs: Vec<f64> = chains.iter().filter_map(|c| c.blur.map(f64::from)).collect();
    blurs.sort_unstable_by(f64::total_cmp);
    let (q25, q75) = (quantile(&blurs, 0.25), quantile(&blurs, 0.75));
    let spread = blurs.len() >= BLUR_MEASURED_MIN
        && blurs.len() as f64 >= BLUR_MEASURED_SHARE * n as f64
        && q75 - q25 >= SPREAD_MIN;
    Cues {
        chains,
        image: ImageCues {
            l_star: l_star as f32,
            c_tilde: c_tilde as f32,
            blur_quartiles: spread.then_some((q25 as f32, q75 as f32)),
            chains: n as u32,
            chains_per_mp: (n as f64 * 1e6 / (f64::from(width) * f64::from(height))) as f32,
            diagonal: diagonal as f32,
        },
        persists,
        surround: point_surround,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edges::{Chain, EdgePoints};
    use crate::synth::{Geom, Scene, Shape};

    /// Edges made of the polylines `lines` (closed or not), each of visible step 0.2.
    fn edges_of(lines: &[(Vec<(f64, f64)>, bool)]) -> Edges {
        let mut p = EdgePoints::default();
        let mut chains = Vec::new();
        for (k, (pts, closed)) in lines.iter().enumerate() {
            chains.push(Chain {
                start: p.len() as u32,
                len: pts.len() as u32,
                closed: *closed,
                spacing: 1.0,
                kappa_c: 1.0,
            });
            for &(x, y) in pts {
                p.x.push(x);
                p.y.push(y);
                p.nx.push(0.0);
                p.ny.push(1.0);
                p.contrast.push([0.2, 0.0, 0.0]);
                p.alpha.push(0.0);
                p.strength.push(1.0);
                p.sigma_b.push(0.0);
                p.sigma_loc.push(1.0);
                p.var_n.push(0.01);
                p.sigma_sys.push(0.0);
                p.rho.push(0.0);
                p.chain.push(k as u32);
                p.blur_raw.push(f32::NAN);
                p.localizer.push(crate::edges::Localizer::Devernay);
                p.flags.push(0);
            }
        }
        Edges { points: p, chains, ..Edges::default() }
    }

    fn group_of(lines: &[(Vec<(f64, f64)>, bool)]) -> (Vec<f64>, Vec<bool>) {
        let e = edges_of(lines);
        let lengths: Vec<f64> = lines.iter().map(|(l, _)| (l.len() - 1) as f64).collect();
        groups(&e, &lengths, &vec![0.2; lines.len()])
    }

    fn arc(cx: f64, cy: f64, r: f64, from: f64, to: f64, n: usize) -> Vec<(f64, f64)> {
        (0..=n)
            .map(|k| {
                let t = from + (to - from) * k as f64 / n as f64;
                (cx + r * crate::num::math::cos(t), cy + r * crate::num::math::sin(t))
            })
            .collect()
    }

    #[test]
    fn collinear_chains_across_a_gap_are_one_group() {
        let a: Vec<(f64, f64)> = (0..=20).map(|x| (f64::from(x), 10.0)).collect();
        let b: Vec<(f64, f64)> = (23..=43).map(|x| (f64::from(x), 10.0)).collect();
        // Perpendicular, its end 3 px from the gap: not a continuation.
        let c: Vec<(f64, f64)> = (0..=20).map(|y| (21.5, 13.0 + f64::from(y))).collect();
        let (g, closed) = group_of(&[(a, false), (b, false), (c, false)]);
        assert!((g[0] - 40.0).abs() < 1e-9 && (g[1] - 40.0).abs() < 1e-9, "{g:?}");
        assert!((g[2] - 20.0).abs() < 1e-9);
        assert!(!closed.iter().any(|&c| c));
    }

    #[test]
    fn a_ring_closes() {
        use std::f64::consts::PI;
        // Two half circles whose ends meet, and one circle open by a 2 px gap.
        let top = arc(50.0, 50.0, 30.0, 0.05, PI - 0.05, 60);
        let bottom = arc(50.0, 50.0, 30.0, PI + 0.05, 2.0 * PI - 0.05, 60);
        let open = arc(150.0, 50.0, 30.0, 0.04, 2.0 * PI - 0.04, 120);
        let line: Vec<(f64, f64)> = (0..=30).map(|x| (f64::from(x), 120.0)).collect();
        let (g, closed) = group_of(&[(top, false), (bottom, false), (open, false), (line, false)]);
        assert!(closed[0] && closed[1] && closed[2] && !closed[3], "{closed:?}");
        assert!((g[0] - 240.0).abs() < 1e-9 && (g[2] - 240.0).abs() < 1e-9, "{g:?}");
    }

    fn session(image: &crate::RgbaImage) -> crate::Session {
        crate::Session::new(image, &crate::Options::default(), &mut || 0.0).expect("session")
    }

    #[test]
    fn a_long_faint_outline_is_meaningful_and_noise_is_not() {
        // A faint disc on a calm, slightly noisy background.
        let mut sc = Scene::new(256, 192, [0.5, 0.5, 0.5]);
        sc.shapes.push(Shape::solid(Geom::Circle { center: (128.0, 96.0), r: 60.0 }, [0.56, 0.56, 0.56]));
        let noisy = crate::synth::degrade::noise(&sc.render(), 0.02, 7);
        let s = session(&crate::synth::quantize(&noisy));
        let cues = &s.cues;
        let longest =
            (0..cues.chains.len()).max_by(|&a, &b| cues.chains[a].length.total_cmp(&cues.chains[b].length));
        let longest = &cues.chains[longest.expect("chains")];
        assert!(longest.length > 100.0 && longest.significance > 0.0, "{longest:?}");
        // The short chains away from the outline are noise.
        let p = &s.edges.points;
        let off: Vec<&ChainCues> = s
            .edges
            .chains
            .iter()
            .zip(&cues.chains)
            .filter(|(c, _)| {
                let i = c.start as usize;
                let d = (sq(p.x[i] - 128.0) + sq(p.y[i] - 96.0)).sqrt();
                (d - 60.0).abs() > 6.0
            })
            .map(|(_, q)| q)
            .collect();
        let meaningful = off.iter().filter(|q| q.significance > 0.0).count();
        assert!(5 * meaningful <= off.len(), "{meaningful} of {} noise chains meaningful", off.len());
    }

    #[test]
    fn sharpness_spreads_only_with_a_sharp_part_and_a_blurred_part() {
        // Dots, sharp on the left half and blurred on the right (a depth of field).
        let (w, h) = (480u32, 360u32);
        let mut sc = Scene::new(w, h, [0.85, 0.85, 0.8]);
        for j in 0..9 {
            for i in 0..12 {
                let c = (20.0 + 40.0 * f64::from(i), 20.0 + 40.0 * f64::from(j));
                sc.shapes.push(Shape::solid(Geom::Circle { center: c, r: 10.0 }, [0.3, 0.4, 0.6]));
            }
        }
        let sharp = sc.render();
        let blurred = crate::synth::degrade::blur(&sharp, 2.5);
        let mut planes = sharp.clone();
        for c in 0..4 {
            for y in 0..h {
                for x in w / 2..w {
                    let k = (y * w + x) as usize;
                    planes[c].data_mut()[k] = blurred[c].data()[k];
                }
            }
        }
        let s = session(&crate::synth::quantize(&planes));
        let (q25, q75) = s.cues.image.blur_quartiles.expect("spread");
        assert!(q75 - q25 >= SPREAD_MIN as f32);
        // Uniformly blurred: no spread.
        let u = session(&crate::synth::quantize(&blurred));
        assert!(u.cues.image.blur_quartiles.is_none(), "{:?}", u.cues.image);
    }
}
