//! Stage F″ of the custom algorithm (docs/ALGORITHME.md §9): association of the region
//! boundaries with the sub-pixel edge points.
//!
//! The topology comes from the posterization (label map, shared boundaries), the geometry from
//! the edges measured on the raster. Each crack edge of a boundary run looks for an edge point
//! that explains it: close enough, with a compatible normal, and whose contrast is the colour
//! difference measured **locally** on both sides of the boundary (§9.2). A monotone dynamic
//! programme along the run keeps the matches in order. The run is then cut into sub-pieces of
//! one status (§9.3): **real edge** (matched) or **posterization edge** (the rest, typically
//! the limit between two bands of a gradient).

use crate::RgbaImage;
use crate::analysis::Analysis;
use crate::edges::{EdgePoints, Edges};
use crate::num::sq;
use crate::raster::oklab::linear_lut;

/// \[technique] No edge point.
pub const NONE: u32 = u32::MAX;

/// \[probability] χ²₃ at 99 %: compatibility of the contrast of an edge point with the local colour
/// difference (§9.2, condition 3).
const CHI2_3_99: f64 = 11.34;
/// \[theory] A coverage point (§9.1) is itself within about half a pixel of the boundary it stands for
/// (its shift is clamped, and without anti-aliasing it sits on the crack): added to the
/// distance gate of §9.2, condition 1.
const FALLBACK_SLACK: f64 = 0.5;
/// \[budget] The distance gate never exceeds this (px): it bounds the search window.
const MAX_GATE: f64 = 3.0;
/// \[taste] An edge point is a candidate of the crack edges whose point is this close along the
/// boundary (px): each edge point answers for its own stretch.
const ALONG_GATE: f64 = 0.75;
/// \[theory] Standard deviation of the direction of the boundary (radians), from the chord over
/// ±[`TANGENT_SPAN`] coverage points about a quarter of a pixel off (§9.2, condition 2).
const BOUNDARY_ANGLE_SIGMA: f64 = 0.12;
const TANGENT_SPAN: usize = 3;
/// \[calibration] Relative error of the contrast of an edge point against the local colour difference, both
/// read off a blurred profile (measured: see docs §9.2), and the perceptual floor (§5.4): they
/// widen the covariance of the Mahalanobis test, which the noise alone would make absurdly
/// strict on a clean image.
const CONTRAST_REL_SIGMA: f64 = 0.12;
const CONTRAST_FLOOR: f64 = 0.02;
/// \[taste] Depth of the band of source pixels that gives the local colour of one side (§9.2).
const BAND_DEPTH: i64 = 3;
/// \[theory] Width of the band along the image frame, in σ₀, where the edges are measured on the
/// mirrored image.
const FRAME_MARGIN: f64 = 3.0;
/// \[calibration] The detector does not resolve both flanks of a zone at most this thick (px) across the
/// boundary: measured, the edge pairs of straight strokes are found from 2 px on, but the
/// tapering tip of a pointed shape loses its points up to about 3 px.
const UNRESOLVED_ZONE: i64 = 3;
/// \[taste] A zone at most this thick (px) along the normal may be a stroke or a mixing band.
const THIN_ZONE: i64 = 2;
/// \[calibration] Smallest share of the colour difference that the flank edges of a stroke that thin keep
/// (measured on 1 px strokes: 58 %; 76 % at 1.5 px, 88 % at 2 px).
const THIN_ATTENUATION: f64 = 0.5;
/// \[budget] Candidates kept per crack edge.
const MAX_CANDIDATES: usize = 3;
/// \[theory] Cost of leaving a crack edge unmatched; a candidate costs (distance / gate)² < 1.
const UNMATCHED_COST: f64 = 1.0;
/// \[taste] Two consecutive matches may step back along the boundary by at most this (px)...
const MONOTONE_SLACK: f64 = 0.25;
/// \[taste] ... and must be this close (px): farther, they are on two different edges.
const MAX_JUMP: f64 = 3.0;
/// \[taste] Opacity step from which an edge point is the edge of a transparent zone.
const ALPHA_STEP: f32 = 0.25;
/// \[calibration] Next to a junction, a corner or a crossing the edge detector is blind over about its
/// window: unmatched stretches up to this many scales `2σ_loc + σ_b` are absorbed (§9.3 gives
/// 1; docs §9.3).
const ABSORB_SCALES: f64 = 2.0;

