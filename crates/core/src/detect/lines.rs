//! Straight segments (docs/ALGORITHME.md §6.1): growth along the chains under the maximum
//! deviation of §3.4, weighted total least squares with covariances × `κ_c`, a contrario
//! validation on the 2×2-mask orientations, and fusion of the fragments of one edge.

use super::fit::{Line, Moments, Pt};
use super::{Ctx, lambda_mdl};
use crate::num::math::atan2;
use crate::num::special::log10_binomial_tail;

/// \[budget] Points of the seed of a growth, and fewest points of a segment candidate.
const SEED: usize = 5;
pub const MIN_POINTS: usize = 6;
/// \[taste] Largest detection gap (px) between two fragments of one edge, and the candidate windows of
/// the fusion (they only generate candidates, §3.4).
const MAX_GAP: f64 = 10.0;
const FUSE_ANGLE: f64 = 4.0 * std::f64::consts::PI / 180.0;
const FUSE_LATERAL: f64 = 2.0;

/// A straight segment of one or several chain pieces.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// Point ranges [start, end) in walk order.
    pub support: Vec<(u32, u32)>,
    pub moments: Moments,
    /// `κ_c` (the largest of its chains).
    pub kappa: f64,
    /// The line, oriented along the walk.
    pub line: Line,
    /// Unit normal of the canonical orientation (towards the brighter side, or the opposite
    /// when the fragment's own orientation is flipped against its colour pair).
    pub bright: Pt,
    /// Ends: projections of the first and last points.
    pub a: Pt,
    pub b: Pt,
    /// Points, aligned points, positions in detection gaps (counted as not aligned).
    pub n: u32,
    pub k: u32,
    pub gaps: u32,
    pub log_nfa: f64,
    /// Median √v of the points.
    pub sigma: f64,
}

impl Segment {
    pub fn length(&self) -> f64 {
        ((self.b.0 - self.a.0) * (self.b.0 - self.a.0) + (self.b.1 - self.a.1) * (self.b.1 - self.a.1)).sqrt()
    }

    /// var(φ) and var(offset at the centroid), × `κ_c` (§6.1).
    pub fn variances(&self) -> (f64, f64) {
        (self.kappa / self.line.spread.max(1e-12), self.kappa / self.line.w.max(1e-12))
    }

    /// Unit normal towards the brighter side.
    pub fn normal(&self) -> Pt {
        self.bright
    }

    pub fn points(&self) -> impl Iterator<Item = usize> + '_ {
        self.support.iter().flat_map(|&(a, b)| a as usize..b as usize)
    }

    /// Variance of the offset of the line at the point at abscissa `s` from the centroid, along
    /// the normal: `var_off` + s² `var_φ` (the hourglass of §6.1).
    pub fn offset_variance(&self, s: f64) -> f64 {
        let (vp, vo) = self.variances();
        vo + s * s * vp
    }
}

