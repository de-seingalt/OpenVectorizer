//! Arcs, circles and ellipses (docs/ALGORITHME.md §6.4). What the segments and corners left of
//! each chain is cut into convex arcs at sharp turns and inflections. Each arc is fitted by a
//! circle (Hyper, then Levenberg–Marquardt in Chernov's parametrisation) and, when it turns by
//! at least 120°, by an ellipse (Halíř–Flusser with guards, refined on Eberly's distance); the
//! models are chosen by the test of §3.4 (line against circle Δk = 1, circle against ellipse
//! Δk = 2), the extent rules are conditioning guards, and a runs test on the residual signs
//! rejects a systematically wrong model. Arcs of one circle or ellipse cut by other shapes or
//! detection gaps are grouped à la Fornaciari: candidates from a grid of centres and of arc ends
//! (capped, §14.3), joint fit, the same test, union of the groups.

use super::fit::{
    Circle, Ellipse, Moments, Pt, circle_covariance, ellipse_foot, halir_flusser, hyper, invert,
    refine_circle, refine_ellipse,
};
use super::lines::Segment;
use super::{Ctx, lambda_mdl, z_sidak};
use crate::num::math::atan2;
use crate::num::special::log10_binomial_tail;
use crate::num::sq;

/// \[numeric] Fewest points of an arc; smallest turn of a free circle, of a free ellipse (§6.4).
const MIN_POINTS: usize = 8;
const MIN_CIRCLE_TURN: f64 = 25.0;
const MIN_ELLIPSE_TURN: f64 = 120.0;
/// \[taste] A turn of more than this over three points cuts an arc (a corner the segments missed).
const CORNER_TURN: f64 = 30.0;
/// \[numeric] Largest radius of a circle (px): beyond, the arc is a line.
const MAX_RADIUS: f64 = 1e4;

/// The model of a conic guide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Model {
    Circle(Circle),
    Ellipse(Ellipse),
}

impl Model {
    pub fn center(&self) -> Pt {
        match self {
            Model::Circle(c) => c.c,
            Model::Ellipse(e) => e.c,
        }
    }

    /// Signed distance (positive outside) and outward normal at `p`.
    pub fn foot(&self, p: Pt) -> (f64, Pt) {
        match self {
            Model::Circle(c) => {
                let d = (p.0 - c.c.0, p.1 - c.c.1);
                let l = (d.0 * d.0 + d.1 * d.1).sqrt().max(1e-12);
                (l - c.r, (d.0 / l, d.1 / l))
            }
            Model::Ellipse(e) => {
                let (d, _, n) = ellipse_foot(e, p);
                (d, n)
            }
        }
    }

    /// Number of shape parameters.
    pub fn dof(&self) -> usize {
        match self {
            Model::Circle(_) => 3,
            Model::Ellipse(_) => 5,
        }
    }
}

/// A circle or ellipse (or an arc of one) found on the chains.
#[derive(Debug, Clone, PartialEq)]
pub struct Conic {
    pub model: Model,
    /// Point ranges of its support.
    pub support: Vec<(u32, u32)>,
    /// Σ w d² and `κ_c`.
    pub j: f64,
    pub kappa: f64,
    /// Covariance of the parameters (cx, cy, r) or (cx, cy, a, b, angle), × `κ_c`, row-major.
    pub cov: Vec<f64>,
    /// Polar angle of the first point around the centre, and the signed sweep to the last
    /// (radians); `coverage` is the angle actually covered by points (≤ 2π).
    pub start: f64,
    pub sweep: f64,
    pub coverage: f64,
    /// +1 when the brighter side is outside.
    pub polarity: f64,
    pub n: u32,
    pub k: u32,
    pub log_nfa: f64,
    pub sigma: f64,
    /// Arcs grouped into this one (1 for a single arc).
    pub members: u32,
}

impl Conic {
    pub fn points(&self) -> impl Iterator<Item = usize> + '_ {
        self.support.iter().flat_map(|&(a, b)| a as usize..b as usize)
    }

    pub fn full(&self) -> bool {
        self.coverage >= 300f64.to_radians()
    }
}