/// A mean Oklab colour and the noise covariance of that mean.
type Colour = ([f64; 3], [[f64; 3]; 3]);
/// The local colour alternatives of one side of a crack edge, and whether its zone is thin.
type Side = ([Option<Colour>; 2], bool);

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// One crack edge of a boundary run: its coverage point (§9.1) and the pixels on both sides.
#[derive(Debug, Clone, Copy)]
pub struct Crack {
    pub p: (f64, f64),
    /// Pixel of zone A, and pixel of zone B across the crack (may be outside the image).
    pub a: (i64, i64),
    pub b: (i64, i64),
}

/// The zones of the image: one id per pixel, `NONE` for transparent pixels.
#[derive(Debug, Clone, Copy)]
pub struct Zones<'a> {
    pub w: i64,
    pub h: i64,
    pub comp: &'a [u32],
}

impl Zones<'_> {
    fn at(&self, p: (i64, i64)) -> Option<u32> {
        (p.0 >= 0 && p.1 >= 0 && p.0 < self.w && p.1 < self.h)
            .then(|| self.comp[(p.1 * self.w + p.0) as usize])
    }
}

/// Status of a run after the association.
#[derive(Debug, Clone, Default)]
pub struct RunStatus {
    /// Edge point matched to each crack edge ([`NONE`] if none).
    pub matched: Vec<u32>,
    /// Status of each crack edge once the short sub-pieces are absorbed: `true` on a real edge.
    pub real: Vec<bool>,
}

impl RunStatus {
    /// Sub-pieces of one status: (first crack, one past the last, real?).
    pub fn pieces(&self) -> Vec<(usize, usize, bool)> {
        let mut out: Vec<(usize, usize, bool)> = Vec::new();
        for (i, &r) in self.real.iter().enumerate() {
            match out.last_mut() {
                Some(last) if last.2 == r => last.1 = i + 1,
                _ => out.push((i, i + 1, r)),
            }
        }
        out
    }

    /// Share of the crack edges on a real edge.
    pub fn real_share(&self) -> f64 {
        self.real.iter().filter(|&&r| r).count() as f64 / self.real.len().max(1) as f64
    }
}

/// What a crack edge separates.
#[derive(Clone, Copy, PartialEq)]
enum Sides {
    /// The image frame: nothing to match, the boundary is where the image ends.
    Frame,
    /// A zone and transparency.
    Alpha,
    Colours,
}

#[derive(Clone, Copy)]
struct Candidate {
    point: u32,
    cost: f64,
}

/// The edge points of an image, indexed by pixel, and what the matching needs from the raster.
#[derive(Debug)]
pub struct Association<'a> {
    edges: &'a Edges,
    analysis: &'a Analysis,
    image: &'a RgbaImage,
    /// Points sorted by (row, column); `row_start[y]` is the first one of row y.
    row_start: Vec<u32>,
    order: Vec<u32>,
    columns: Vec<u32>,
}

impl<'a> Association<'a> {
    /// `image` is the source the edges were detected on (not the denoised one, §4.3).
    pub fn new(image: &'a RgbaImage, analysis: &'a Analysis, edges: &'a Edges) -> Self {
        let (w, h) = (image.width(), image.height());
        let pts = &edges.points;
        let pixel = |i: usize| {
            let x = (pts.x[i].max(0.0) as u32).min(w - 1);
            let y = (pts.y[i].max(0.0) as u32).min(h - 1);
            (y, x)
        };
        let mut order: Vec<u32> = (0..pts.len() as u32).collect();
        order.sort_by_key(|&i| (pixel(i as usize), i));
        let mut row_start = vec![0u32; h as usize + 1];
        for &i in &order {
            row_start[pixel(i as usize).0 as usize + 1] += 1;
        }
        for y in 0..h as usize {
            row_start[y + 1] += row_start[y];
        }
        let columns = order.iter().map(|&i| pixel(i as usize).1).collect();
        Association { edges, analysis, image, row_start, order, columns }
    }