/// Build a segment from its support and moments; `None` if degenerate.
fn finish(ctx: &Ctx, support: Vec<(u32, u32)>, moments: Moments, gaps: u32) -> Option<Segment> {
    let line = moments.line()?;
    // Canonical orientation: the brighter side by the point normals, the sign fixed by the
    // colour pair (mean contrast and opacity step on a fixed axis). The walk of a chain keeps
    // the brighter side on one hand, but on a weak, noisy edge the orientation of a fragment can
    // flip with its contrast; fragments of one edge must agree for the fusion and the corners.
    let mut side = 0.0;
    let mut colour = 0.0;
    let mut kappa: f64 = 1.0;
    let mut n = 0u32;
    let p = &ctx.edges.points;
    for &(a, b) in &support {
        for i in a as usize..b as usize {
            let nn = ctx.normal(i);
            side += nn.0 * line.n().0 + nn.1 * line.n().1;
            let c = p.contrast[i];
            colour +=
                f64::from(c[0]) + 0.3 * f64::from(c[1]) + 0.1 * f64::from(c[2]) + 2.0 * f64::from(p.alpha[i]);
            kappa = kappa.max(ctx.kappa(i));
            n += 1;
        }
    }
    let bright = if side < 0.0 { (-line.n().0, -line.n().1) } else { line.n() };
    let normal = if colour < 0.0 { (-bright.0, -bright.1) } else { bright };
    // Walk convention of the chains: t = (−n_y, n_x).
    let mut line = line;
    line.t = (-normal.1, normal.0);
    // Alignment with the brighter side of each piece (one orientation per chain piece: within a
    // chain the normals agree, between fragments they may be flipped).
    let mut k = 0u32;
    for &(a, b) in &support {
        let side: f64 = (a as usize..b as usize)
            .map(|i| ctx.normal(i).0 * line.n().0 + ctx.normal(i).1 * line.n().1)
            .sum();
        let n = if side < 0.0 { (-line.n().0, -line.n().1) } else { line.n() };
        k += (a as usize..b as usize).filter(|&i| ctx.aligned(i, n)).count() as u32;
    }
    let log_nfa = 4.0 * ctx.log_n + log10_binomial_tail(n + gaps, k, ctx.p_align);
    let sigma = ctx.sigma_of(support.iter().flat_map(|&(a, b)| a as usize..b as usize));
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in support.iter().flat_map(|&(a, b)| a as usize..b as usize) {
        let q = ctx.pos(i);
        let s = (q.0 - line.c.0) * line.t.0 + (q.1 - line.c.1) * line.t.1;
        lo = lo.min(s);
        hi = hi.max(s);
    }
    let at = |s: f64| (line.c.0 + s * line.t.0, line.c.1 + s * line.t.1);
    let (a, b) = (at(lo), at(hi));
    Some(Segment { support, moments, kappa, line, bright: normal, a, b, n, k, gaps, log_nfa, sigma })
}

/// Grow segments along every chain (§6.1, point 1).
fn grow(ctx: &Ctx) -> Vec<Segment> {
    let mut out = Vec::new();
    for chain in &ctx.edges.chains {
        let r = chain.range();
        let n = r.len();
        let kappa = f64::from(chain.kappa_c).max(1.0);
        // A new point deviates from the current line by its own error and the line's, the
        // hourglass κ(1/W + s²/Σws²) at its abscissa s (§6.1): without the latter, a short line
        // extrapolated over a noisy edge stops growing long before its end.
        // Points explained already (a whole conic) are not grown over.
        let fits = |m: &Moments, i: usize, count: usize| {
            if ctx.used[i] {
                return false;
            }
            let Some(line) = m.line() else { return false };
            let q = ctx.pos(i);
            let d = line.distance(q);
            let s = (q.0 - line.c.0) * line.t.0 + (q.1 - line.c.1) * line.t.1;
            let var = 1.0 / ctx.w[i] + kappa * (1.0 / line.w + s * s / line.spread.max(1e-12));
            d * d <= ctx.z2(count, kappa) * var
        };
        let mut l = 0usize;
        let mut prev_end = 0usize;
        while l + SEED <= n {
            let mut m = Moments::default();
            for i in l..l + SEED {
                let p = ctx.pos(r.start + i);
                m.add(p.0, p.1, ctx.w[r.start + i]);
            }
            if !(l..l + SEED).all(|i| fits(&m, r.start + i, SEED)) {
                l += 1;
                continue;
            }
            let mut hi = l + SEED;
            while hi < n && fits(&m, r.start + hi, hi - l + 1) {
                let p = ctx.pos(r.start + hi);
                m.add(p.0, p.1, ctx.w[r.start + hi]);
                hi += 1;
            }
            let mut lo = l;
            while lo > prev_end && fits(&m, r.start + lo - 1, hi - lo + 1) {
                let p = ctx.pos(r.start + lo - 1);
                m.add(p.0, p.1, ctx.w[r.start + lo - 1]);
                lo -= 1;
            }
            // Trim the ends that the final line does not explain (the growth tested each point
            // against the line of the points before it).
            while hi - lo >= MIN_POINTS {
                let Some(line) = m.line() else { break };
                let bad = |i: usize| {
                    let q = ctx.pos(i);
                    let d = line.distance(q);
                    let s = (q.0 - line.c.0) * line.t.0 + (q.1 - line.c.1) * line.t.1;
                    let var = 1.0 / ctx.w[i] + kappa * (1.0 / line.w + s * s / line.spread.max(1e-12));
                    d * d > ctx.z2(hi - lo, kappa) * var
                };
                let (first, last) = (bad(r.start + lo), bad(r.start + hi - 1));
                if !first && !last {
                    break;
                }
                if first {
                    lo += 1;
                }
                if last {
                    hi -= 1;
                }
                m = Moments::default();
                for i in lo..hi {
                    let p = ctx.pos(r.start + i);
                    m.add(p.0, p.1, ctx.w[r.start + i]);
                }
            }
            if hi - lo >= MIN_POINTS
                && let Some(s) = finish(ctx, vec![((r.start + lo) as u32, (r.start + hi) as u32)], m, 0)
            {
                out.push(s);
            }
            prev_end = hi;
            l = hi;
        }
    }
    out
}