fn turn(a: Pt, b: Pt) -> f64 {
    atan2(a.0 * b.1 - a.1 * b.0, a.0 * b.0 + a.1 * b.1)
}

/// Cut the runs of unused points of every chain into convex arcs (global indices).
fn pieces(ctx: &Ctx) -> Vec<Vec<u32>> {
    let mut out = Vec::new();
    for chain in &ctx.edges.chains {
        let r = chain.range();
        let n = r.len();
        if n < MIN_POINTS {
            continue;
        }
        // Walk order, starting after a used point on closed chains so no run wraps.
        let first_used = (0..n).find(|&k| ctx.used[r.start + k]);
        let order: Vec<usize> = match (chain.closed, first_used) {
            (true, Some(u)) => (1..=n).map(|k| r.start + (u + k) % n).collect(),
            _ => r.clone().collect(),
        };
        let mut run: Vec<u32> = Vec::new();
        let flush = |run: &mut Vec<u32>, out: &mut Vec<Vec<u32>>| {
            if run.len() >= MIN_POINTS {
                split(ctx, run, out);
            }
            run.clear();
        };
        for &i in &order {
            if ctx.used[i] {
                flush(&mut run, &mut out);
            } else {
                run.push(i as u32);
            }
        }
        flush(&mut run, &mut out);
    }
    out
}

/// Cut a run at sharp turns and inflections.
fn split(ctx: &Ctx, run: &[u32], out: &mut Vec<Vec<u32>>) {
    let n = run.len();
    let dth: Vec<f64> =
        (0..n - 1).map(|k| turn(ctx.normal(run[k] as usize), ctx.normal(run[k + 1] as usize))).collect();
    // Sign of the turning over a window of six steps, 0 under 2°.
    let floor = 2f64.to_radians();
    let sign: Vec<i8> = (0..n - 1)
        .map(|k| {
            let lo = k.saturating_sub(3);
            let hi = (k + 3).min(n - 1);
            let s: f64 = dth[lo..hi].iter().sum();
            if s > floor {
                1
            } else if s < -floor {
                -1
            } else {
                0
            }
        })
        .collect();
    let mut start = 0usize;
    let mut current = 0i8;
    for k in 0..n - 1 {
        let sharp = k >= 1
            && (dth[k - 1] + dth[k] + dth.get(k + 1).copied().unwrap_or(0.0)).abs()
                > CORNER_TURN.to_radians();
        let flips = sign[k] != 0 && current != 0 && sign[k] != current;
        if sharp || flips {
            if k + 1 - start >= MIN_POINTS {
                out.push(run[start..=k].to_vec());
            }
            start = k + 1;
            current = 0;
        }
        if sign[k] != 0 {
            current = sign[k];
        }
    }
    if n - start >= MIN_POINTS {
        out.push(run[start..].to_vec());
    }
}

/// Ranges of consecutive indices.
fn ranges(points: &[u32]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &i in points {
        match out.last_mut() {
            Some(r) if r.1 == i => r.1 += 1,
            _ => out.push((i, i + 1)),
        }
    }
    out
}

/// Angle covered by points around `c`, and the signed sweep from the first to the last.
fn coverage(pts: &[Pt], c: Pt) -> (f64, f64, f64) {
    let ang: Vec<f64> = pts.iter().map(|p| atan2(p.1 - c.1, p.0 - c.0)).collect();
    let mut sweep = 0.0;
    for k in 1..ang.len() {
        let mut d = ang[k] - ang[k - 1];
        while d > std::f64::consts::PI {
            d -= 2.0 * std::f64::consts::PI;
        }
        while d < -std::f64::consts::PI {
            d += 2.0 * std::f64::consts::PI;
        }
        sweep += d;
    }
    // Covered angle: 2π minus the largest empty gap between sorted angles.
    let mut sorted = ang.clone();
    sorted.sort_by(f64::total_cmp);
    let mut gap = sorted[0] + 2.0 * std::f64::consts::PI - sorted[sorted.len() - 1];
    for k in 1..sorted.len() {
        gap = gap.max(sorted[k] - sorted[k - 1]);
    }
    (ang[0], sweep, 2.0 * std::f64::consts::PI - gap)
}