    /// The edge points being matched.
    pub fn edges(&self) -> &'a Edges {
        self.edges
    }

    /// Edge points whose pixel is within `r` pixels of pixel (x, y), in a fixed order.
    fn near(&self, x: i64, y: i64, r: i64, mut f: impl FnMut(u32)) {
        let h = i64::from(self.image.height());
        for yy in (y - r).max(0)..=(y + r).min(h - 1) {
            let (a, b) = (self.row_start[yy as usize] as usize, self.row_start[yy as usize + 1] as usize);
            let row = &self.columns[a..b];
            let lo = row.partition_point(|&c| i64::from(c) < x - r);
            let hi = row.partition_point(|&c| i64::from(c) <= x + r);
            for &i in &self.order[a + lo..a + hi] {
                f(i);
            }
        }
    }

    /// Local colour of the side of pixel `p` (away from pixel `other`), as up to two
    /// alternatives, each a mean Oklab colour with the noise covariance of that mean (§9.2).
    ///
    /// The first is the band of `p`'s zone behind `p`. The pixel next to the boundary is a mix
    /// of both sides: it only answers when the zone is one pixel thick there. When the zone is
    /// at most [`THIN_ZONE`] pixels thick, it may be a stroke or a mixing band of the edge
    /// (anti-aliasing or blur given a palette colour of its own, §8.2): the colour beyond it is
    /// then the second alternative.
    fn local_colours(&self, zones: &Zones, p: (i64, i64), other: (i64, i64)) -> Side {
        let step = (p.0 - other.0, p.1 - other.1);
        let id = zones.at(p);
        if id.is_none() || id == Some(NONE) {
            return ([None, None], false);
        }
        let own = self.band(zones, p, step, 1, BAND_DEPTH).or_else(|| self.band(zones, p, step, 0, 0));
        let depth = (1..=THIN_ZONE).find(|&k| zones.at((p.0 + k * step.0, p.1 + k * step.1)) != id);
        let beyond = depth.and_then(|d| {
            let q = (p.0 + d * step.0, p.1 + d * step.1);
            matches!(zones.at(q), Some(z) if z != NONE)
                .then(|| self.band(zones, q, step, 0, BAND_DEPTH - 1))
                .flatten()
        });
        ([own, beyond], depth.is_some())
    }

    /// Mean colour of the pixels `p + k·step`, k = `from..=to`, while they stay in `p`'s zone.
    fn band(&self, zones: &Zones, p: (i64, i64), step: (i64, i64), from: i64, to: i64) -> Option<Colour> {
        let id = zones.at(p);
        let mut sum = [0.0f64; 3];
        let mut n = 0.0;
        let mut last = p;
        for k in from..=to {
            let q = (p.0 + k * step.0, p.1 + k * step.1);
            if zones.at(q) != id {
                break;
            }
            for (c, s) in sum.iter_mut().enumerate() {
                *s += f64::from(self.analysis.oklab[c].get(q.0 as u32, q.1 as u32));
            }
            n += 1.0;
            last = q;
        }
        if n == 0.0 {
            return None;
        }
        let i = (last.1 as usize * self.image.width() as usize + last.0 as usize) * 4;
        let px = &self.image.data()[i..i + 3];
        let lut = linear_lut();
        let rgb = [0, 1, 2].map(|c| f64::from(lut[px[c] as usize]));
        let mut cov = self.analysis.noise.oklab_covariance(rgb, last.0 as f64 + 0.5, last.1 as f64 + 0.5);
        for row in &mut cov {
            for v in row {
                *v /= n;
            }
        }
        Some((sum.map(|s| s / n), cov))
    }

    /// Associate one run. `cracks` are its crack edges in order; `closed` if the run is a loop.
    pub fn run(&self, zones: &Zones, cracks: &[Crack], closed: bool) -> RunStatus {
        let n = cracks.len();
        let pts = &self.edges.points;
        let mut sides = Vec::with_capacity(n);
        let mut candidates: Vec<[Option<Candidate>; MAX_CANDIDATES]> = Vec::with_capacity(n);
        let mut tangents = Vec::with_capacity(n);
        for (i, crack) in cracks.iter().enumerate() {
            let (za, zb) = (zones.at(crack.a), zones.at(crack.b));
            let kind = match (za, zb) {
                (None, _) | (_, None) => Sides::Frame,
                (Some(NONE), _) | (_, Some(NONE)) => Sides::Alpha,
                _ => Sides::Colours,
            };
            sides.push(kind);
            // Direction of the boundary: the chord over a few coverage points.
            let at = |k: i64| {
                let j = i as i64 + k;
                let j = if closed { j.rem_euclid(n as i64) } else { j.clamp(0, n as i64 - 1) };
                cracks[j as usize].p
            };
            let (p0, p1) = (at(-(TANGENT_SPAN as i64)), at(TANGENT_SPAN as i64));
            let axis = ((crack.b.0 - crack.a.0) as f64, (crack.b.1 - crack.a.1) as f64);
            let (mut tx, mut ty) = (p1.0 - p0.0, p1.1 - p0.1);
            let len = (tx * tx + ty * ty).sqrt();
            if len < 0.5 {
                // Degenerate chord (a run of one or two cracks): the crack's own direction.
                (tx, ty) = (-axis.1, axis.0);
            } else {
                (tx, ty) = (tx / len, ty / len);
            }
            // Normal towards zone B.
            let (mut nx, mut ny) = (-ty, tx);
            if nx * axis.0 + ny * axis.1 < 0.0 {
                (nx, ny) = (-nx, -ny);
            }
            tangents.push((tx, ty));
            let mut found = [None; MAX_CANDIDATES];
            if kind != Sides::Frame {
                self.candidates(zones, crack, kind, (tx, ty), (nx, ny), &mut found);
            }
            candidates.push(found);
        }

        let matched = monotone(pts, &candidates, &tangents);

        // Sub-pieces: the frame is a real edge by definition. Close to the frame the edges
        // are measured on a mirrored image (normals turned, points missing), and the detector
        // does not resolve the two flanks of a zone thinner than its window (the tip of a
        // pointed shape): an unmatched crack edge there takes the status of its neighbours.
        let (w, h) = (f64::from(self.image.width()), f64::from(self.image.height()));
        let margin = FRAME_MARGIN * self.analysis.sigma0;
        let known: Vec<Option<bool>> = (0..n)
            .map(|i| {
                let (x, y) = cracks[i].p;
                let near_frame = x.min(y).min(w - x).min(h - y) < margin;
                if matched[i] != NONE || sides[i] == Sides::Frame {
                    Some(true)
                } else if near_frame || thin(zones, &cracks[i]) {
                    None
                } else {
                    Some(false)
                }
            })
            .collect();
        let mut real = fill_unknown(&known, closed);
        let mut scale = (0.0, 0.0);
        for &q in matched.iter().filter(|&&q| q != NONE) {
            scale.0 += 2.0 * f64::from(pts.sigma_loc[q as usize]) + f64::from(pts.sigma_b[q as usize]);
            scale.1 += 1.0;
        }
        if scale.1 > 0.0 {
            absorb(&mut real, cracks, ABSORB_SCALES * scale.0 / scale.1, closed);
        }
        RunStatus { matched, real }
    }

    /// The best edge points for one crack edge (§9.2).
    fn candidates(
        &self,
        zones: &Zones,
        crack: &Crack,
        kind: Sides,
        t: (f64, f64),
        n: (f64, f64),
        found: &mut [Option<Candidate>; MAX_CANDIDATES],
    ) {
        let pts = &self.edges.points;
        // Local colours are only read once a point passes the geometric conditions.
        let mut colours: Option<(Side, Side)> = None;
        let (px, py) = (crack.p.0.floor() as i64, crack.p.1.floor() as i64);
        self.near(px, py, MAX_GATE as i64, |q| {
            let i = q as usize;
            let (dx, dy) = (pts.x[i] - crack.p.0, pts.y[i] - crack.p.1);
            let along = dx * t.0 + dy * t.1;
            let across = dx * n.0 + dy * n.1;
            if along.abs() > ALONG_GATE {
                return;
            }
            // 1. Distance.
            let gate = (2.0 * f64::from(pts.sigma_loc[i])
                + f64::from(pts.sigma_b[i])
                + 3.0 * pts.variance(i).sqrt()
                + FALLBACK_SLACK)
                .min(MAX_GATE);
            if across.abs() >= gate {
                return;
            }
            // 2. Normal (the sense A → B is judged with the contrast, below).
            let dot = f64::from(pts.nx[i]) * n.0 + f64::from(pts.ny[i]) * n.1;
            let strength = f64::from(pts.strength[i]).max(1.0);
            let sigma2 = sq(BOUNDARY_ANGLE_SIGMA) + 1.0 / sq(strength);
            // |angle| < 3σ, compared on the sines.
            let limit = 3.0 * sigma2.sqrt();
            let sin2 = (1.0 - dot * dot).max(0.0);
            if limit < std::f64::consts::FRAC_PI_2 && sin2 > sq(crate::num::math::sin(limit)) {
                return;
            }
            let sense = if dot >= 0.0 { 1.0 } else { -1.0 };
            // 3. Contrast.
            match kind {
                Sides::Alpha => {
                    // The normal of an alpha edge points to the opaque side. A point without
                    // an opacity step (transparency the detection did not model, or a colour
                    // edge right at the border of an opaque shape) has no known sense: the
                    // edge of a transparent zone is not a gradient band, any edge point there
                    // explains it.
                    let b_opaque = zones.at(crack.b) != Some(NONE);
                    if pts.alpha[i] >= ALPHA_STEP && (sense > 0.0) != b_opaque {
                        return;
                    }
                }
                Sides::Colours
                    if pts.alpha[i] >= ALPHA_STEP && opacity_step(self.image, crack) * sense > 0.0 =>
                {
                    // An opacity edge between two zones of different opacity (the
                    // semi-transparent rim of a blurred shape): the colours do not tell it.
                }
                Sides::Colours => {
                    let sides = colours.get_or_insert_with(|| {
                        (
                            self.local_colours(zones, crack.a, crack.b),
                            self.local_colours(zones, crack.b, crack.a),
                        )
                    });
                    let delta = pts.contrast[i].map(|v| f64::from(v) * sense);
                    let ((a_side, a_thin), (b_side, b_thin)) = &*sides;
                    // Next to a thin zone the localisation window spans both flanks of the
                    // stroke: the contrast of each flank edge is attenuated (§9.2).
                    let lowest = if *a_thin || *b_thin { THIN_ATTENUATION } else { 1.0 };
                    let compatible = |(ca, sa): &Colour, (cb, sb): &Colour| {
                        let full = [0, 1, 2].map(|c| cb[c] - ca[c]);
                        let along =
                            (0..3).map(|c| delta[c] * full[c]).sum::<f64>() / sq(norm(full)).max(1e-12);
                        let gain = along.clamp(lowest, 1.0);
                        let diff = full.map(|v| v * gain);
                        let size = norm(diff).max(norm(delta));
                        let iso =
                            sq(norm(delta) / strength) + sq(CONTRAST_REL_SIGMA * size) + sq(CONTRAST_FLOOR);
                        let mut s = [[0.0; 3]; 3];
                        for r in 0..3 {
                            for c in 0..3 {
                                s[r][c] = sa[r][c] + sb[r][c];
                            }
                            s[r][r] += iso;
                        }
                        mahalanobis(&s, [0, 1, 2].map(|c| delta[c] - diff[c])) <= CHI2_3_99
                    };
                    let any = a_side
                        .iter()
                        .flatten()
                        .any(|ca| b_side.iter().flatten().any(|cb| compatible(ca, cb)));
                    if !any {
                        return;
                    }
                }
                Sides::Frame => return,
            }
            let cost = sq(across / gate) + 0.01 * sq(along);
            insert(found, Candidate { point: q, cost });
        });
    }
}