/// Mahalanobis distance of the (angle, offset) of two lines expressed at the same point `m`
/// (§6.1, point 4), Δθ in (−π, π].
fn line_distance(s1: &Segment, s2: &Segment, m: Pt) -> f64 {
    let at = |s: &Segment| {
        let d = (m.0 - s.line.c.0, m.1 - s.line.c.1);
        let along = d.0 * s.line.t.0 + d.1 * s.line.t.1;
        let offset = d.0 * s.line.n().0 + d.1 * s.line.n().1;
        let (vp, vo) = s.variances();
        // δ(φ) = n(φ)·(m − c): ∂δ/∂φ = −s.
        (offset, [[vp, -along * vp], [-along * vp, vo + along * along * vp]])
    };
    let (o1, c1) = at(s1);
    let (o2, c2) = at(s2);
    let cross = s1.line.t.0 * s2.line.t.1 - s1.line.t.1 * s2.line.t.0;
    let dot = s1.line.t.0 * s2.line.t.0 + s1.line.t.1 * s2.line.t.1;
    let dth = atan2(cross, dot);
    let s = [[c1[0][0] + c2[0][0], c1[0][1] + c2[0][1]], [c1[1][0] + c2[1][0], c1[1][1] + c2[1][1]]];
    let det = s[0][0] * s[1][1] - s[0][1] * s[1][0];
    if det <= 0.0 {
        return f64::INFINITY;
    }
    let d = [dth, o1 - o2];
    (d[0] * d[0] * s[1][1] - 2.0 * d[0] * d[1] * s[0][1] + d[1] * d[1] * s[0][0]) / det
}