/// Wald–Wolfowitz runs test on the residual signs, one point per `κ_c` (independent samples): z
/// of the number of runs; strongly negative when the residuals keep their sign.
fn runs_z(signs: &[bool], kappa: f64) -> f64 {
    let step = kappa.ceil().max(1.0) as usize;
    let s: Vec<bool> = signs.iter().step_by(step).copied().collect();
    let n = s.len() as f64;
    let pos = s.iter().filter(|&&b| b).count() as f64;
    let neg = n - pos;
    if pos == 0.0 || neg == 0.0 || n < 10.0 {
        return 0.0;
    }
    let runs = 1.0 + s.windows(2).filter(|w| w[0] != w[1]).count() as f64;
    let mu = 2.0 * pos * neg / n + 1.0;
    let var = (mu - 1.0) * (mu - 2.0) / (n - 1.0);
    if var <= 0.0 { 0.0 } else { (runs - mu) / var.sqrt() }
}

/// Fit a conic to `points` (global indices), with the model choice of §6.4. `None` when the
/// points are better a line, or fail the deviation or runs tests, or turn too little.
fn fit(ctx: &Ctx, points: &[u32], min_turn: f64) -> Option<Conic> {
    fit_trimmed(ctx, points, min_turn, TRIM_ROUNDS)
}

/// \[taste] Only arcs turning this much (degrees) are trimmed: well determined, the circle cut by other
/// shapes; shorter pieces near JPEG corners would take the corners' points.
const MIN_TRIMMED_TURN: f64 = 60.0;
/// \[budget] Rounds of end trimming.
const TRIM_ROUNDS: u32 = 3;

/// \[taste] Most points trimmed from each end of an arc whose ends stray (the corner where it meets
/// another edge bends the last points): a tenth of the arc, at least this many.
const MAX_END_TRIM: usize = 4;