/// Whether the zone on either side of a crack edge is at most [`UNRESOLVED_ZONE`] pixels
/// thick across it.
fn thin(zones: &Zones, crack: &Crack) -> bool {
    let side = |p: (i64, i64), other: (i64, i64)| {
        let step = (p.0 - other.0, p.1 - other.1);
        let id = zones.at(p);
        id.is_some_and(|z| z != NONE)
            && (1..=UNRESOLVED_ZONE).any(|k| zones.at((p.0 + k * step.0, p.1 + k * step.1)) != id)
    };
    side(crack.a, crack.b) || side(crack.b, crack.a)
}

/// Opacity of pixel `b` of a crack edge minus that of pixel `a` (both inside the image).
fn opacity_step(image: &RgbaImage, crack: &Crack) -> f64 {
    let alpha = |p: (i64, i64)| {
        f64::from(image.data()[(p.1 as usize * image.width() as usize + p.0 as usize) * 4 + 3])
    };
    (alpha(crack.b) - alpha(crack.a)) / 255.0
}

/// Status of each crack edge, the unknown ones taking that of their known neighbours: real if
/// either is. A run with no known crack edge has no edge evidence at all: posterization.
fn fill_unknown(known: &[Option<bool>], closed: bool) -> Vec<bool> {
    let n = known.len();
    // The nearest known status before each crack edge (around the loop if closed), then after.
    let nearest = |order: &mut dyn Iterator<Item = usize>, start: Option<bool>| {
        let mut out = vec![None; n];
        let mut last = start;
        for i in order {
            match known[i] {
                Some(k) => last = Some(k),
                None => out[i] = last,
            }
        }
        out
    };
    let wrap =
        |mut it: Box<dyn Iterator<Item = usize>>| if closed { it.find_map(|i| known[i]) } else { None };
    let before = nearest(&mut (0..n), wrap(Box::new((0..n).rev())));
    let after = nearest(&mut (0..n).rev(), wrap(Box::new(0..n)));
    (0..n)
        .map(|i| match (known[i], before[i], after[i]) {
            (Some(k), _, _) => k,
            (None, Some(a), Some(b)) => a || b,
            (None, Some(a), None) | (None, None, Some(a)) => a,
            (None, None, None) => false,
        })
        .collect()
}