/// Fuse the fragments of one edge separated by a detection gap (§6.1, point 4): candidates in
/// a grid of the segment starts, the §3.4 test on (θ, ρ) with Δk = 2, then the gap test
/// NFA(union) · tests < NFA(s₁) · NFA(s₂). Returns the segments and the number of fusions.
fn fuse(ctx: &mut Ctx, segs: Vec<Segment>) -> (Vec<Segment>, u32) {
    /// \[technique] Grid cell (px) of the search of fragments to fuse.
    const CELL: f64 = 16.0;
    let gw = (f64::from(ctx.width) / CELL).ceil() as i64 + 1;
    let gh = (f64::from(ctx.height) / CELL).ceil() as i64 + 1;
    let cell = |p: Pt| {
        ((p.0 / CELL).floor() as i64).clamp(0, gw - 1) + gw * ((p.1 / CELL).floor() as i64).clamp(0, gh - 1)
    };
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); (gw * gh) as usize];
    for (j, s) in segs.iter().enumerate() {
        grid[cell(s.a) as usize].push(j as u32);
    }
    // Candidate pairs (end of i, start of j), nearest first, capped per element.
    let mut pairs: Vec<(f64, u32, u32)> = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        let (cx, cy) = ((s.b.0 / CELL).floor() as i64, (s.b.1 / CELL).floor() as i64);
        let mut found: Vec<(f64, u32)> = Vec::new();
        for y in cy - 1..=cy + 1 {
            for x in cx - 1..=cx + 1 {
                if x < 0 || y < 0 || x >= gw || y >= gh {
                    continue;
                }
                for &j in &grid[(x + gw * y) as usize] {
                    if j as usize == i {
                        continue;
                    }
                    let o = &segs[j as usize];
                    let d = (o.a.0 - s.b.0, o.a.1 - s.b.1);
                    let along = d.0 * s.line.t.0 + d.1 * s.line.t.1;
                    let lateral = (d.0 * s.line.n().0 + d.1 * s.line.n().1).abs();
                    let cos = s.line.t.0 * o.line.t.0 + s.line.t.1 * o.line.t.1;
                    if (-2.0..=MAX_GAP).contains(&along)
                        && lateral <= FUSE_LATERAL
                        && cos >= crate::num::math::cos(FUSE_ANGLE)
                    {
                        found.push((along.abs(), j));
                    }
                }
            }
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        found.truncate(ctx.config.max_partners);
        pairs.extend(found.into_iter().map(|(d, j)| (d, i as u32, j)));
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let tests = pairs.len().max(1) as f64;
    // Groups of fragments: each original segment is the first and/or last of its group.
    let n = segs.len();
    let mut group: Vec<usize> = (0..n).collect();
    let first: Vec<usize> = (0..n).collect();
    let mut last: Vec<usize> = (0..n).collect();
    let mut merged: Vec<Option<Segment>> = segs.into_iter().map(Some).collect();
    let mut fusions = 0;
    for &(_, i, j) in &pairs {
        let (gi, gj) = (group[i as usize], group[j as usize]);
        if gi == gj || last[gi] != i as usize || first[gj] != j as usize || !ctx.may_test() {
            continue;
        }
        let (Some(s1), Some(s2)) = (merged[gi].as_ref(), merged[gj].as_ref()) else { continue };
        let m = (f64::midpoint(s1.b.0, s2.a.0), f64::midpoint(s1.b.1, s2.a.1));
        let d2 = line_distance(s1, s2, m);
        let union_len =
            ((s2.b.0 - s1.a.0) * (s2.b.0 - s1.a.0) + (s2.b.1 - s1.a.1) * (s2.b.1 - s1.a.1)).sqrt();
        let lambda = lambda_mdl(union_len, f64::midpoint(s1.sigma, s2.sigma));
        if d2 > 2.0 * lambda {
            continue;
        }
        let gap = ((s2.a.0 - s1.b.0) * s1.line.t.0 + (s2.a.1 - s1.b.1) * s1.line.t.1).max(0.0);
        let spacing = s1.length() / f64::from(s1.n.max(2) - 1);
        let gap_positions = (gap / spacing.max(0.5)).round() as u32;
        let mut support = s1.support.clone();
        support.extend_from_slice(&s2.support);
        let Some(u) = finish(ctx, support, s1.moments.merge(&s2.moments), s1.gaps + s2.gaps + gap_positions)
        else {
            continue;
        };
        if u.log_nfa + super::log10(tests) >= s1.log_nfa + s2.log_nfa {
            continue;
        }
        merged[gj] = None;
        merged[gi] = Some(u);
        for g in &mut group {
            if *g == gj {
                *g = gi;
            }
        }
        last[gi] = last[gj];
        fusions += 1;
    }
    (merged.into_iter().flatten().collect(), fusions)
}

/// Whether the points of `s` are better an arc than a line: the test of §3.4 with Δk = 1
/// (a tolerant growth on a noisy or compressed curve makes long chords).
fn curved(ctx: &Ctx, s: &Segment) -> bool {
    let pts: Vec<Pt> = s.points().map(|i| ctx.pos(i)).collect();
    let w: Vec<f64> = s.points().map(|i| ctx.w[i]).collect();
    let Some(init) = super::fit::hyper(&pts, &w) else { return false };
    let Some((_, j_circle)) = super::fit::refine_circle(&pts, &w, init, 1e4) else { return false };
    (s.line.j - j_circle) / s.kappa > lambda_mdl(s.length(), s.sigma)
}

/// Segments of the image: grown, fused, validated (NFA ≤ ε). Marks their points as used.
/// Returns the segments, the number grown and the number of fusions.
pub(crate) fn segments(ctx: &mut Ctx) -> (Vec<Segment>, u32, u32) {
    let grown = grow(ctx);
    let count = grown.len() as u32;
    let (fused, fusions) = fuse(ctx, grown);
    let mut kept: Vec<Segment> =
        fused.into_iter().filter(|s| s.log_nfa <= ctx.config.log_epsilon && !curved(ctx, s)).collect();
    kept.sort_by(|a, b| a.support[0].0.cmp(&b.support[0].0));
    for s in &kept {
        for &(a, b) in &s.support {
            for u in &mut ctx.used[a as usize..b as usize] {
                *u = true;
            }
        }
    }
    (kept, count, fusions)
}