/// [`fit`]; an arc whose only outliers are at its ends is fitted again without them, at most
/// `rounds` times.
fn fit_trimmed(ctx: &Ctx, points: &[u32], min_turn: f64, rounds: u32) -> Option<Conic> {
    let pts: Vec<Pt> = points.iter().map(|&i| ctx.pos(i as usize)).collect();
    let w: Vec<f64> = points.iter().map(|&i| ctx.w[i as usize]).collect();
    let kappa = points.iter().map(|&i| ctx.kappa(i as usize)).fold(1.0, f64::max);
    let sigma = ctx.sigma_of(points.iter().map(|&i| i as usize));
    let mut m = Moments::default();
    for (p, &wi) in pts.iter().zip(&w) {
        m.add(p.0, p.1, wi);
    }
    let j_line = m.line()?.j;
    let init = hyper(&pts, &w)?;
    let (circle, j_circle) = refine_circle(&pts, &w, init, MAX_RADIUS)?;
    let (start, sweep, cov_angle) = coverage(&pts, circle.c);
    if cov_angle < min_turn.to_radians() {
        return None;
    }
    let length = (sweep.abs() * circle.r).max(1.0);
    let lambda = lambda_mdl(length, sigma);
    if (j_line - j_circle) / kappa <= lambda {
        return None;
    }
    let z2 = sq(z_sidak(pts.len() as f64 / kappa, ctx.config.alpha));
    let within = |model: &Model| pts.iter().zip(&w).all(|(p, wi)| wi * sq(model.foot(*p).0) <= z2);
    let mut model = Model::Circle(circle);
    let mut j = j_circle;
    let mut cov: Vec<f64> = circle_covariance(&pts, &w, circle, kappa)?.iter().flatten().copied().collect();
    if cov_angle >= MIN_ELLIPSE_TURN.to_radians() {
        let start_e = halir_flusser(&pts, &w).unwrap_or(Ellipse {
            c: circle.c,
            a: circle.r * 1.01,
            b: circle.r,
            angle: 0.0,
        });
        let (e, j_e, jtj) = refine_ellipse(&pts, &w, start_e);
        let ellipse = Model::Ellipse(e);
        if (j_circle - j_e) / kappa > 2.0 * lambda && within(&ellipse) && e.a / e.b > 1.0 + 1e-6 {
            if let Some(inv) = invert(jtj) {
                cov = inv.iter().flatten().map(|v| v * kappa).collect();
            }
            model = ellipse;
            j = j_e;
        }
    }
    if !within(&model) {
        if rounds == 0 || cov_angle < MIN_TRIMMED_TURN.to_radians() {
            return None;
        }
        // Outliers only at the ends: trim them and fit again.
        let out = |k: usize| w[k] * sq(model.foot(pts[k]).0) > z2;
        let reach = MAX_END_TRIM.min(pts.len() / 4);
        let lo = (0..reach).rev().find(|&k| out(k)).map_or(0, |k| k + 1);
        let hi = (pts.len() - reach..pts.len()).find(|&k| out(k)).unwrap_or(pts.len());
        if hi <= lo || (lo..hi).any(out) || (lo == 0 && hi == pts.len()) {
            return None;
        }
        return fit_trimmed(ctx, &points[lo..hi], min_turn, rounds - 1);
    }
    let signs: Vec<bool> = pts.iter().map(|p| model.foot(*p).0 > 0.0).collect();
    if runs_z(&signs, kappa) < -z_sidak(pts.len() as f64 / kappa, ctx.config.alpha)
        && j / kappa > pts.len() as f64 / kappa
    {
        return None;
    }
    // Polarity and a contrario validation on the 2×2-mask orientations, with the orientation
    // of each chain piece (fragments of a weak edge may be flipped).
    let support = ranges(points);
    let mut side = 0.0;
    let mut k = 0u32;
    for &(a, b) in &support {
        let piece: Vec<(usize, Pt)> =
            (a as usize..b as usize).map(|i| (i, model.foot(ctx.pos(i)).1)).collect();
        let s: f64 = piece.iter().map(|&(i, nn)| nn.0 * ctx.normal(i).0 + nn.1 * ctx.normal(i).1).sum();
        side += s;
        let sign = if s >= 0.0 { 1.0 } else { -1.0 };
        k += piece.iter().filter(|&&(i, nn)| ctx.aligned(i, (sign * nn.0, sign * nn.1))).count() as u32;
    }
    let polarity = if side >= 0.0 { 1.0 } else { -1.0 };
    let n = points.len() as u32;
    let tests = if model.dof() == 3 { 5.0 } else { 7.0 };
    let log_nfa = tests * ctx.log_n + log10_binomial_tail(n, k, ctx.p_align);
    Some(Conic {
        model,
        support,
        j,
        kappa,
        cov,
        start,
        sweep,
        coverage: cov_angle,
        polarity,
        n,
        k,
        log_nfa,
        sigma,
        members: 1,
    })
}