/// Monotone matching along a run (Viterbi over the crack edges; state = one of the candidates
/// of the crack edge, or none): consecutive matches may not step back along the boundary nor
/// jump to another edge. Returns the point matched to each crack edge ([`NONE`] if none).
fn monotone(
    pts: &EdgePoints,
    candidates: &[[Option<Candidate>; MAX_CANDIDATES]],
    tangents: &[(f64, f64)],
) -> Vec<u32> {
    /// \[technique] Slots of the dynamic programming: the candidates and "unmatched".
    const S: usize = MAX_CANDIDATES + 1;
    let n = candidates.len();
    let mut cost = vec![[f64::INFINITY; S]; n];
    let mut back = vec![[0u8; S]; n];
    let state_cost = |i: usize, s: usize| {
        if s == MAX_CANDIDATES { UNMATCHED_COST } else { candidates[i][s].map_or(f64::INFINITY, |c| c.cost) }
    };
    let pos = |c: Candidate| (pts.x[c.point as usize], pts.y[c.point as usize]);
    for i in 0..n {
        for s in 0..S {
            let own = state_cost(i, s);
            if !own.is_finite() {
                continue;
            }
            if i == 0 {
                cost[0][s] = own;
                continue;
            }
            let mut best = (f64::INFINITY, 0u8);
            for (prev, &before) in cost[i - 1].iter().enumerate() {
                if !before.is_finite() {
                    continue;
                }
                if let (Some(c), Some(Some(pc))) =
                    (candidates[i].get(s).copied().flatten(), candidates[i - 1].get(prev))
                {
                    let (q, pq) = (pos(c), pos(*pc));
                    let (dx, dy) = (q.0 - pq.0, q.1 - pq.1);
                    let t = tangents[i];
                    if dx * t.0 + dy * t.1 < -MONOTONE_SLACK || dx * dx + dy * dy > sq(MAX_JUMP) {
                        continue;
                    }
                }
                if before < best.0 {
                    best = (before, prev as u8);
                }
            }
            cost[i][s] = best.0 + own;
            back[i][s] = best.1;
        }
    }
    let mut matched = vec![NONE; n];
    if n > 0 {
        let mut s =
            (0..S).min_by(|&a, &b| cost[n - 1][a].total_cmp(&cost[n - 1][b])).unwrap_or(MAX_CANDIDATES);
        for i in (0..n).rev() {
            if let Some(Some(c)) = candidates[i].get(s) {
                matched[i] = c.point;
            }
            s = back[i][s] as usize;
        }
    }
    matched
}

/// Keep the cheapest candidates, in order of cost then of point index.
fn insert(found: &mut [Option<Candidate>; MAX_CANDIDATES], new: Candidate) {
    let mut new = Some(new);
    for slot in found.iter_mut() {
        let better = match (*slot, new) {
            (_, None) => break,
            (None, Some(_)) => true,
            (Some(old), Some(n)) => (n.cost, n.point) < (old.cost, old.point),
        };
        if better {
            std::mem::swap(slot, &mut new);
        }
    }
}

/// mᵀ S⁻¹ m for a symmetric positive definite 3 × 3 matrix (adjugate; `INFINITY` if singular).
fn mahalanobis(s: &[[f64; 3]; 3], m: [f64; 3]) -> f64 {
    let c = [
        [
            s[1][1] * s[2][2] - s[1][2] * s[2][1],
            s[0][2] * s[2][1] - s[0][1] * s[2][2],
            s[0][1] * s[1][2] - s[0][2] * s[1][1],
        ],
        [
            s[1][2] * s[2][0] - s[1][0] * s[2][2],
            s[0][0] * s[2][2] - s[0][2] * s[2][0],
            s[0][2] * s[1][0] - s[0][0] * s[1][2],
        ],
        [
            s[1][0] * s[2][1] - s[1][1] * s[2][0],
            s[0][1] * s[2][0] - s[0][0] * s[2][1],
            s[0][0] * s[1][1] - s[0][1] * s[1][0],
        ],
    ];
    let det = s[0][0] * c[0][0] + s[0][1] * c[1][0] + s[0][2] * c[2][0];
    if det.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return f64::INFINITY;
    }
    let mut out = 0.0;
    for r in 0..3 {
        for k in 0..3 {
            out += m[r] * c[r][k] * m[k];
        }
    }
    out / det
}