/// Group the arcs of one circle or ellipse (Fornaciari 2014, simplified): candidates from a grid
/// of the centres and of the arc ends, capped per arc and in total (§14.3), the joint fit, the
/// §3.4 test with Δk = k₁ + k₂ − k, union of groups.
fn group(ctx: &mut Ctx, arcs: Vec<Conic>) -> (Vec<Conic>, u32) {
    /// \[technique] Grid cell (px) of the search of neighbouring arcs.
    const CELL: f64 = 8.0;
    let n = arcs.len();
    if n < 2 {
        return (arcs, 0);
    }
    let gw = (f64::from(ctx.width) / CELL).ceil() as i64 + 1;
    let gh = (f64::from(ctx.height) / CELL).ceil() as i64 + 1;
    let cell = |p: Pt| {
        (((p.0 / CELL).floor() as i64).clamp(0, gw - 1), ((p.1 / CELL).floor() as i64).clamp(0, gh - 1))
    };
    let mut centres: Vec<Vec<u32>> = vec![Vec::new(); (gw * gh) as usize];
    let mut ends: Vec<Vec<u32>> = vec![Vec::new(); (gw * gh) as usize];
    let end_points = |a: &Conic| {
        let f = a.support[0].0 as usize;
        let l = a.support.last().map_or(f, |r| r.1 as usize - 1);
        [ctx.pos(f), ctx.pos(l)]
    };
    for (k, a) in arcs.iter().enumerate() {
        let (x, y) = cell(a.model.center());
        centres[(x + gw * y) as usize].push(k as u32);
        for e in end_points(a) {
            let (x, y) = cell(e);
            ends[(x + gw * y) as usize].push(k as u32);
        }
    }
    let mut pairs: Vec<(f64, u32, u32)> = Vec::new();
    for (k, a) in arcs.iter().enumerate() {
        let mut found: Vec<(f64, u32)> = Vec::new();
        let c = a.model.center();
        let spread = (a.cov[0] + a.cov[4]).max(0.0).sqrt();
        let reach = ((3.0 * spread + 3.0) / CELL).ceil().min(8.0) as i64;
        let (cx, cy) = cell(c);
        let look =
            |grid: &Vec<Vec<u32>>, cx: i64, cy: i64, reach: i64, at: Pt, found: &mut Vec<(f64, u32)>| {
                for y in cy - reach..=cy + reach {
                    for x in cx - reach..=cx + reach {
                        if x < 0 || y < 0 || x >= gw || y >= gh {
                            continue;
                        }
                        for &o in &grid[(x + gw * y) as usize] {
                            if o as usize <= k || (arcs[o as usize].polarity > 0.0) != (a.polarity > 0.0) {
                                continue;
                            }
                            let oc = arcs[o as usize].model.center();
                            found.push((sq(oc.0 - at.0) + sq(oc.1 - at.1), o));
                        }
                    }
                }
            };
        look(&centres, cx, cy, reach, c, &mut found);
        for e in end_points(a) {
            let (ex, ey) = cell(e);
            look(&ends, ex, ey, 2, c, &mut found);
        }
        found.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        found.dedup_by_key(|f| f.1);
        found.truncate(ctx.config.max_partners);
        pairs.extend(found.into_iter().map(|(d, o)| (d, k as u32, o)));
    }
    pairs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let mut owner: Vec<usize> = (0..n).collect();
    let mut groups: Vec<Option<Conic>> = arcs.into_iter().map(Some).collect();
    let mut merges = 0;
    for (_, a, b) in pairs {
        let (ga, gb) = (owner[a as usize], owner[b as usize]);
        if ga == gb || !ctx.may_test() {
            continue;
        }
        let (Some(x), Some(y)) = (groups[ga].as_ref(), groups[gb].as_ref()) else { continue };
        // Cheap screen before the joint fit: a few points of each near the other's curve.
        let close = |from: &Conic, to: &Conic| {
            let n = to.n as usize;
            let step = (n / 8).max(1);
            let mut d: Vec<f64> =
                to.points().step_by(step).map(|i| from.model.foot(ctx.pos(i)).0.abs()).collect();
            d.sort_by(f64::total_cmp);
            d.get(d.len() / 2).is_some_and(|&m| m <= 3.0f64.max(0.35 * radius(&from.model)))
        };
        if !close(x, y) && !close(y, x) {
            continue;
        }
        let mut pts: Vec<u32> = x.points().chain(y.points()).map(|i| i as u32).collect();
        pts.sort_unstable();
        pts.dedup();
        let Some(mut u) = fit(ctx, &pts, MIN_CIRCLE_TURN) else { continue };
        let dk = (x.model.dof() + y.model.dof()).saturating_sub(u.model.dof()) as f64;
        let lambda = lambda_mdl((u.coverage * radius(&u.model)).max(1.0), u.sigma);
        if (u.j - x.j - y.j) / u.kappa > lambda * dk {
            continue;
        }
        u.members = x.members + y.members;
        groups[gb] = None;
        groups[ga] = Some(u);
        for o in &mut owner {
            if *o == gb {
                *o = ga;
            }
        }
        merges += 1;
    }
    (groups.into_iter().flatten().collect(), merges)
}

fn radius(m: &Model) -> f64 {
    match m {
        Model::Circle(c) => c.r,
        Model::Ellipse(e) => f64::midpoint(e.a, e.b),
    }
}

/// Fit conics to the runs of the chains not yet explained. Arcs that are meaningful on their own
/// and turn by at least `claim` (radians) claim their points at once, so that a compressed or
/// noisy circle is not cut into chords by the segments; the others stay candidates for the
/// grouping (a short arc may be the fillet of a corner).
pub(crate) fn find(ctx: &mut Ctx, claim: f64) -> Vec<Conic> {
    // Pieces whose normals turn by less than the smallest free circle are not fitted at all.
    let turns = |p: &[u32]| {
        let net: f64 = p.windows(2).map(|w| turn(ctx.normal(w[0] as usize), ctx.normal(w[1] as usize))).sum();
        net.abs() >= 0.8 * MIN_CIRCLE_TURN.to_radians()
    };
    let found: Vec<Conic> =
        pieces(ctx).iter().filter(|p| turns(p)).filter_map(|p| fit(ctx, p, MIN_CIRCLE_TURN)).collect();
    for c in found.iter().filter(|c| c.log_nfa <= ctx.config.log_epsilon && c.coverage >= claim) {
        for i in c.points() {
            ctx.used[i] = true;
        }
    }
    found
}

/// Drop the arcs found before the segments and corners that are mostly in the zone of a corner
/// (its fillet), or did not claim their points and are mostly explained by the segments.
pub(crate) fn forget_explained(ctx: &Ctx, found: &mut Vec<Conic>, claim: f64) {
    found.retain(|c| {
        let zone = c.points().filter(|&i| ctx.zone[i]).count();
        if 2 * zone >= c.n as usize {
            return false;
        }
        if c.log_nfa <= ctx.config.log_epsilon && c.coverage >= claim {
            return true;
        }
        let used = c.points().filter(|&i| ctx.used[i]).count();
        2 * used < c.n as usize
    });
}

/// Group the arcs and keep the meaningful ones (NFA ≤ ε). Returns them and the number of
/// groupings.
pub(crate) fn arcs(ctx: &mut Ctx, found: Vec<Conic>) -> (Vec<Conic>, u32) {
    let (grouped, merges) = group(ctx, found);
    let kept: Vec<Conic> = grouped.into_iter().filter(|c| c.log_nfa <= ctx.config.log_epsilon).collect();
    for c in &kept {
        for i in c.points() {
            ctx.used[i] = true;
        }
    }
    (kept, merges)
}

/// Segments that are pieces of a conic found elsewhere on their chain: the segment's points on
/// the conic (0 free parameter, "on guide", §10.2) against a free line (2 parameters, λ each).
/// Returns, per segment, the conic that absorbs it.
pub(crate) fn absorbed(ctx: &Ctx, segs: &[Segment], conics: &mut [Conic]) -> Vec<Option<usize>> {
    let mut out = vec![None; segs.len()];
    for (si, s) in segs.iter().enumerate() {
        let mid = (f64::midpoint(s.a.0, s.b.0), f64::midpoint(s.a.1, s.b.1));
        for (ci, c) in conics.iter().enumerate() {
            if c.model.foot(mid).0.abs() > 3.0 {
                continue;
            }
            let z2 = ctx.z2(s.n as usize, s.kappa);
            let mut j_on = 0.0;
            let mut ok = true;
            for i in s.points() {
                let d = c.model.foot(ctx.pos(i)).0;
                let e = ctx.w[i] * d * d;
                ok &= e <= z2;
                j_on += e;
            }
            let lambda = lambda_mdl(s.length(), s.sigma);
            if ok && j_on / s.kappa <= s.line.j / s.kappa + 2.0 * lambda {
                out[si] = Some(ci);
                break;
            }
        }
        if let Some(ci) = out[si] {
            conics[ci].support.extend_from_slice(&s.support);
            conics[ci].support.sort_unstable();
        }
    }
    out
}