/// Absorb the sub-pieces shorter than `min_len` (px along the coverage points) into their
/// neighbours, shortest first (§9.3). A run that is one short piece keeps its status.
fn absorb(real: &mut [bool], cracks: &[Crack], min_len: f64, closed: bool) {
    let n = real.len();
    // Length carried by each crack edge: half the distance to each neighbour.
    let step = |i: usize, j: usize| {
        let (a, b) = (cracks[i].p, cracks[j].p);
        (sq(a.0 - b.0) + sq(a.1 - b.1)).sqrt()
    };
    let len: Vec<f64> = (0..n)
        .map(|i| {
            let before = if i > 0 { step(i - 1, i) } else { 1.0 };
            let after = if i + 1 < n { step(i, i + 1) } else { 1.0 };
            f64::midpoint(before, after)
        })
        .collect();
    loop {
        let mut pieces: Vec<(usize, usize, f64)> = Vec::new();
        for i in 0..n {
            match pieces.last_mut() {
                Some(last) if real[last.0] == real[i] => {
                    last.1 = i + 1;
                    last.2 += len[i];
                }
                _ => pieces.push((i, i + 1, len[i])),
            }
        }
        // On a loop the first and last pieces are one piece when they share a status.
        let wraps = closed && pieces.len() > 2 && real[0] == real[n - 1];
        let length = |k: usize| {
            if wraps && k == 0 {
                pieces[0].2 + pieces[pieces.len() - 1].2
            } else if wraps && k == pieces.len() - 1 {
                f64::INFINITY // counted with the first
            } else {
                pieces[k].2
            }
        };
        if pieces.len() < 2 {
            return;
        }
        let shortest = (0..pieces.len()).min_by(|&a, &b| length(a).total_cmp(&length(b))).unwrap_or(0);
        if length(shortest) >= min_len {
            return;
        }
        let flip = |real: &mut [bool], k: usize| {
            for r in &mut real[pieces[k].0..pieces[k].1] {
                *r = !*r;
            }
        };
        flip(real, shortest);
        if wraps && shortest == 0 {
            flip(real, pieces.len() - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crack(x: f64) -> Crack {
        Crack { p: (x, 0.0), a: (x as i64, -1), b: (x as i64, 0) }
    }

    #[test]
    fn short_pieces_are_absorbed_shortest_first() {
        let cracks: Vec<Crack> = (0..20).map(|i| crack(f64::from(i) + 0.5)).collect();
        // real ×8, gap ×2, real ×6, gap ×4.
        let mut real: Vec<bool> = (0..20).map(|i| !(8..10).contains(&i) && i < 16).collect();
        absorb(&mut real, &cracks, 3.0, false);
        assert!(real[..16].iter().all(|&r| r), "{real:?}");
        assert!(real[16..].iter().all(|&r| !r), "{real:?}");
        // A loop: the two end pieces are one.
        let mut real: Vec<bool> = (0..20).map(|i| !(2..18).contains(&i)).collect();
        absorb(&mut real, &cracks, 3.5, true);
        assert_eq!(real.iter().filter(|&&r| r).count(), 4, "{real:?}");
        absorb(&mut real, &cracks, 4.5, true);
        assert!(real.iter().all(|&r| !r), "{real:?}");
    }

    #[test]
    fn mahalanobis_of_the_identity_is_the_squared_norm() {
        let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert!((mahalanobis(&id, [1.0, 2.0, 3.0]) - 14.0).abs() < 1e-12);
        let s = [[4.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.25]];
        assert!((mahalanobis(&s, [2.0, 1.0, 0.5]) - 3.0).abs() < 1e-12);
    }
}
