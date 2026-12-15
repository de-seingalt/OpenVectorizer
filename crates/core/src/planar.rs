//! M1 step 2: planar map and SVG writer.
//!
//! Regions are the 4-connected components of the label map. Their boundaries run along pixel
//! cracks; a boundary is cut into **runs** at junctions (grid vertices where 3 or more crack
//! edges meet). Each run is fitted **once** ([`crate::fit`]) and used by both regions it
//! separates (reversed for one of them), so neighbors share exactly the same edge: no gap, no
//! overlap.
//!
//! Output modes:
//! - **Cutout**: every region with its holes; regions tile the plane.
//! - **Stacked**: regions are drawn from the largest outline to the smallest, each one without
//!   its holes (they are covered by the regions drawn later), so anti-aliasing seams between
//!   neighbors are hidden. Holes that contain transparency are kept.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::RgbaImage;
use crate::assoc::{Association, Crack, Zones};
use crate::fit::{
    CornerStyle, Curve, FitParams, P, Prepared, Seg, Segmented, SegmentedReport, arc_tolerance, fit_plain,
    plan_segmented, prepare,
};
use crate::guide::{CANDIDATE_GEOMETRY, Guide, GuideKind, GuideStatus, Guides};
use crate::num::sq;
use crate::options::CORNER_EDIT_REACH;
use crate::palette::{Quantized, TRANSPARENT};
use crate::{CornerEdit, CornerMode, Options, Stacking};

/// \[technique] Component id of transparent pixels and of the outside of the image.
const NONE: u32 = u32::MAX;
const STEP: [(i64, i64); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

struct Grid<'a> {
    w: i64,
    h: i64,
    comp: &'a [u32],
}

impl Grid<'_> {
    fn at(&self, x: i64, y: i64) -> u32 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h { NONE } else { self.comp[(y * self.w + x) as usize] }
    }

    /// (left, right) components of the directed crack edge leaving vertex (x, y) in direction `d`
    /// (0 = +x, 1 = +y, 2 = −x, 3 = −y; y points down, so "left" of +x is the pixel above).
    fn sides(&self, x: i64, y: i64, d: u8) -> (u32, u32) {
        match d {
            0 => (self.at(x, y - 1), self.at(x, y)),
            1 => (self.at(x, y), self.at(x - 1, y)),
            2 => (self.at(x - 1, y), self.at(x - 1, y - 1)),
            _ => (self.at(x - 1, y - 1), self.at(x, y - 1)),
        }
    }

    fn degree(&self, x: i64, y: i64) -> usize {
        (0..4).filter(|&d| self.vertex_edge_exists(x, y, d)).count()
    }

    fn vertex_edge_exists(&self, x: i64, y: i64, d: u8) -> bool {
        let (nx, ny) = (x + STEP[d as usize].0, y + STEP[d as usize].1);
        if nx < 0 || ny < 0 || nx > self.w || ny > self.h {
            return false;
        }
        let (l, r) = self.sides(x, y, d);
        l != r
    }

    /// Pixel coordinates (left, right) of the directed crack edge, as in [`Grid::sides`].
    fn side_pixels(x: i64, y: i64, d: u8) -> ((i64, i64), (i64, i64)) {
        match d {
            0 => ((x, y - 1), (x, y)),
            1 => ((x, y), (x - 1, y)),
            2 => ((x - 1, y), (x - 1, y - 1)),
            _ => ((x - 1, y - 1), (x, y - 1)),
        }
    }

    /// Undirected edge id and whether `d` is its canonical direction (+x or +y).
    fn edge_id(&self, x: i64, y: i64, d: u8) -> (u64, bool) {
        let v = |x: i64, y: i64| (y * (self.w + 1) + x) as u64;
        match d {
            0 => (v(x, y) * 2, true),
            1 => (v(x, y) * 2 + 1, true),
            2 => (v(x - 1, y) * 2, false),
            _ => (v(x, y - 1) * 2 + 1, false),
        }
    }
}

/// 4-connected components of the label map; transparent pixels get [`NONE`].
fn components(q: &Quantized) -> (Vec<u32>, Vec<u16>) {
    let (w, h) = (q.width as usize, q.height as usize);
    let mut comp = vec![NONE; w * h];
    let mut labels = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        let label = q.labels[start];
        if comp[start] != NONE || label == TRANSPARENT {
            continue;
        }
        let id = labels.len() as u32;
        labels.push(label);
        comp[start] = id;
        stack.push(start);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            let n = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in n.into_iter().flatten() {
                if comp[j] == NONE && q.labels[j] == label {
                    comp[j] = id;
                    stack.push(j);
                }
            }
        }
    }
    (comp, labels)
}

/// A boundary cycle of one region: runs (index into the run table, reversed?) in order.
#[derive(Debug, Clone)]
struct Cycle {
    runs: Vec<(usize, bool)>,
    /// Signed area of the crack polygon (negative = outer boundary, positive = hole).
    area: f64,
    /// First pixel on the other side of the boundary (for the hole transparency test).
    outside_pixel: (i64, i64),
}

/// An isolated shape waiting to be finished: run index, grid vertices, boundary points.
type Isolated = (usize, Vec<(i64, i64)>, Vec<P>);

struct Runs {
    index: BTreeMap<u64, usize>,
    prepared: Vec<Prepared>,
    /// Geometry setting (circles, ellipses, symmetries of isolated shapes; 0 = off).
    geometry: f64,
    /// Extra tolerance in proportion to size (Scale setting).
    relative: f64,
    /// Guides of whole shapes (circles, ellipses, symmetries) and the ones turned off.
    guides: Guides,
    /// Isolated shapes (closed runs away from the image frame), finished once all are known.
    isolated: Vec<Isolated>,
    /// Whether each run touches the image frame.
    border: Vec<bool>,
    report: AssocReport,
    /// Closed runs drawn as a copy of another one (§11.4).
    copies: Vec<Option<crate::regular::repeat::Placement>>,
}

/// A piece drawn by the segmented tracer: its kind, its boundary points and its parameters (a
/// line's point and direction angle, a circle's center and radius; NaN otherwise; see
/// [`AssocReport::pieces_log`]).
pub type LoggedPiece = (u8, Vec<(f64, f64)>, [f64; 3]);

/// What the association of the boundaries with the edges found (docs/ALGORITHM.md §9), in
/// crack edges (about one pixel of boundary each) and in runs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AssocReport {
    /// Crack edges on a real edge and on a posterization edge (off the image frame).
    pub real: u64,
    pub posterization: u64,
    /// Crack edges along the image frame.
    pub frame: u64,
    /// Runs of one status, and runs with sub-pieces of both.
    pub runs_real: u64,
    pub runs_posterization: u64,
    pub runs_mixed: u64,
    /// When asked for: every crack edge off the frame, as (x, y) of its boundary point and
    /// whether it is on a real edge (tests and debugging).
    pub cracks: Option<Vec<(f32, f32, bool)>>,
    /// With the cracks: every piece drawn by the segmented tracer, as (0 line, 1 circular arc,
    /// 2 elliptic arc, 3 Bézier, 4 whole circle or ellipse (`shape::fit_round`); its boundary points,
    /// (x, y)) — the targets G of §13.1.
    pub pieces_log: Option<Vec<LoggedPiece>>,
    /// Segmented tracer (phase P5a): spans of the dynamic programming evaluated, exact
    /// dead-zone costs computed, and pieces drawn as lines, arcs, Béziers and on raster guides.
    pub spans: u64,
    pub exact_costs: u64,
    /// Exact costs found in the memo of the session instead (R7).
    pub memo_hits: u64,
    /// Runs traced a second time after failing the verification, or over their color budget.
    pub retraced: u64,
    pub over_budget: u64,
    pub pieces: [u64; 5],
    /// Straight joins between pieces that do not meet (span ends, two primitives, a Bézier).
    pub joins: [u64; 3],
    /// Raster guides (indices in the arena) that the tracing follows.
    pub followed: Vec<usize>,
    /// Relations between primitives accepted by stage I (§11).
    pub relations: crate::trace::relations::RelationStats,
    /// Stage F′ (§8.2): strokes joined or drawn, blobs inserted, blend bands merged, pixels
    /// relabeled; and the small regions merged under the perception scale (§3.5).
    pub repair: [u64; 5],
    /// The tracing by relevance (§9.5): boundary points kept, simplified and detail; the runs
    /// loosened; the pixels of the small regions bounded by detail merged.
    pub classes: [u64; 3],
    pub loose_runs: u64,
    pub detail_merged: u64,
}

impl AssocReport {
    /// Add the counts of `other`.
    pub fn add(&mut self, other: &AssocReport) {
        self.real += other.real;
        self.posterization += other.posterization;
        self.frame += other.frame;
        self.runs_real += other.runs_real;
        self.runs_posterization += other.runs_posterization;
        self.runs_mixed += other.runs_mixed;
        self.spans += other.spans;
        self.exact_costs += other.exact_costs;
        self.memo_hits += other.memo_hits;
        self.retraced += other.retraced;
        self.over_budget += other.over_budget;
        for (a, b) in self.pieces.iter_mut().zip(other.pieces) {
            *a += b;
        }
        for (a, b) in self.joins.iter_mut().zip(other.joins) {
            *a += b;
        }
        for (a, b) in self.repair.iter_mut().zip(other.repair) {
            *a += b;
        }
        for (a, b) in self.classes.iter_mut().zip(other.classes) {
            *a += b;
        }
        self.loose_runs += other.loose_runs;
        self.detail_merged += other.detail_merged;
        let (r, o) = (&mut self.relations, &other.relations);
        r.lines += o.lines;
        r.arcs += o.arcs;
        r.parallel += o.parallel;
        r.axis += o.axis;
        r.collinear += o.collinear;
        r.radius += o.radius;
        r.concentric += o.concentric;
    }
}

/// Corner candidates of the whole image and how many are sharp.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CornerStats {
    pub total: u32,
    pub sharp: u32,
    /// Every corner, for the editor (in no particular order).
    pub list: Vec<CornerInfo>,
    /// Every guide the tracing found (see [`crate::guide`]).
    pub guides: Vec<Guide>,
}

/// One corner of the result, as shown in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CornerInfo {
    /// Apex (image px): where the corner is when sharp, and the key of its [`CornerEdit`].
    pub x: f32,
    pub y: f32,
    pub sharp: bool,
    /// Radius drawn when rounded (px), and the largest one that fits.
    pub radius: f32,
    pub max_radius: f32,
    /// Corners of the same closed outline with the same angle (the 4 corners of a square,
    /// the 5 tips of a star) share a group, edited together by default.
    pub group: Option<u32>,
    /// A [`CornerEdit`] applies to this corner.
    pub edited: bool,
    /// Unit directions of travel along the incoming and outgoing sides (to draw the corner).
    pub din: [f32; 2],
    pub dout: [f32; 2],
}

/// \[taste] In automatic mode, a corner is sharp when the boundary passes this close to its apex...
const AUTO_SHARP_GAP: f64 = 0.75;
/// \[taste] ... or when the radius that would round it is this small (acute tips: anti-aliasing cuts
/// their point, so their gap is large even when they are sharp; small stars need 1 px).
const AUTO_SHARP_RADIUS: f64 = 1.0;
/// \[taste] Corners of one outline whose turns differ by less than this (radians) form a group.
const GROUP_TURN: f64 = 0.2;

/// Decide how every corner is drawn, over the whole image (the sharp count is global), then
/// apply the per-corner edits.
fn decide_corners(runs: &[Prepared], options: &Options) -> (Vec<Vec<CornerStyle>>, CornerStats) {
    let groups = corner_groups(runs);
    let mut sharp: Vec<Vec<bool>> = runs.iter().map(|r| vec![false; r.corners.len()]).collect();
    let mut all: Vec<(usize, usize)> =
        runs.iter().enumerate().flat_map(|(r, run)| (0..run.corners.len()).map(move |c| (r, c))).collect();
    let corner = |&(r, c): &(usize, usize)| runs[r].corners[c];
    let min_turn = (25.0 + f64::from(options.smoothness()) * 110.0).to_radians();
    match (options.corners.sharp_count, options.corners.mode) {
        (Some(n), _) => {
            // The n corners closest to their apex (then the sharpest turns) are sharp.
            all.sort_by(|a, b| {
                let (ca, cb) = (corner(a), corner(b));
                ca.gap.total_cmp(&cb.gap).then(cb.turn.total_cmp(&ca.turn))
            });
            for &(r, c) in all.iter().take(n as usize) {
                sharp[r][c] = true;
            }
        }
        (None, CornerMode::Sharp) => sharp.iter_mut().for_each(|s| s.fill(true)),
        (None, CornerMode::Round) => {}
        (None, CornerMode::Automatic) => {
            for &(r, c) in &all {
                let k = runs[r].corners[c];
                let close = k.gap <= AUTO_SHARP_GAP || runs[r].radii(c).0 <= AUTO_SHARP_RADIUS;
                // A loose boundary keeps only its sharper turns (§9.5).
                let turn = if runs[r].loose {
                    (min_turn * crate::trace::classes::CORNER_TURN_FACTOR).min(std::f64::consts::PI)
                } else {
                    min_turn
                };
                sharp[r][c] = close && k.turn >= turn;
            }
            // Corners of one group (the tips of a star) get one decision: the majority's.
            for (r, groups) in groups.iter().enumerate() {
                let mut votes: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
                for (c, g) in groups.iter().enumerate() {
                    if let Some(g) = g {
                        let v = votes.entry(*g).or_default();
                        v.0 += u32::from(sharp[r][c]);
                        v.1 += 1;
                    }
                }
                for (c, g) in groups.iter().enumerate() {
                    if let Some((yes, all)) = g.and_then(|g| votes.get(&g)) {
                        sharp[r][c] = 2 * yes >= *all;
                    }
                }
            }
        }
    }

    let rel = f64::from(options.corners.radius);
    let mut styles: Vec<Vec<CornerStyle>> = runs
        .iter()
        .zip(&sharp)
        .map(|(run, sharp)| {
            (0..run.corners.len())
                .map(|c| match (sharp[c], rel.abs() < 1e-6) {
                    (true, _) => CornerStyle::Sharp,
                    (false, true) => CornerStyle::Free,
                    (false, false) => CornerStyle::Arc(run.relative_radius(c, rel)),
                })
                .collect()
        })
        .collect();
    let mut edited: Vec<Vec<bool>> = runs.iter().map(|r| vec![false; r.corners.len()]).collect();
    for (r, c, edit) in match_edits(runs, &options.corners.edits) {
        edited[r][c] = true;
        styles[r][c] = match (edit.sharp, edit.radius) {
            (true, _) => CornerStyle::Sharp,
            (false, Some(radius)) => CornerStyle::Arc(f64::from(radius).min(runs[r].radii(c).1)),
            (false, None) if rel.abs() < 1e-6 => CornerStyle::Free,
            (false, None) => CornerStyle::Arc(runs[r].relative_radius(c, rel)),
        };
    }

    let mut list = Vec::with_capacity(all.len());
    for (r, run) in runs.iter().enumerate() {
        for (c, k) in run.corners.iter().enumerate() {
            let (r_fit, r_max) = run.radii(c);
            let (is_sharp, radius) = match styles[r][c] {
                CornerStyle::Sharp => (true, 0.0),
                CornerStyle::Free => (false, r_fit),
                CornerStyle::Arc(radius) => (false, radius),
            };
            list.push(CornerInfo {
                x: k.apex.x as f32,
                y: k.apex.y as f32,
                sharp: is_sharp,
                radius: radius as f32,
                max_radius: r_max as f32,
                group: groups[r][c],
                edited: edited[r][c],
                din: [k.din.x as f32, k.din.y as f32],
                dout: [k.dout.x as f32, k.dout.y as f32],
            });
        }
    }
    let count = list.iter().filter(|k| k.sharp).count() as u32;
    (styles, CornerStats { total: list.len() as u32, sharp: count, list, guides: Vec::new() })
}

/// (run, corner, edit) for every edit that finds a corner within reach; the nearest corner
/// wins, and a later edit of the same corner replaces an earlier one.
fn match_edits<'a>(runs: &[Prepared], edits: &'a [CornerEdit]) -> Vec<(usize, usize, &'a CornerEdit)> {
    if edits.is_empty() {
        return Vec::new();
    }
    let reach = f64::from(CORNER_EDIT_REACH);
    let cell = |x: f64, y: f64| ((x / reach).floor() as i64, (y / reach).floor() as i64);
    let mut index: BTreeMap<(i64, i64), Vec<(usize, usize)>> = BTreeMap::new();
    for (r, run) in runs.iter().enumerate() {
        for (c, k) in run.corners.iter().enumerate() {
            index.entry(cell(k.apex.x, k.apex.y)).or_default().push((r, c));
        }
    }
    let mut out = Vec::new();
    for edit in edits {
        let p = P::new(f64::from(edit.x), f64::from(edit.y));
        let (cx, cy) = cell(p.x, p.y);
        let mut best: Option<((usize, usize), f64)> = None;
        for key in (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y))) {
            for &(r, c) in index.get(&key).into_iter().flatten() {
                let d = (runs[r].corners[c].apex - p).len();
                if d <= reach && best.is_none_or(|(_, b)| d < b) {
                    best = Some(((r, c), d));
                }
            }
        }
        if let Some(((r, c), _)) = best {
            out.push((r, c, edit));
        }
    }
    out
}

/// Group the corners of each closed run that have nearly the same turn.
fn corner_groups(runs: &[Prepared]) -> Vec<Vec<Option<u32>>> {
    // Nearly the same turn, and alike: both sharp-ish or both roundings of a similar size.
    let alike = |a: &crate::fit::Corner, b: &crate::fit::Corner| {
        let (ga, gb) = (a.gap.max(0.3), b.gap.max(0.3));
        b.turn - a.turn < GROUP_TURN && a.is_fillet() == b.is_fillet() && ga.max(gb) <= 2.0 * ga.min(gb)
    };
    let mut next = 0u32;
    runs.iter()
        .map(|run| {
            let mut groups = vec![None; run.corners.len()];
            if !run.closed {
                return groups;
            }
            let mut order: Vec<usize> = (0..run.corners.len()).collect();
            order.sort_by(|&a, &b| run.corners[a].turn.total_cmp(&run.corners[b].turn));
            let mut i = 0;
            while i < order.len() {
                let mut j = i + 1;
                while j < order.len() && alike(&run.corners[order[j - 1]], &run.corners[order[j]]) {
                    j += 1;
                }
                if j - i >= 2 {
                    for &c in &order[i..j] {
                        groups[c] = Some(next);
                    }
                    next += 1;
                }
                i = j;
            }
            groups
        })
        .collect()
}

/// Trace all regions and write the SVG document. Without an association, every boundary is
/// taken for a real edge.
pub fn to_svg(
    q: &Quantized,
    image: Option<&RgbaImage>,
    options: &Options,
    params: &FitParams,
) -> (String, CornerStats) {
    let (svg, corners, _) = to_svg_with(q, image, None, None, false, options, params, None);
    (svg, corners)
}

/// Stages F and F″ of a tracing (docs/ALGORITHM.md §14.6): the regions, their boundary cycles and
/// runs with the points, variances and status of each (association with the edges). None of it
/// depends on Geometry, Scale, Smoothness or the edits, so a [`crate::Session`] keeps it.
#[derive(Debug, Clone, Default)]
pub struct Topology {
    comp: Vec<u32>,
    comp_labels: Vec<u16>,
    w: i64,
    h: i64,
    cycles: Vec<Vec<Cycle>>,
    /// The runs as measured, before the settings add their fillet corners.
    prepared: Vec<Prepared>,
    border: Vec<bool>,
    isolated: Vec<Isolated>,
    report: AssocReport,
}

impl Topology {
    /// Build the topology of `q`; `log_cracks` records the status of every crack edge.
    pub fn new(
        q: &Quantized,
        image: Option<&RgbaImage>,
        assoc: Option<&Association>,
        log_cracks: bool,
    ) -> Topology {
        let (comp, comp_labels) = components(q);
        let grid = Grid { w: i64::from(q.width), h: i64::from(q.height), comp: &comp };
        let edge_point = EdgePoint { q, image, w: grid.w, h: grid.h, assoc };
        let mut runs = Runs {
            index: BTreeMap::new(),
            prepared: Vec::new(),
            geometry: 0.0,
            relative: 0.0,
            guides: Guides::default(),
            isolated: Vec::new(),
            border: Vec::new(),
            report: AssocReport { cracks: log_cracks.then(Vec::new), ..AssocReport::default() },
            copies: Vec::new(),
        };
        let mut cycles: Vec<Vec<Cycle>> = (0..comp_labels.len()).map(|_| Vec::new()).collect();
        let mut visited = vec![false; ((grid.w + 1) * (grid.h + 1) * 4) as usize];
        for y in 0..=grid.h {
            for x in 0..=grid.w {
                for d in 0..4u8 {
                    if !grid.vertex_edge_exists(x, y, d) {
                        continue;
                    }
                    let (id, canonical) = grid.edge_id(x, y, d);
                    if visited[(id * 2 + u64::from(!canonical)) as usize] {
                        continue;
                    }
                    let (left, _) = grid.sides(x, y, d);
                    if left == NONE {
                        continue;
                    }
                    let cycle = trace_cycle(&grid, &edge_point, (x, y, d), left, &mut visited, &mut runs);
                    cycles[left as usize].push(cycle);
                }
            }
        }
        let (w, h) = (grid.w, grid.h);
        // The session keeps the topology: its vectors at their exact size.
        runs.prepared.shrink_to_fit();
        runs.border.shrink_to_fit();
        runs.isolated.shrink_to_fit();
        Topology {
            comp,
            comp_labels,
            w,
            h,
            cycles,
            prepared: runs.prepared,
            border: runs.border,
            isolated: runs.isolated,
            report: runs.report,
        }
    }

    /// Boundary points of the runs, and runs mostly on a real edge (fitted with the whole-shape
    /// geometry): what the memory of a tracing grows with (§14.5).
    pub fn load(&self) -> (u64, u64) {
        let points = self.prepared.iter().map(|r| r.pts().len() as u64).sum();
        let edge_runs = self.prepared.iter().filter(|r| !r.soft).count() as u64;
        (points, edge_runs)
    }

    /// Whether the status of every crack edge was recorded.
    pub fn logs_cracks(&self) -> bool {
        self.report.cracks.is_some()
    }

    /// Every boundary point off the image frame, and whether it lies on a real edge (§9.3):
    /// read from the runs as measured, for inspection.
    pub fn boundary_status(&self) -> Vec<(f64, f64, bool)> {
        let (w, h) = (self.w as f64, self.h as f64);
        let mut out = Vec::new();
        for run in &self.prepared {
            for (i, p) in run.pts().iter().enumerate() {
                if p.x <= 0.0 || p.y <= 0.0 || p.x >= w || p.y >= h {
                    continue;
                }
                out.push((p.x, p.y, !run.poster.get(i).copied().unwrap_or(false)));
            }
        }
        out
    }

    /// Every boundary point off the image frame and its class (§9.5): 1 on a real edge (kept),
    /// 2 on a posterization edge, 3 on a simplified real edge, 4 on a detail one; without
    /// `inputs`, 1 or 2 as [`Topology::boundary_status`].
    pub fn boundary_classes(&self, inputs: Option<&crate::trace::classes::Inputs>) -> Vec<(f64, f64, u8)> {
        use crate::trace::classes::{Class, point_classes};
        let (w, h) = (self.w as f64, self.h as f64);
        let mut out = Vec::new();
        for run in &self.prepared {
            let classes = inputs.map(|c| point_classes(run, c.chain_of, c.relevance, &c.settings));
            for (i, p) in run.pts().iter().enumerate() {
                if p.x <= 0.0 || p.y <= 0.0 || p.x >= w || p.y >= h {
                    continue;
                }
                let class = match classes.as_ref().and_then(|c| c[i]) {
                    _ if run.poster.get(i).copied().unwrap_or(false) => 2,
                    Some(Class::Simplified) => 3,
                    Some(Class::Detail) => 4,
                    _ => 1,
                };
                out.push((p.x, p.y, class));
            }
        }
        out
    }

    /// The small regions bounded by detail alone (§9.5, research 13 §6 point 3), merged with
    /// their most similar neighbor: the pixels and their new label. A region is a candidate when
    /// every real-edge piece of its boundary is detail (posterization pieces allowed, at least one
    /// detail piece), it does not touch the frame, and its area is at most `merge` times the
    /// smallest shape `min_area` (Detail-driven). It stays when it holds a thin stroke
    /// (`protected` pixels) or when it stands out from that neighbor by a salient contrast (four
    /// JNDs, `perception.rs`). A region that receives a merge does not merge itself.
    pub fn detail_merges(
        &self,
        q: &Quantized,
        inputs: &crate::trace::classes::Inputs,
        min_area: f64,
        protected: &[bool],
    ) -> Vec<(u32, u16)> {
        use crate::trace::classes::{Class, point_classes};
        let s = &inputs.settings;
        if s.merge <= 0.0 || inputs.relevance.sparse {
            return Vec::new();
        }
        // Per run: some kept or simplified piece; some detail piece.
        let flags: Vec<(bool, bool)> = self
            .prepared
            .iter()
            .map(|run| {
                let classes = point_classes(run, inputs.chain_of, inputs.relevance, s);
                let detail = classes.contains(&Some(Class::Detail));
                let other = classes.iter().any(|c| matches!(c, Some(Class::Kept | Class::Simplified)));
                (other, detail)
            })
            .collect();
        // The regions on both sides of each run.
        let mut sides: Vec<[u32; 2]> = vec![[NONE; 2]; self.prepared.len()];
        for (c, list) in self.cycles.iter().enumerate() {
            for &(idx, _) in list.iter().flat_map(|cycle| &cycle.runs) {
                let slot = &mut sides[idx];
                if slot[0] == NONE {
                    slot[0] = c as u32;
                } else if slot[0] != c as u32 {
                    slot[1] = c as u32;
                }
            }
        }
        // Per region: its area.
        let area: Vec<f64> =
            self.cycles.iter().map(|region| region.iter().map(|cycle| -cycle.area).sum::<f64>()).collect();
        let lab = |c: usize| crate::color::srgb_to_oklab(q.palette[self.comp_labels[c] as usize]);
        let limit = crate::num::sq(crate::perception::SALIENT_CONTRAST / 100.0);
        let mut target = vec![NONE; self.cycles.len()];
        for (c, region) in self.cycles.iter().enumerate() {
            if region.is_empty() || self.comp_labels[c] == TRANSPARENT {
                continue;
            }
            let runs = || region.iter().flat_map(|cycle| &cycle.runs).map(|&(i, _)| i);
            if runs().any(|i| self.border[i] || flags[i].0) || !runs().any(|i| flags[i].1) {
                continue;
            }
            // The most similar neighbor.
            let own = lab(c);
            let best = runs()
                .flat_map(|i| sides[i])
                .filter(|&o| o != NONE && o as usize != c && self.comp_labels[o as usize] != TRANSPARENT)
                .map(|o| (own.dist2(lab(o as usize)), o))
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let Some((d2, o)) = best else { continue };
            if f64::from(d2) >= limit || area[c] > s.merge * min_area {
                continue;
            }
            target[c] = o;
        }
        // A region that receives a merge stays itself.
        for c in 0..target.len() {
            let o = target[c];
            if o != NONE && target[o as usize] != NONE {
                target[o as usize] = NONE;
            }
        }
        let mut held = vec![false; target.len()];
        for (i, &c) in self.comp.iter().enumerate() {
            if c != NONE && protected.get(i).copied().unwrap_or(false) {
                held[c as usize] = true;
            }
        }
        let mut out = Vec::new();
        for (i, &c) in self.comp.iter().enumerate() {
            if c != NONE && !held[c as usize] && target[c as usize] != NONE {
                out.push((i as u32, self.comp_labels[target[c as usize] as usize]));
            }
        }
        out
    }
}

/// [`to_svg`] with the association of the boundaries with the edges of the source image and the
/// raster guides of stage D (followed by the segmented tracer); `log_cracks` records the status
/// of every crack edge in the report.
#[allow(clippy::too_many_arguments)] // the cached stages of a session, each optional
pub fn to_svg_with(
    q: &Quantized,
    image: Option<&RgbaImage>,
    assoc: Option<&Association>,
    raster: Option<&crate::detect::Arena>,
    log_cracks: bool,
    options: &Options,
    params: &FitParams,
    memo: Option<&mut crate::trace::memo::Memo>,
) -> (String, CornerStats, AssocReport) {
    let topology = Topology::new(q, image, assoc, log_cracks);
    trace_topology(&topology, q, raster, None, None, options, params, memo, &mut Vec::new(), &mut || 0.0)
}

/// Stages G to J on a [`Topology`] of `q`: fit the runs, regularize, write the SVG. The time of
/// each part is pushed to `laps` (read from `clock`).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn trace_topology(
    topology: &Topology,
    q: &Quantized,
    raster: Option<&crate::detect::Arena>,
    busy: Option<&crate::edges::busy::Busy>,
    classes: Option<crate::trace::classes::Inputs>,
    options: &Options,
    params: &FitParams,
    memo: Option<&mut crate::trace::memo::Memo>,
    laps: &mut Vec<(&'static str, f64)>,
    clock: &mut dyn FnMut() -> f64,
) -> (String, CornerStats, AssocReport) {
    let mut last = clock();
    let mut lap =
        |name: &'static str, laps: &mut Vec<(&'static str, f64)>, clock: &mut dyn FnMut() -> f64| {
            let now = clock();
            laps.push((name, now - last));
            last = now;
        };
    let grid = Grid { w: topology.w, h: topology.h, comp: &topology.comp };
    let cycles = &topology.cycles;
    let mut runs = Runs {
        index: BTreeMap::new(),
        prepared: topology.prepared.clone(),
        geometry: f64::from(options.geometry()),
        relative: params.relative,
        guides: Guides::new(&options.disabled_guides, &options.forced_guides),
        isolated: topology.isolated.clone(),
        border: topology.border.clone(),
        report: topology.report.clone(),
        copies: vec![None; topology.prepared.len()],
    };
    // The tracing by relevance (§9.5): detail pieces become posterization edges, boundaries with
    // no kept piece are loosened.
    if let Some(c) = &classes {
        for prepared in &mut runs.prepared {
            let found = crate::trace::classes::point_classes(prepared, c.chain_of, c.relevance, &c.settings);
            let counts = crate::trace::classes::apply(prepared, &found);
            for (a, b) in runs.report.classes.iter_mut().zip(counts.points) {
                *a += b;
            }
            runs.report.loose_runs += u64::from(prepared.loose);
        }
        // An isolated shape whose edge became detail (a posterization edge) gets no whole-shape
        // geometry.
        let (plain, kept): (Vec<Isolated>, Vec<Isolated>) =
            std::mem::take(&mut runs.isolated).into_iter().partition(|(idx, _, _)| runs.prepared[*idx].soft);
        if !plain.is_empty() {
            runs.isolated = plain;
            finish_isolated_plain(&mut runs);
        }
        runs.isolated = kept;
    }
    let loosen = classes.map_or(1.0, |c| c.settings.loosen);
    for prepared in &mut runs.prepared {
        prepared.add_fillet_corners(arc_tolerance(runs.geometry), runs.relative, &runs.guides);
        split_frame_corners(prepared, (grid.w as f64, grid.h as f64));
    }

    lap("trace: corners", laps, clock);
    let (taus, budgets) = perception_scales(cycles, &runs.prepared, f64::from(options.scale()));
    // Isolated shapes where the image is busy get no whole-shape geometry (§12.2, M10).
    if let Some(b) = busy.filter(|b| b.any()) {
        let (busy_shapes, calm): (Vec<Isolated>, Vec<Isolated>) =
            std::mem::take(&mut runs.isolated).into_iter().partition(|(_, _, mids)| {
                let k = mids.iter().map(|p| b.at(p.x, p.y)).sum::<f64>() / mids.len().max(1) as f64;
                k > 0.0
            });
        if !busy_shapes.is_empty() {
            let geometry = runs.geometry;
            runs.isolated = busy_shapes;
            runs.geometry = 0.0;
            finish_isolated_plain(&mut runs);
            runs.geometry = geometry;
        }
        runs.isolated = calm;
    }
    finish_isolated_regular(&mut runs, &taus, options.experimental);
    lap("trace: isolated shapes", laps, clock);
    if options.experimental.symmetries {
        symmetrize_regions(cycles, &mut runs, &taus, (grid.w as f64, grid.h as f64));
    }
    lap("trace: region outlines", laps, clock);
    // Circles and ellipses on whole region outlines made of several runs.
    let region_shapes = region_shapes(cycles, &mut runs);
    lap("trace: region shapes", laps, clock);
    let (styles, mut corner_stats) = decide_corners(&runs.prepared, options);
    let models = match raster {
        Some(arena) => crate::trace::attach::models(
            arena,
            &Guides::new(&options.disabled_guides, &options.forced_guides),
        ),
        None => Vec::new(),
    };
    let (curves, run_guides, copies) = fit_runs(
        &runs.prepared,
        &styles,
        &region_shapes,
        &runs.copies,
        options,
        *params,
        loosen,
        (&taus, &budgets, &models, busy),
        (grid.w as f64, grid.h as f64),
        memo,
        &mut runs.report,
        clock,
        laps,
    );
    lap("trace: fit", laps, clock);
    corner_stats.guides = std::mem::take(&mut runs.guides.found);
    corner_stats.guides.extend(run_guides);
    // The image frame is not part of the drawing.
    let (w, h) = (
        f32::from(u16::try_from(q.width).unwrap_or(u16::MAX)),
        f32::from(u16::try_from(q.height).unwrap_or(u16::MAX)),
    );
    let (fw, fh) = (f64::from(w), f64::from(h));
    let near_frame = |p: &P| p.x.min(p.y).min(fw - p.x).min(fh - p.y) <= 1.0;
    corner_stats.guides.retain(|g| {
        g.kind != GuideKind::Line
            || ((g.x > 0.01 && g.y > 0.01 && g.x < w - 0.01 && g.y < h - 0.01)
                && !crate::guide::path_points(&g.d).iter().all(near_frame))
    });

    let svg = write_svg(q, &grid, cycles, &topology.comp_labels, &curves, &copies, options);
    lap("trace: write", laps, clock);
    (svg, corner_stats, runs.report)
}

/// Write the SVG document: one path per region, largest outline first.
fn write_svg(
    q: &Quantized,
    grid: &Grid,
    cycles: &[Vec<Cycle>],
    comp_labels: &[u16],
    curves: &[Curve],
    copies: &[Option<crate::regular::repeat::Placement>],
    options: &Options,
) -> String {
    let stacking = options.stacking;
    let (defs, uses) = repeated_regions(cycles, curves, copies);
    // Draw order: largest outline first.
    let outer_area = |c: &[Cycle]| c.iter().map(|k| -k.area).fold(0.0, f64::max);
    let mut order: Vec<usize> = (0..cycles.len()).filter(|&c| !cycles[c].is_empty()).collect();
    order.sort_by(|&a, &b| outer_area(&cycles[b]).total_cmp(&outer_area(&cycles[a])));

    // Gap filler: where a region meets one drawn after it, it gets a thin stroke of its own
    // color along that boundary. The later region hides it, except on the seam itself, where
    // anti-aliasing would otherwise let the background show through (light or dark lines
    // between two shapes).
    let mut position = vec![usize::MAX; cycles.len()];
    for (i, &c) in order.iter().enumerate() {
        position[c] = i;
    }
    let mut sides: Vec<Vec<usize>> = vec![Vec::new(); curves.len()];
    for (c, list) in cycles.iter().enumerate() {
        for &(idx, _) in list.iter().flat_map(|cycle| &cycle.runs) {
            sides[idx].push(c);
        }
    }

    let has_transparency = q.labels.contains(&TRANSPARENT);
    let mut stamp = vec![u32::MAX; grid.comp.len()];
    let mut svg = String::new();
    let _ = write!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">"#,
        w = q.width,
        h = q.height
    );
    svg.push('\n');
    if !defs.is_empty() {
        let _ = writeln!(svg, "<defs>{defs}</defs>");
    }
    for c in order {
        let [r, g, b] = q.palette[comp_labels[c] as usize];
        let mut d = String::new();
        let mut seams = String::new();
        for cycle in &cycles[c] {
            let is_hole = cycle.area > 0.0;
            let keep = match stacking {
                Stacking::Cutout => true,
                Stacking::Stacked => {
                    !is_hole
                        || (has_transparency
                            && hole_has_transparency(grid, c as u32, cycle.outside_pixel, &mut stamp))
                }
            };
            if keep {
                write_cycle(&mut d, cycle, curves);
                if options.fill_gaps {
                    for &(idx, _) in &cycle.runs {
                        if sides[idx].iter().any(|&o| o != c && position[o] > position[c]) {
                            write_run(&mut seams, &curves[idx]);
                        }
                    }
                }
            }
        }
        match &uses[c] {
            Some((id, transform)) => {
                let _ = writeln!(svg, r##"<use href="#u{id}" fill="#{r:02x}{g:02x}{b:02x}"{transform}/>"##);
            }
            None => {
                let _ = writeln!(svg, r##"<path fill="#{r:02x}{g:02x}{b:02x}" d="{d}"/>"##);
            }
        }
        if !seams.is_empty() {
            let _ = writeln!(
                svg,
                r##"<path fill="none" stroke="#{r:02x}{g:02x}{b:02x}" stroke-width="{GAP_FILL_WIDTH}" stroke-linejoin="round" d="{seams}"/>"##
            );
        }
    }
    svg.push_str("</svg>\n");
    svg
}

/// \[theory] A repeated region's path is shared (`<use>`) only when it is at least this long (bytes): a
/// `<use>` element costs about as much.
const USE_MIN_BYTES: usize = 96;

/// Regions drawn by `<use>` (§11.4): a region whose only boundary is a closed run that copies
/// another region's only run. Returns the `<defs>` content (one path per master, without fill)
/// and, per region, the id of its path and the `transform` attribute of the copy.
fn repeated_regions(
    cycles: &[Vec<Cycle>],
    curves: &[Curve],
    copies: &[Option<crate::regular::repeat::Placement>],
) -> (String, Vec<Option<(usize, String)>>) {
    let mut uses = vec![None; cycles.len()];
    let mut defs = String::new();
    if copies.iter().all(Option::is_none) {
        return (defs, uses);
    }
    let mut single: BTreeMap<usize, usize> = BTreeMap::new();
    for (c, list) in cycles.iter().enumerate() {
        if let [cycle] = &list[..]
            && let [(run, _)] = cycle.runs[..]
        {
            single.insert(run, c);
        }
    }
    let mut groups: BTreeMap<usize, Vec<(usize, crate::regular::repeat::Placement)>> = BTreeMap::new();
    for (&run, &c) in &single {
        if let Some(p) = copies[run]
            && let Some(&master) = single.get(&p.master)
        {
            groups.entry(master).or_default().push((c, p));
        }
    }
    for (master, members) in groups {
        let mut d = String::new();
        write_cycle(&mut d, &cycles[master][0], curves);
        if d.len() < USE_MIN_BYTES {
            continue;
        }
        let id = defs.matches("<path").count();
        let _ = write!(defs, r#"<path id="u{id}" d="{d}"/>"#);
        uses[master] = Some((id, String::new()));
        for (c, p) in members {
            // p' = R (p − from) + to = R p + (to − R from).
            let (s, co) = crate::num::math::sin_cos(p.angle);
            let e = p.to.x - (co * p.from.x - s * p.from.y);
            let f = p.to.y - (s * p.from.x + co * p.from.y);
            let num = |v: f64, digits: usize| {
                let t = format!("{v:.digits$}");
                let t = t.trim_end_matches('0').trim_end_matches('.').to_owned();
                if t == "-0" { "0".to_owned() } else { t }
            };
            let transform = format!(
                r#" transform="matrix({} {} {} {} {} {})""#,
                num(co, 6),
                num(s, 6),
                num(-s, 6),
                num(co, 6),
                num(e, 3),
                num(f, 3)
            );
            uses[c] = Some((id, transform));
        }
    }
    (defs, uses)
}

/// What the segmented tracer reads for every run: perception scales, color budgets, raster
/// guides and the local busyness.
type SegmentedInputs<'a> =
    (&'a [f64], &'a [f64], &'a [crate::trace::attach::GuideModel], Option<&'a crate::edges::busy::Busy>);

/// Segment every run (or take the shape that replaces it), relate the primitives of the whole
/// image (stage I), then draw them (stage H). Returns the curves and the guides of the runs.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)] // stages G, I, H and J in turn
fn fit_runs(
    prepared: &[Prepared],
    styles: &[Vec<CornerStyle>],
    region_shapes: &[Option<Curve>],
    copies: &[Option<crate::regular::repeat::Placement>],
    options: &Options,
    params: FitParams,
    loosen: f64,
    (taus, budgets, models, busy): SegmentedInputs,
    frame: (f64, f64),
    mut memo: Option<&mut crate::trace::memo::Memo>,
    report: &mut AssocReport,
    clock: &mut dyn FnMut() -> f64,
    laps: &mut Vec<(&'static str, f64)>,
) -> (Vec<Curve>, Vec<Guide>, Vec<Option<crate::regular::repeat::Placement>>) {
    let mut copies = copies.to_vec();
    let mut prof = [0.0f64; 3];
    let mut curves: Vec<Curve> = Vec::with_capacity(prepared.len());
    let mut run_guides: Vec<Vec<Guide>> = Vec::with_capacity(prepared.len());
    let mut guides = Guides::new(&options.disabled_guides, &options.forced_guides);
    let mut plans: Vec<Option<crate::trace::RunPlan>> = Vec::with_capacity(prepared.len());
    for (i, (run, styles)) in prepared.iter().zip(styles).enumerate() {
        if copies[i].is_some() {
            // Drawn from its master once that one is drawn.
            curves.push(Curve { start: P::default(), segs: Vec::new() });
            run_guides.push(Vec::new());
            plans.push(None);
            continue;
        }
        if let Some(curve) = &region_shapes[i] {
            log_shape(report, run);
            curves.push(curve.clone());
            run_guides.push(Vec::new());
            plans.push(None);
            continue;
        }
        let t0 = clock();
        // A loose boundary (§9.5): tolerance and perception scale loosened, no raster guide.
        let (params, tau, run_models) = if run.loose {
            (FitParams { tolerance: params.tolerance * loosen, ..params }, taus[i] * loosen, &[][..])
        } else {
            (params, taus[i], models)
        };
        let mut seg = segmented_settings(run, tau, run_models, options);
        // Where the image is busy, a geometric primitive costs more (§12.2, M10).
        if let Some(b) = busy.filter(|b| b.any()) {
            let pts = run.pts();
            let k = pts.iter().map(|p| b.at(p.x, p.y)).sum::<f64>() / pts.len().max(1) as f64;
            seg.settings.busy = BUSY_COST * k * seg.settings.lambda;
        }
        let mut out = SegmentedReport::default();
        let mut plan =
            match plan_segmented(run, styles, params, &seg, &mut guides, &mut out, memo.as_deref_mut()) {
                Ok(plan) => plan,
                Err(curve) => {
                    log_shape(report, run);
                    curves.push(curve);
                    run_guides.push(Vec::new());
                    plans.push(None);
                    continue;
                }
            };
        let t1 = clock();
        prof[0] += t1 - t0;
        // A first drawing, for the verification (its guides and counts are dropped).
        let draw = |plan: &crate::trace::RunPlan| {
            let mut scratch = Guides::new(&options.disabled_guides, &options.forced_guides);
            let corners = plan.corner_moves(models);
            plan.emit(models, (None, None), &corners, &mut scratch, &mut SegmentedReport::default())
        };
        // Color budget (§3.5): the area tolerated under the perception scale stays within
        // 2 % × Scale of the shapes' area (pro rata of the run's length); beyond, the run is
        // traced again once with τ halved.
        let length = run.pts().len() as f64;
        if seg.settings.tau > 0.0 && out.tolerated > budgets[i] * length {
            seg.settings.tau /= 2.0;
            if let Ok(p) =
                plan_segmented(run, styles, params, &seg, &mut guides, &mut out, memo.as_deref_mut())
            {
                plan = p;
            }
            report.over_budget += 1;
        }
        // Verification (§12.3): a fit that strays from the boundary is traced once more with
        // λ and τ halved, every point counting at least as a measured one.
        let limit = params.tolerance + VERIFY_SLACK + params.relative * run.size();
        if !run.soft && run.deviation(styles, &draw(&plan)) > limit {
            seg.settings.lambda = (seg.settings.lambda / 2.0).max(2.0);
            seg.settings.tau /= 2.0;
            seg.var_cap = COVERAGE_VAR;
            if let Ok(p) =
                plan_segmented(run, styles, params, &seg, &mut guides, &mut out, memo.as_deref_mut())
            {
                plan = p;
            }
            report.retraced += 1;
        }
        prof[1] += clock() - t1;
        report.spans += out.counters.spans;
        report.exact_costs += out.counters.exact;
        report.memo_hits += out.counters.memo_hits;
        curves.push(Curve { start: P::default(), segs: Vec::new() });
        run_guides.push(Vec::new());
        plans.push(Some(plan));
    }
    // Stage I (§11): relations between the primitives of the whole image.
    let mut models = models.to_vec();
    report.relations =
        crate::trace::relations::regularize(&mut plans, &mut models, f64::from(options.geometry()));
    let models = models.as_slice();
    // Stage H (§10.5): the junctions move to where the primitives of their runs meet, then every
    // run is drawn.
    let moves = junction_moves(prepared, &plans, models, frame);
    let junction_at = |p: P| moves.get(&(p.x.to_bits(), p.y.to_bits())).copied();
    let t2 = clock();
    for i in 0..plans.len() {
        // A run's plan is freed once it is drawn.
        let Some(plan) = plans[i].take() else { continue };
        let pts = prepared[i].pts();
        let ends =
            if plan.open { (junction_at(pts[0]), junction_at(pts[pts.len() - 1])) } else { (None, None) };
        let corners = plan.corner_moves(models);
        let log = report.cracks.is_some().then(Vec::new);
        let mut out = SegmentedReport { log: log.clone(), ..SegmentedReport::default() };
        curves[i] = plan.emit(models, ends, &corners, &mut guides, &mut out);
        // Corners moved onto their primitives must not make the run stray from its points (a
        // sharp tip): drawn again with the corners in place.
        let run = &prepared[i];
        let tolerance = if run.loose { params.tolerance * loosen } else { params.tolerance };
        let limit = tolerance + VERIFY_SLACK + params.relative * run.size();
        if !corners.is_empty() && !run.soft && run.deviation(&styles[i], &curves[i]) > limit {
            guides.found.clear();
            out = SegmentedReport { log, ..SegmentedReport::default() };
            curves[i] = plan.emit(models, ends, &[], &mut guides, &mut out);
        }
        if let Some(log) = out.log.take() {
            let all = report.pieces_log.get_or_insert_with(Vec::new);
            all.extend(log.into_iter().map(|(k, p, x)| (k, p.into_iter().map(|q| (q.x, q.y)).collect(), x)));
        }
        run_guides[i] = std::mem::take(&mut guides.found);
        for (a, b) in report.pieces.iter_mut().zip(out.pieces) {
            *a += b;
        }
        for (a, b) in report.joins.iter_mut().zip(out.joins) {
            *a += b;
        }
        report.followed.extend(out.followed);
    }
    prof[2] += clock() - t2;
    laps.push(("fit: plan", prof[0]));
    laps.push(("fit: verify", prof[1]));
    laps.push(("fit: draw", prof[2]));
    // Copies of a repeated shape: their master's curve, moved (§11.4).
    for i in 0..prepared.len() {
        if let Some(p) = copies[i] {
            let m = &curves[p.master];
            curves[i] =
                Curve { start: p.apply(m.start), segs: m.segs.iter().map(|s| move_seg(*s, &p)).collect() };
            if report.cracks.is_some() {
                // The copy of a whole circle is that circle, moved.
                let params = prepared[p.master].circle().map_or([f64::NAN; 3], |(c, r)| {
                    let c = p.apply(c);
                    [c.x, c.y, r]
                });
                let pts = prepared[i].pts().iter().map(|q| (q.x, q.y)).collect();
                report.pieces_log.get_or_insert_with(Vec::new).push((4, pts, params));
            }
        }
    }
    // Check every geometric fit against the measured boundary: one that strays from it (a
    // shape imposed where the image does not have it) is replaced by the plain tracing, and
    // its guides are dropped.
    let mut replaced = vec![false; prepared.len()];
    for (i, run) in prepared.iter().enumerate() {
        let tolerance = if run.loose { params.tolerance * loosen } else { params.tolerance };
        let limit = tolerance + VERIFY_SLACK;
        // Only runs that got some geometry: a plain fit follows the points by construction.
        let geometric = region_shapes[i].is_some()
            || copies[i].is_some()
            || run.has_shape()
            || run.corners.iter().any(crate::fit::Corner::is_fillet)
            || run_guides[i].iter().any(|g| matches!(g.status, GuideStatus::Followed | GuideStatus::Forced));
        if run.soft
            || !geometric
            || run.deviation(&styles[i], &curves[i]) <= limit + params.relative * run.size()
        {
            continue;
        }
        copies[i] = None;
        replaced[i] = true;
        curves[i] = fit_plain(run, &styles[i], FitParams { tolerance, ..params }, &Guides::default());
        if !run.closed {
            // Its junctions may have moved with the neighboring runs (stage H).
            let pts = run.pts();
            let (a, b) = (pts[0], pts[pts.len() - 1]);
            curves[i].set_ends(junction_at(a).unwrap_or(a), junction_at(b).unwrap_or(b));
        }
        run_guides[i].clear();
    }
    // A master whose curve was replaced has no copies (their curves stay those of its fit).
    for copy in &mut copies {
        if copy.is_some_and(|p| replaced[p.master]) {
            *copy = None;
        }
    }
    (curves, run_guides.into_iter().flatten().collect(), copies)
}

/// A segment of a master's curve moved onto a copy.
fn move_seg(s: Seg, p: &crate::regular::repeat::Placement) -> Seg {
    match s {
        Seg::Line(e) => Seg::Line(p.apply(e)),
        Seg::Cubic(c1, c2, e) => Seg::Cubic(p.apply(c1), p.apply(c2), p.apply(e)),
    }
}

/// In the log of the pieces, a run drawn by a whole circle or ellipse (kind 4).
fn log_shape(report: &mut AssocReport, run: &Prepared) {
    if report.cracks.is_some() {
        let pts = run.pts().iter().map(|p| (p.x, p.y)).collect();
        let params = run.circle().map_or([f64::NAN; 3], |(c, r)| [c.x, c.y, r]);
        report.pieces_log.get_or_insert_with(Vec::new).push((4, pts, params));
    }
}

/// A junction's position, the primitives that end there, those fixed by stage I, and whether a
/// run that ends there is not segmented.
type Ends = (P, Vec<crate::trace::Prim>, Vec<crate::trace::Prim>, bool);

/// Where the junctions of the segmented runs move (§10.5): to the point where the primitives that
/// end there meet, keyed by the bits of their position. A junction where a run not segmented
/// ends (a whole shape) stays; a junction where one primitive fixed by stage I
/// ends goes onto it.
fn junction_moves(
    prepared: &[Prepared],
    plans: &[Option<crate::trace::RunPlan>],
    models: &[crate::trace::attach::GuideModel],
    (w, h): (f64, f64),
) -> BTreeMap<(u64, u64), P> {
    let key = |p: P| (p.x.to_bits(), p.y.to_bits());
    // Per junction: its position, the primitives that end there, those fixed by stage I, and
    // whether a run that ends there is not segmented.
    let mut at: BTreeMap<(u64, u64), Ends> = BTreeMap::new();
    for (run, plan) in prepared.iter().zip(plans) {
        if run.closed {
            continue;
        }
        let pts = run.pts();
        for (last, p) in [(false, pts[0]), (true, pts[pts.len() - 1])] {
            let entry = at.entry(key(p)).or_insert_with(|| (p, Vec::new(), Vec::new(), false));
            match plan.as_ref().map(|plan| (plan.end_prim(models, last), plan.end_regular(last))) {
                Some((Ok(prim), regular)) => {
                    if regular {
                        entry.2.extend(prim);
                    }
                    entry.1.extend(prim);
                }
                _ => entry.3 = true,
            }
        }
    }
    at.into_iter()
        .filter(|(_, (_, _, _, frozen))| !frozen)
        .filter_map(|(k, (p, prims, regular, _))| {
            // A junction on the image frame stays on it. A junction where only one primitive ends,
            // fixed by a relation (a line shared by several boundaries), goes onto it.
            let mut x = match (&prims[..], &regular[..]) {
                ([_], [only]) => {
                    Some(only.project(p)).filter(|x| (*x - p).len() <= crate::trace::MAX_MEET_SHIFT)
                }
                _ => crate::trace::meet(&prims, p),
            }?;
            if p.x <= 0.0 || p.x >= w {
                x.x = p.x;
            }
            if p.y <= 0.0 || p.y >= h {
                x.y = p.y;
            }
            Some((k, x))
        })
        .collect()
}

/// \[theory] Variance (px²) of a boundary point whose coverage could not be measured: the crack itself, a
/// uniform error over a pixel.
const UNMEASURED_VAR: f64 = 1.0 / 12.0;
/// \[taste] Variance (px²) of a coverage point off any measured edge (posterization edge).
const COVERAGE_VAR: f64 = 0.01;
/// \[numeric] Variance (px²) of a point on the image frame (exact).
const FRAME_VAR: f64 = 0.02 * 0.02;
/// \[taste] Systematic error (px) of a coverage point on a measured edge, added to the edge point's
/// variance (the palette colors are not exactly those of the two sides).
const COVERAGE_SYS: f64 = 0.05;

/// The settings of the segmented tracer for one run (§3.3): λ from the Geometry setting between
/// G-AIC and G-MDL, with L the diagonal of the run's bounding box and σ̄ the median standard
/// deviation of its points; τ the perception scale of the shapes on both sides.
fn segmented_settings<'a>(
    run: &Prepared,
    tau: f64,
    models: &'a [crate::trace::attach::GuideModel],
    options: &Options,
) -> Segmented<'a> {
    use crate::trace::criterion::{SMOOTHING_RHO, lambda};
    let mut var: Vec<f64> = if run.var.is_empty() { vec![COVERAGE_VAR] } else { run.var.to_vec() };
    var.sort_by(f64::total_cmp);
    let median = var[var.len() / 2];
    Segmented {
        settings: crate::trace::segment::Settings {
            lambda: lambda(f64::from(options.geometry()), 2.0 * run.size(), median.sqrt()),
            busy: 0.0,
            tau,
            rho: SMOOTHING_RHO.to_vec(),
            bans: Vec::new(),
            beta: BRIDGE_SHARE * f64::from(options.scale()),
            ellipses: options.experimental.ellipses,
        },
        models,
        default_var: COVERAGE_VAR,
        var_cap: f64::INFINITY,
    }
}

/// \[calibration] Extra cost of a geometric primitive per unit of local busyness `κ_loc`, in units of λ (§12.2,
/// M10; calibration on the "local adaptation" scene of §13.2).
const BUSY_COST: f64 = 20.0;

/// \[taste] Longest share of a piece that bridged details may cover, at Scale = 1 (§3.5 β).
const BRIDGE_SHARE: f64 = 0.1;

/// \[perception] Share of a shape's area that the tolerated deviations may move, at Scale = 1 (§3.5).
const COLOR_BUDGET: f64 = 0.02;

/// Perception scale `τ_perc` of every run (§3.5): each region gets
/// `min(ρ · min(diagonal, 20 × thickness), τ_abs)`, thickness = 2 × area / perimeter; a run takes
/// the smaller value of the regions on its two sides. Also the color budget of each run, in px²
/// per unit of length: 2 % × Scale of the region's area over its perimeter.
fn perception_scales(cycles: &[Vec<Cycle>], prepared: &[Prepared], scale: f64) -> (Vec<f64>, Vec<f64>) {
    let mut taus = vec![f64::INFINITY; prepared.len()];
    let mut budgets = vec![f64::INFINITY; prepared.len()];
    for region in cycles {
        let (mut lo, mut hi) = (P::new(f64::MAX, f64::MAX), P::new(f64::MIN, f64::MIN));
        let (mut area, mut perimeter) = (0.0, 0.0);
        for cycle in region {
            area -= cycle.area;
            for &(idx, _) in &cycle.runs {
                let pts = prepared[idx].pts();
                perimeter += pts.len() as f64;
                if cycle.area < 0.0 {
                    for p in pts {
                        lo = P::new(lo.x.min(p.x), lo.y.min(p.y));
                        hi = P::new(hi.x.max(p.x), hi.y.max(p.y));
                    }
                }
            }
        }
        if perimeter <= 0.0 {
            continue;
        }
        let diag = if hi.x >= lo.x { (hi - lo).len() } else { 0.0 };
        let tau = crate::trace::criterion::tau_perc(scale, diag, 2.0 * area.max(0.0) / perimeter);
        let budget = COLOR_BUDGET * scale * area.max(0.0) / perimeter;
        for cycle in region {
            for &(idx, _) in &cycle.runs {
                taus[idx] = taus[idx].min(tau);
                budgets[idx] = budgets[idx].min(budget);
            }
        }
    }
    for (t, b) in taus.iter_mut().zip(&mut budgets) {
        if !t.is_finite() {
            *t = 0.0;
        }
        if !b.is_finite() {
            *b = 0.0;
        }
    }
    (taus, budgets)
}

/// Corners on the image frame are not shape corners: always sharp, never counted. A rounding
/// of the drawing whose apex falls on the frame stays a corner of the drawing, unless the
/// boundary really passes by the apex (a frame corner seen as a tiny rounding).
fn split_frame_corners(prepared: &mut Prepared, (w, h): (f64, f64)) {
    let on_frame = |p: P| p.x <= 0.01 || p.y <= 0.01 || p.x >= w - 0.01 || p.y >= h - 0.01;
    let passes_by = |apex: P| prepared.pts().iter().any(|&p| (p - apex).len() <= 1.0);
    let (frame, corners): (Vec<_>, Vec<_>) =
        prepared.corners.iter().partition(|c| on_frame(c.apex) && (!c.is_fillet() || passes_by(c.apex)));
    (prepared.frame, prepared.corners) = (frame, corners);
}

/// \[taste] A geometric fit may stray this far (px) beyond the fit tolerance from the measured
/// boundary (its points carry some noise); farther, it is not what the image shows.
const VERIFY_SLACK: f64 = 0.6;

/// \[taste] Region outlines with fewer points (hatching strokes, specks) are not regularized.
const MIN_REGULARIZED_POINTS: usize = 32;

/// \[taste] Points blended from the original toward the regularized outline next to a junction (the
/// junction itself does not move: other runs end there).
const JUNCTION_BLEND: f64 = 4.0;

/// Stage I on the isolated shapes (§11.1, §11.4, phase P6a): copies of one shape are drawn from
/// their master (whose outline becomes the mean of the group), each other shape that is
/// symmetric is made so, and circles and ellipses become exact.
fn finish_isolated_regular(runs: &mut Runs, taus: &[f64], x: crate::Experimental) {
    let isolated = std::mem::take(&mut runs.isolated);
    if runs.geometry <= 0.0 {
        runs.isolated = isolated;
        finish_isolated_plain(runs);
        return;
    }
    // The points to compare: the matched edge point where the coverage is not measured
    // (transparency, a third color), as stage G takes them (§9.4); their variances.
    let mut subst: Vec<Vec<bool>> = Vec::with_capacity(isolated.len());
    let mut loops: Vec<Vec<P>> = Vec::with_capacity(isolated.len());
    let mut var_lists: Vec<Vec<f64>> = Vec::with_capacity(isolated.len());
    for (idx, _, mids) in &isolated {
        let run = &runs.prepared[*idx];
        let n = mids.len();
        let known = run.var.len() == n;
        let edges = known && run.edge.len() == n && run.edge_var.len() == n && run.measured.len() == n;
        let take: Vec<bool> =
            (0..n).map(|i| edges && !run.measured[i] && run.edge_var[i].is_finite()).collect();
        loops.push((0..n).map(|i| if take[i] { run.edge[i] } else { mids[i] }).collect());
        var_lists.push(
            (0..n)
                .map(|i| match (take[i], known) {
                    (true, _) => run.edge_var[i],
                    (false, true) => run.var[i],
                    (false, false) => COVERAGE_VAR,
                })
                .collect(),
        );
        subst.push(take);
    }
    let vars: Vec<&[f64]> = var_lists.iter().map(Vec::as_slice).collect();
    let run_taus: Vec<f64> = isolated.iter().map(|(idx, _, _)| taus[*idx]).collect();
    let (placements, means) = if x.repeats {
        crate::regular::repeat::group(&loops, &vars, &run_taus, &mut runs.guides)
    } else {
        (vec![None; loops.len()], vec![None; loops.len()])
    };
    // Placements by run index.
    let index: Vec<usize> = isolated.iter().map(|(idx, _, _)| *idx).collect();
    for (k, ((idx, vertices, mids), (placement, mean))) in
        isolated.into_iter().zip(placements.into_iter().zip(means)).enumerate()
    {
        if let Some(mut p) = placement {
            p.master = index[p.master];
            runs.copies[idx] = Some(p);
            continue;
        }
        let (best, var) = mean.unwrap_or_else(|| (loops[k].clone(), var_lists[k].clone()));
        let found = if x.symmetries {
            crate::regular::symmetry::symmetrize(&best, &var, taus[idx], &mut runs.guides)
        } else {
            None
        };
        let (best, var) = match found {
            Some(sym) => (sym.pts, sym.var),
            None => (best, var),
        };
        // The boundary points move as the compared points did (edge points with them).
        let n = mids.len();
        let same = best.len() == n;
        let new_mids: Vec<P> =
            if same { (0..n).map(|i| mids[i] + (best[i] - loops[k][i])).collect() } else { best.clone() };
        let mut prepared = prepare(&vertices, &new_mids, (P::default(), P::default()), true);
        let old_var = runs.prepared[idx].var.clone();
        prepared.take_status_moved(&mut runs.prepared[idx]);
        if same && prepared.edge_var.len() == n && old_var.len() == n {
            prepared.var = old_var;
            let edge_var = std::rc::Rc::make_mut(&mut prepared.edge_var);
            let point_var = std::rc::Rc::make_mut(&mut prepared.var);
            for i in 0..n {
                if subst[k][i] {
                    edge_var[i] = var[i];
                } else {
                    point_var[i] = var[i];
                }
            }
        } else {
            prepared.var = var.into();
        }
        prepared.detect_shape(runs.geometry, runs.relative, &mut runs.guides);
        prepared.add_fillet_corners(arc_tolerance(runs.geometry), runs.relative, &runs.guides);
        runs.prepared[idx] = prepared;
    }
    relate_whole_circles(runs, &index);
}

/// Whole circles among the isolated shapes `index`: common centers and equal radii (§11.1).
fn relate_whole_circles(runs: &mut Runs, index: &[usize]) {
    let round: Vec<usize> = index.iter().copied().filter(|&i| runs.prepared[i].circle().is_some()).collect();
    let fallback: Vec<Vec<f64>> = round
        .iter()
        .map(|&i| {
            let r = &runs.prepared[i];
            if r.var.len() == r.pts().len() { Vec::new() } else { vec![COVERAGE_VAR; r.pts().len()] }
        })
        .collect();
    let items: Vec<(P, f64, &[P], &[f64])> = round
        .iter()
        .zip(&fallback)
        .filter_map(|(&i, f)| {
            let r = &runs.prepared[i];
            let (c, radius) = r.circle()?;
            Some((c, radius, r.pts(), if f.is_empty() { r.var.as_slice() } else { f.as_slice() }))
        })
        .collect();
    let solved = crate::trace::relations::whole_circles(&items, runs.geometry, &mut runs.report.relations);
    for (&i, s) in round.iter().zip(solved) {
        if let Some((c, r)) = s {
            runs.prepared[i].set_circle(c, r);
        }
    }
}

/// Symmetries of region outlines made of several runs (shapes that touch other colors, §11.1):
/// the outline is made symmetric as a whole; each run takes its part, its end junctions staying in
/// place, and is prepared again. A run shared by two symmetric outlines follows the first one.
fn symmetrize_regions(cycles: &[Vec<Cycle>], runs: &mut Runs, taus: &[f64], size: (f64, f64)) {
    if runs.geometry <= 0.0 {
        return;
    }
    let mut claimed = vec![false; runs.prepared.len()];
    for cycle in cycles.iter().flatten() {
        if cycle.runs.len() < 2
            || cycle.runs.iter().any(|&(i, _)| runs.border[i] || runs.prepared[i].soft)
            || cycle.runs.iter().map(|&(i, _)| runs.prepared[i].pts().len()).sum::<usize>()
                < MIN_REGULARIZED_POINTS
        {
            continue;
        }
        let (mut outline, mut var) = (Vec::new(), Vec::new());
        let mut tau = f64::INFINITY;
        for &(idx, reversed) in &cycle.runs {
            let run = &runs.prepared[idx];
            let mut p = run.pts().to_vec();
            let mut v = if run.var.len() == p.len() { run.var.to_vec() } else { vec![COVERAGE_VAR; p.len()] };
            if reversed {
                p.reverse();
                v.reverse();
            }
            p.pop(); // the next run starts there (the first one, for the last run)
            v.pop();
            outline.extend(p);
            var.extend(v);
            tau = tau.min(taus[idx]);
        }
        let Some(sym) = crate::regular::symmetry::symmetrize(&outline, &var, tau, &mut runs.guides) else {
            continue;
        };
        let (target, target_var) = (sym.pts, sym.var);
        let total = target.len();
        let mut base = 0;
        for &(idx, reversed) in &cycle.runs {
            let mut orig = runs.prepared[idx].pts().to_vec();
            if reversed {
                orig.reverse();
            }
            let m = orig.len() - 1;
            if !claimed[idx] {
                let mut pts: Vec<P> = (0..=m)
                    .map(|j| {
                        let w = (j.min(m - j) as f64 / JUNCTION_BLEND).min(1.0);
                        orig[j] + (target[(base + j) % total] - orig[j]) * w
                    })
                    .collect();
                if pts.iter().zip(&orig).any(|(a, b)| (*a - *b).len() > 1e-6) {
                    // The variances of the moved points (blended as the points are).
                    let old_var = &runs.prepared[idx].var;
                    let mut var: Vec<f64> = if old_var.len() == m + 1 {
                        let mut v = old_var.to_vec();
                        if reversed {
                            v.reverse();
                        }
                        (0..=m)
                            .map(|j| {
                                let w = (j.min(m - j) as f64 / JUNCTION_BLEND).min(1.0);
                                v[j] + (target_var[(base + j) % total] - v[j]) * w
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    if reversed {
                        pts.reverse();
                        var.reverse();
                    }
                    let mut prepared = prepare(
                        &vec![(0, 0); pts.len() - 1],
                        &pts[1..pts.len() - 1],
                        (pts[0], pts[pts.len() - 1]),
                        false,
                    );
                    prepared.take_status_moved(&mut runs.prepared[idx]);
                    if prepared.var.len() == var.len() {
                        prepared.var = var.into();
                    }
                    prepared.add_fillet_corners(arc_tolerance(runs.geometry), runs.relative, &runs.guides);
                    split_frame_corners(&mut prepared, size);
                    runs.prepared[idx] = prepared;
                }
                claimed[idx] = true;
            }
            base += m;
        }
    }
}

/// Finish the isolated shapes without stage I (Geometry = 0, or where the image is busy): circles
/// and ellipses within the Geometry setting become exact, the others are only candidates.
fn finish_isolated_plain(runs: &mut Runs) {
    for (idx, vertices, mids) in std::mem::take(&mut runs.isolated) {
        let mut prepared = prepare(&vertices, &mids, (P::default(), P::default()), true);
        prepared.take_status(&mut runs.prepared[idx]);
        prepared.detect_shape(runs.geometry, runs.relative, &mut runs.guides);
        prepared.add_fillet_corners(arc_tolerance(runs.geometry), runs.relative, &runs.guides);
        runs.prepared[idx] = prepared;
    }
}

/// Circles and ellipses that whole region outlines (cycles of two runs or more) follow. Each run
/// of such an outline becomes the matching part of the shape, between its own end junctions
/// (shared with the other runs that meet there, so nothing opens). A run claimed by two shapes
/// keeps the best-fitting one. Returns the curve of each run that a shape replaces; those runs
/// lose their corner candidates.
fn region_shapes(cycles: &[Vec<Cycle>], runs: &mut Runs) -> Vec<Option<Curve>> {
    let mut fits = Vec::new();
    for cycle in cycles
        .iter()
        .flatten()
        .filter(|c| c.runs.len() >= 2 && c.runs.iter().all(|&(i, _)| !runs.prepared[i].soft))
    {
        let mut pts = Vec::new();
        for &(idx, reversed) in &cycle.runs {
            let mut p = runs.prepared[idx].pts().to_vec();
            if reversed {
                p.reverse();
            }
            // Each run starts where the previous one ended.
            let skip = usize::from(!pts.is_empty());
            pts.extend(p.into_iter().skip(skip));
        }
        let strict = crate::shape::fit_round(&pts, runs.geometry, runs.relative);
        let within = strict.is_some();
        if let Some((ellipse, _)) =
            strict.or_else(|| crate::shape::fit_round(&pts, CANDIDATE_GEOMETRY, runs.relative))
        {
            let rms = (pts.iter().map(|&p| sq(ellipse.distance(p))).sum::<f64>() / pts.len() as f64).sqrt();
            fits.push((rms, ellipse, within, cycle.runs.iter().map(|&(i, _)| i).collect::<Vec<_>>()));
        }
    }
    fits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Option<Curve>> = vec![None; runs.prepared.len()];
    // Which shape each run follows (the best fitting one that claims it).
    let mut claims: Vec<(crate::shape::Ellipse, Vec<usize>)> = Vec::new();
    for (_, ellipse, within, members) in fits {
        // Both sides of an outline find the same shape: one guide.
        let top = ellipse.top();
        let seen =
            runs.guides.found.iter().any(|g| {
                g.kind == ellipse.kind() && (P::new(f64::from(g.x), f64::from(g.y)) - top).len() < 1.0
            });
        if seen || !runs.guides.add(ellipse.kind(), top, ellipse.guide(), within) {
            continue;
        }
        let mine: Vec<usize> = members.into_iter().filter(|&i| out[i].is_none()).collect();
        for &idx in &mine {
            out[idx] = Some(Curve { start: P::default(), segs: Vec::new() }); // claimed
        }
        claims.push((ellipse, mine));
    }
    // The junctions of a shape's runs move onto the shape (the first shape that reaches a
    // junction places it), and every run that ends there follows: the outline is exact all
    // the way round, and neighbors stay watertight.
    let key = |p: P| (p.x.to_bits(), p.y.to_bits());
    let mut moves: BTreeMap<(u64, u64), P> = BTreeMap::new();
    for (ellipse, mine) in &claims {
        for &idx in mine {
            let p = runs.prepared[idx].pts();
            for end in [p[0], p[p.len() - 1]] {
                moves.entry(key(end)).or_insert_with(|| ellipse.nearest(end));
            }
        }
    }
    if !moves.is_empty() {
        for run in runs.prepared.iter_mut().filter(|r| !r.closed) {
            let p = run.pts();
            let (a, b) = (p[0], p[p.len() - 1]);
            let (na, nb) = (moves.get(&key(a)).copied(), moves.get(&key(b)).copied());
            if na.is_some() || nb.is_some() {
                run.set_ends(na.unwrap_or(a), nb.unwrap_or(b));
            }
        }
    }
    for (ellipse, mine) in &claims {
        for &idx in mine {
            let run = &mut runs.prepared[idx];
            let p = run.pts();
            let length: f64 = p.windows(2).map(|w| (w[1] - w[0]).len()).sum();
            out[idx] = Some(ellipse.arc(p[0], p[p.len() - 1], length));
            run.corners.clear();
        }
    }
    out
}

#[allow(clippy::too_many_lines)]
fn trace_cycle(
    grid: &Grid,
    edge_point: &EdgePoint,
    start: (i64, i64, u8),
    c: u32,
    visited: &mut [bool],
    runs: &mut Runs,
) -> Cycle {
    // 1. Walk the crack edges with `c` on the left (4-connectivity turn rule).
    let mut edges = Vec::new();
    let (mut x, mut y, mut d) = start;
    loop {
        let (id, canonical) = grid.edge_id(x, y, d);
        visited[(id * 2 + u64::from(!canonical)) as usize] = true;
        edges.push((x, y, d));
        x += STEP[d as usize].0;
        y += STEP[d as usize].1;
        let (fl, fr) = grid.sides(x, y, d);
        d = if fl != c {
            (d + 3) % 4
        } else if fr == c {
            (d + 1) % 4
        } else {
            d
        };
        if (x, y, d) == start {
            break;
        }
    }
    let n = edges.len();
    let mut area = 0.0;
    for (i, &(x0, y0, _)) in edges.iter().enumerate() {
        let (x1, y1, _) = edges[(i + 1) % n];
        area += (x0 * y1 - x1 * y0) as f64;
    }
    let (sx, sy, sd) = edges[0];
    let outside = match sd {
        0 => (sx, sy),
        1 => (sx - 1, sy),
        2 => (sx - 1, sy - 1),
        _ => (sx, sy - 1),
    };

    // 2. Cut at junctions; fit each run once, keyed by its smallest edge id.
    let junctions: Vec<usize> = (0..n).filter(|&i| grid.degree(edges[i].0, edges[i].1) >= 3).collect();
    let mut out = Vec::new();
    if junctions.is_empty() {
        out.push(lookup_run(grid, edge_point, &edges, true, runs));
    } else {
        for (k, &a) in junctions.iter().enumerate() {
            let b = junctions[(k + 1) % junctions.len()];
            let len = (b + n - a - 1) % n + 1;
            let run: Vec<_> = (0..len).map(|i| edges[(a + i) % n]).collect();
            out.push(lookup_run(grid, edge_point, &run, false, runs));
        }
    }
    Cycle { runs: out, area: area / 2.0, outside_pixel: outside }
}

/// Per crack of a run: variance of its boundary point (§3.1), the position of the matched edge
/// point on the crack axis and that point's variance (NaN when none, §9.4).
fn point_statistics(
    grid: &Grid,
    edge_point: &EdgePoint,
    vertices: &[(i64, i64)],
    measured: &[(P, bool)],
    status: &crate::assoc::RunStatus,
) -> (Vec<f64>, Vec<P>, Vec<f64>) {
    let n = vertices.len();
    let count = measured.len();
    let mut var = Vec::with_capacity(count);
    let mut edge = Vec::with_capacity(count);
    let mut edge_var = Vec::with_capacity(count);
    let inside = |p: (i64, i64)| p.0 >= 0 && p.1 >= 0 && p.0 < grid.w && p.1 < grid.h;
    for (i, &(p, ok)) in measured.iter().enumerate() {
        let q = status.matched[i];
        let (a, b) = (vertices[i], vertices[(i + 1) % n]);
        let d = match (b.0 - a.0, b.1 - a.1) {
            (1, 0) => 0,
            (0, 1) => 1,
            (-1, 0) => 2,
            _ => 3,
        };
        let (l, r) = Grid::side_pixels(a.0, a.1, d);
        if !inside(l) || !inside(r) {
            // The image frame: exact.
            var.push(FRAME_VAR);
            edge.push(p);
            edge_var.push(f64::NAN);
            continue;
        }
        let (v, e, ev) = match (edge_point.assoc, q) {
            (Some(assoc), q) if q != crate::assoc::NONE => {
                let points = &assoc.edges().points;
                let ev = points.variance(q as usize) + sq(COVERAGE_SYS);
                let crack_mid = P::new((a.0 + b.0) as f64 * 0.5, (a.1 + b.1) as f64 * 0.5);
                let axis = P::new(-((b.1 - a.1) as f64), (b.0 - a.0) as f64);
                let qp = P::new(points.x[q as usize], points.y[q as usize]);
                let qn = P::new(f64::from(points.nx[q as usize]), f64::from(points.ny[q as usize]));
                let along = axis.dot(qn);
                let s = if along.abs() < 0.3 { f64::NAN } else { (qp - crack_mid).dot(qn) / along };
                let (e, ev) =
                    if s.abs() <= MAX_EDGE_SHIFT { (crack_mid + axis * s, ev) } else { (p, f64::NAN) };
                // A measured coverage point: the edge point's noise (capped: the flanks of a thin
                // stroke are poorly localized by the edge detector, not by the coverage) and
                // the coverage's own systematic error.
                let v = points.variance(q as usize).min(COVERAGE_VAR) + sq(COVERAGE_SYS);
                (if ok { v } else { UNMEASURED_VAR }, e, ev)
            }
            _ => (if ok { COVERAGE_VAR } else { UNMEASURED_VAR }, p, f64::NAN),
        };
        var.push(v);
        edge.push(e);
        edge_var.push(ev);
    }
    (var, edge, edge_var)
}

/// `v`, one value per crack edge of a run; an open run gets the values `ends(&v)` for its two end
/// junctions, before and after (closed: `v` as it is). Allocated at its exact length.
fn framed<T: Copy>(v: Vec<T>, closed: bool, ends: impl FnOnce(&[T]) -> (T, T)) -> Vec<T> {
    if closed {
        return v;
    }
    let (first, last) = ends(&v);
    let mut out = Vec::with_capacity(v.len() + 2);
    out.push(first);
    out.extend_from_slice(&v);
    out.push(last);
    out
}

/// Find or fit the run made of `edges` (as traversed); returns (run index, reversed?).
fn lookup_run(
    grid: &Grid,
    edge_point: &EdgePoint,
    edges: &[(i64, i64, u8)],
    closed: bool,
    runs: &mut Runs,
) -> (usize, bool) {
    let ids: Vec<(u64, bool)> = edges.iter().map(|&(x, y, d)| grid.edge_id(x, y, d)).collect();
    let (pos, &(key, canonical)) =
        ids.iter().enumerate().min_by_key(|(_, (id, _))| *id).expect("a run has at least one edge");
    let reversed = !canonical;
    if let Some(&idx) = runs.index.get(&key) {
        return (idx, reversed);
    }
    // Vertices in canonical orientation.
    let end = |&(x, y, d): &(i64, i64, u8)| (x + STEP[d as usize].0, y + STEP[d as usize].1);
    let mut vertices: Vec<(i64, i64)> = edges.iter().map(|&(x, y, _)| (x, y)).collect();
    if !closed {
        vertices.push(end(&edges[edges.len() - 1]));
    }
    if closed {
        vertices.rotate_left(pos);
    }
    if reversed {
        vertices.reverse();
        if closed {
            // [v0, v1, …] traversed backwards: the canonical loop starts at v1, then v0.
            vertices.rotate_right(2);
        }
    }
    let n = vertices.len();
    let count = if closed { n } else { n - 1 };
    let measured: Vec<(P, bool)> =
        (0..count).map(|i| edge_point.at_measured(vertices[i], vertices[(i + 1) % n])).collect();
    let mids: Vec<P> = measured.iter().map(|m| m.0).collect();
    let ends = (edge_point.junction(grid, vertices[0]), edge_point.junction(grid, vertices[n - 1]));
    let idx = runs.prepared.len();
    // Boundaries along the image frame keep their straight frame edges as they are; isolated
    // shapes are finished once all of them are known (see `finish_isolated`).
    let on_border = vertices.iter().any(|&(x, y)| x == 0 || y == 0 || x == grid.w || y == grid.h);
    // Status of each crack edge (§9.3); without edge points every boundary is a real edge.
    let status = match edge_point.assoc {
        Some(assoc) => associate(grid, assoc, &vertices, &mids, closed, &mut runs.report),
        None => crate::assoc::RunStatus { matched: vec![crate::assoc::NONE; count], real: vec![true; count] },
    };
    let (var, edge, edge_var) = point_statistics(grid, edge_point, &vertices, &measured, &status);
    let real = status.real;
    let real_count = real.iter().filter(|&&r| r).count();
    // Whole-shape geometry (circles, symmetries, regularization) needs a boundary that is
    // mostly a real edge; the fit itself follows the status of each sub-piece.
    let soft = 2 * real_count < count;
    if closed && !on_border && !soft {
        runs.isolated.push((idx, vertices.clone(), mids.clone()));
    }
    let mut prepared = prepare(&vertices, &mids, ends, closed);
    prepared.soft = soft;
    // An open run's end junctions take the values of their crack. Each vector is built at its
    // exact length: the topology of a session keeps them.
    let pts = prepared.pts();
    let (e0, en) = if closed { (P::default(), P::default()) } else { (pts[0], pts[count + 1]) };
    prepared.var = framed(var, closed, |v| (v[0], v[v.len() - 1])).into();
    prepared.measured = framed(measured.iter().map(|m| m.1).collect(), closed, |_| (true, true)).into();
    prepared.matched = framed(status.matched, closed, |_| (crate::assoc::NONE, crate::assoc::NONE)).into();
    prepared.edge = framed(edge, closed, |_| (e0, en)).into();
    prepared.edge_var = framed(edge_var, closed, |_| (f64::NAN, f64::NAN)).into();
    if real_count < count {
        // Posterization status per boundary point (an open run's ends follow their crack).
        let poster: Vec<bool> = real.iter().map(|&r| !r).collect();
        prepared.poster = framed(poster, closed, |v| (v[0], v[v.len() - 1])).into();
    }
    runs.prepared.push(prepared);
    runs.border.push(on_border);
    runs.index.insert(key, idx);
    (idx, reversed)
}

/// Status of each crack edge of a run (`true`: real edge), from its association with the edge
/// points (§9.2–9.3); counted in `report`.
fn associate(
    grid: &Grid,
    assoc: &Association,
    vertices: &[(i64, i64)],
    mids: &[P],
    closed: bool,
    report: &mut AssocReport,
) -> crate::assoc::RunStatus {
    let n = vertices.len();
    let cracks: Vec<Crack> = mids
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let (a, b) = (vertices[i], vertices[(i + 1) % n]);
            let d = match (b.0 - a.0, b.1 - a.1) {
                (1, 0) => 0,
                (0, 1) => 1,
                (-1, 0) => 2,
                _ => 3,
            };
            let (l, r) = Grid::side_pixels(a.0, a.1, d);
            Crack { p: (m.x, m.y), a: l, b: r }
        })
        .collect();
    let zones = Zones { w: grid.w, h: grid.h, comp: grid.comp };
    let status = assoc.run(&zones, &cracks, closed);
    let inside = |p: (i64, i64)| p.0 >= 0 && p.1 >= 0 && p.0 < grid.w && p.1 < grid.h;
    let mut counts = [0u64; 2];
    for (crack, &real) in cracks.iter().zip(&status.real) {
        if inside(crack.a) && inside(crack.b) {
            counts[usize::from(real)] += 1;
            if let Some(log) = report.cracks.as_mut() {
                log.push((crack.p.0 as f32, crack.p.1 as f32, real));
            }
        } else {
            report.frame += 1;
        }
    }
    report.posterization += counts[0];
    report.real += counts[1];
    match counts {
        [0, _] => report.runs_real += 1,
        [_, 0] => report.runs_posterization += 1,
        _ => report.runs_mixed += 1,
    }
    status
}

/// Where a boundary crosses a crack edge. Pixels on both sides are mixes of their two region
/// colors (anti-aliasing, blur); their coverage locates the 50 % transition between the two
/// pixel centers, so the boundary moves off the pixel grid by up to [`MAX_SHIFT`] px.
struct EdgePoint<'a> {
    q: &'a Quantized,
    image: Option<&'a RgbaImage>,
    w: i64,
    h: i64,
    /// Edge points of the source image, to tell real edges from posterization edges.
    assoc: Option<&'a Association<'a>>,
}

/// \[theory] Largest sub-pixel shift: keeps neighboring boundaries from crossing.
const MAX_SHIFT: f64 = 0.45;
/// \[taste] Largest shift (px) of a matched edge point along the crack axis for it to stand for the
/// boundary point (§9.4).
const MAX_EDGE_SHIFT: f64 = 0.75;
/// \[taste] Largest distance of a pixel color from the segment between its two region colors, relative
/// to the segment length, for its coverage to be trusted.
const OFF_SEGMENT: f64 = 0.25;

impl EdgePoint<'_> {
    /// A junction sits at the mean of the boundary points of its incident crack edges, so the
    /// runs that meet there all end at the same sub-pixel position. Image-border vertices stay
    /// on the border.
    fn junction(&self, grid: &Grid, v: (i64, i64)) -> P {
        let vertex = P::new(v.0 as f64, v.1 as f64);
        if v.0 == 0 || v.1 == 0 || v.0 == self.w || v.1 == self.h || self.image.is_none() {
            return vertex;
        }
        let (mut sum, mut n) = (P::default(), 0.0);
        for d in 0..4u8 {
            if grid.vertex_edge_exists(v.0, v.1, d) {
                let s = STEP[d as usize];
                let m = self.at(v, (v.0 + s.0, v.1 + s.1));
                // The edge point lies half a pixel along the edge: keep only its normal shift.
                sum = sum + vertex + (m - (vertex + P::new(s.0 as f64 * 0.5, s.1 as f64 * 0.5)));
                n += 1.0;
            }
        }
        if n == 0.0 { vertex } else { sum * (1.0 / n) }
    }

    fn at(&self, a: (i64, i64), b: (i64, i64)) -> P {
        self.at_measured(a, b).0
    }

    /// [`EdgePoint::at`], and whether the coverage could be measured.
    fn at_measured(&self, a: (i64, i64), b: (i64, i64)) -> (P, bool) {
        let mid = P::new((a.0 + b.0) as f64 * 0.5, (a.1 + b.1) as f64 * 0.5);
        let d = match (b.0 - a.0, b.1 - a.1) {
            (1, 0) => 0,
            (0, 1) => 1,
            (-1, 0) => 2,
            _ => 3,
        };
        let (l, r) = Grid::side_pixels(a.0, a.1, d);
        match self.shift(l, r) {
            Some(e) => (mid + P::new((r.0 - l.0) as f64, (r.1 - l.1) as f64) * e, true),
            None => (mid, false),
        }
    }

    /// Offset of the transition from the crack toward `r` (in px), if both pixels are opaque
    /// and their region colors differ enough to measure coverage.
    fn shift(&self, l: (i64, i64), r: (i64, i64)) -> Option<f64> {
        let image = self.image?;
        let inside = |p: (i64, i64)| p.0 >= 0 && p.1 >= 0 && p.0 < self.w && p.1 < self.h;
        if !inside(l) || !inside(r) {
            return None;
        }
        let (il, ir) = ((l.1 * self.w + l.0) as usize, (r.1 * self.w + r.0) as usize);
        let (la, lb) = (self.q.labels[il], self.q.labels[ir]);
        if la == TRANSPARENT || lb == TRANSPARENT || la == lb {
            return None;
        }
        let color = |i: usize| {
            let px = &image.data()[i * 4..i * 4 + 3];
            [f64::from(px[0]), f64::from(px[1]), f64::from(px[2])]
        };
        let (cl, cr) = (color(il), color(ir));
        // Each region may group several source colors: measure against the pair that explains
        // both pixels best (a merged tint is not a mix of the group average).
        let mut best: Option<(f64, f64)> = None; // (worst relative residual, e)
        for a in &self.q.model[la as usize] {
            for b in &self.q.model[lb as usize] {
                let (ca, cb) = (a.map(f64::from), b.map(f64::from));
                let ab: [f64; 3] = std::array::from_fn(|k| cb[k] - ca[k]);
                let len2: f64 = ab.iter().map(|v| v * v).sum();
                if len2 < 40.0 * 40.0 {
                    continue;
                }
                // Fraction of color b in a pixel (projection on the a→b segment), and the
                // squared distance of the pixel from that segment relative to its length.
                let fit = |c: [f64; 3]| {
                    let t = (0..3).map(|k| ab[k] * (c[k] - ca[k])).sum::<f64>() / len2;
                    let t = t.clamp(0.0, 1.0);
                    let d2: f64 = (0..3).map(|k| sq(c[k] - ca[k] - ab[k] * t)).sum();
                    (t, d2 / len2)
                };
                let ((tl, dl), (tr, dr)) = (fit(cl), fit(cr));
                let worst = dl.max(dr);
                if best.is_none_or(|(w, _)| worst < w) {
                    // b occupies the axis beyond e (crack at 0, l covers [-1, 0], r covers [0, 1]).
                    best = Some((worst, (1.0 - tr) - tl));
                }
            }
        }
        // A pixel far from every segment is not a mix of the two regions (a third color).
        let (worst, e) = best?;
        if worst > OFF_SEGMENT * OFF_SEGMENT {
            return None;
        }
        Some(e.clamp(-MAX_SHIFT, MAX_SHIFT))
    }
}

fn fmt(v: f64, out: &mut String) {
    let r = (v * 100.0).round() / 100.0;
    let r = if r == 0.0 { 0.0 } else { r }; // no "-0"
    let _ = write!(out, "{r}");
}

fn write_point(out: &mut String, p: P) {
    fmt(p.x, out);
    out.push(' ');
    fmt(p.y, out);
}

/// \[perception] Width (px) of the gap filler strokes.
const GAP_FILL_WIDTH: f64 = 1.0;

/// One run as an open subpath.
fn write_run(d: &mut String, curve: &Curve) {
    d.push('M');
    write_point(d, curve.start);
    for seg in &curve.segs {
        match *seg {
            Seg::Line(e) => {
                d.push('L');
                write_point(d, e);
            }
            Seg::Cubic(c1, c2, e) => {
                d.push('C');
                write_point(d, c1);
                d.push(' ');
                write_point(d, c2);
                d.push(' ');
                write_point(d, e);
            }
        }
    }
}

fn write_cycle(d: &mut String, cycle: &Cycle, curves: &[Curve]) {
    let mut first = true;
    for &(idx, reversed) in &cycle.runs {
        let rev;
        let curve = if reversed {
            rev = curves[idx].reversed();
            &rev
        } else {
            &curves[idx]
        };
        if first {
            d.push('M');
            write_point(d, curve.start);
            first = false;
        }
        for seg in &curve.segs {
            match *seg {
                Seg::Line(e) => {
                    d.push('L');
                    write_point(d, e);
                }
                Seg::Cubic(c1, c2, e) => {
                    d.push('C');
                    write_point(d, c1);
                    d.push(' ');
                    write_point(d, c2);
                    d.push(' ');
                    write_point(d, e);
                }
            }
        }
    }
    d.push('Z');
}

/// Flood the hole of region `c` from `seed` (4-connected, not crossing `c`) looking for transparency.
fn hole_has_transparency(grid: &Grid, c: u32, seed: (i64, i64), stamp: &mut [u32]) -> bool {
    let mut stack = vec![seed];
    while let Some((x, y)) = stack.pop() {
        let v = grid.at(x, y);
        if v == NONE {
            return true;
        }
        let i = (y * grid.w + x) as usize;
        if v == c || stamp[i] == c {
            continue;
        }
        stamp[i] = c;
        stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::math::hypot;

    fn quantized(w: u32, h: u32, f: impl Fn(u32, u32) -> u16) -> Quantized {
        let labels = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| f(x, y)).collect();
        Quantized {
            width: w,
            height: h,
            palette: vec![[255, 255, 255], [200, 0, 0], [0, 0, 200]],
            labels,
            model: vec![vec![[255, 255, 255]], vec![[200, 0, 0]], vec![[0, 0, 200]]],
            info: crate::Palette::default(),
        }
    }

    fn params() -> FitParams {
        FitParams { tolerance: 0.7, arc_tol: 0.5, plain: false, relative: 0.0 }
    }

    fn svg(q: &Quantized, stacking: Stacking) -> String {
        to_svg(q, None, &Options { stacking, fill_gaps: false, ..Options::default() }, &params()).0
    }

    #[test]
    fn square_in_background_cutout_and_stacked() {
        let q = quantized(20, 20, |x, y| u16::from((5..15).contains(&x) && (5..15).contains(&y)));
        let cut = svg(&q, Stacking::Cutout);
        assert_eq!(cut.matches("<path").count(), 2);
        // Background has an outer boundary and a hole in cutout mode.
        assert_eq!(cut.matches('M').count(), 3, "{cut}");
        let stacked = svg(&q, Stacking::Stacked);
        assert_eq!(stacked.matches('M').count(), 2, "{stacked}");
        assert!(stacked.find("#ffffff") < stacked.find("#c80000"), "{stacked}");
        // Without an image (no variances) and without stage I symmetries, the corners are those of
        // the segmentation.
        let mut options = Options { stacking: Stacking::Stacked, fill_gaps: false, ..Options::default() };
        options.experimental.symmetries = false;
        let exact = to_svg(&q, None, &options, &params()).0;
        assert!(exact.contains("M5 5") || exact.contains("L5 5"), "{exact}");
    }

    #[test]
    fn neighbors_share_the_same_boundary() {
        // Three vertical bands: the two red/blue boundary points must appear in both paths.
        let q = quantized(30, 10, |x, _| (x / 10) as u16);
        let svg = svg(&q, Stacking::Cutout);
        let paths: Vec<&str> = svg.lines().filter(|l| l.starts_with("<path")).collect();
        let [white, red, blue] = paths[..] else { panic!("{svg}") };
        for p in ["10 0", "10 10"] {
            assert!(white.contains(p) && red.contains(p), "{p} in {svg}");
        }
        for p in ["20 0", "20 10"] {
            assert!(red.contains(p) && blue.contains(p), "{p} in {svg}");
        }
    }

    #[test]
    fn corner_edits_override_the_global_mode() {
        let q = quantized(20, 20, |x, y| u16::from((5..15).contains(&x) && (5..15).contains(&y)));
        let mut options = Options::default();
        options.corners.mode = CornerMode::Sharp;
        let (_, stats) = to_svg(&q, None, &options, &params());
        assert_eq!((stats.total, stats.sharp), (4, 4), "{stats:?}");
        // The 4 corners of the square are one group.
        let group = stats.list[0].group;
        assert!(group.is_some() && stats.list.iter().all(|k| k.group == group), "{stats:?}");

        // Round the top-left corner (edit placed slightly off its apex) with a 3 px radius.
        options.corners.edits = vec![CornerEdit { x: 5.3, y: 4.8, sharp: false, radius: Some(3.0) }];
        let (svg, stats) = to_svg(&q, None, &options, &params());
        assert_eq!(stats.sharp, 3, "{stats:?}");
        let k = stats.list.iter().find(|k| k.edited).expect("edited corner");
        assert!(!k.sharp && (k.radius - 3.0).abs() < 1e-6 && (k.x - 5.0).abs() < 0.1, "{k:?}");
        assert!(!svg.contains("M5 5") && !svg.contains("L5 5"), "{svg}");

        // An edit far from every corner is ignored.
        options.corners.edits = vec![CornerEdit { x: 10.0, y: 10.0, sharp: false, radius: None }];
        let (_, stats) = to_svg(&q, None, &options, &params());
        assert_eq!(stats.sharp, 4);
    }

    #[test]
    fn disc_across_two_backgrounds_becomes_a_circle() {
        // Red disc (r = 20) over a white/blue boundary: its outline has two runs.
        let q = quantized(80, 60, |x, y| {
            let (dx, dy) = (f64::from(x) + 0.5 - 40.0, f64::from(y) + 0.5 - 30.0);
            if hypot(dx, dy) <= 20.0 { 1 } else { u16::from(x >= 40) * 2 }
        });
        // Hard pixel staircases (no anti-aliasing): the strongest geometry setting.
        let options = Options { geometry: Some(1.0), ..Options::default() };
        let (svg, info) = to_svg(&q, None, &options, &params());
        let circle = info.guides.iter().find(|g| g.kind == GuideKind::Circle).expect("circle guide");
        assert_eq!(circle.status, crate::guide::GuideStatus::Followed, "{:?}", info.guides);
        // The red path is made of quarter-or-less arcs only (no lines, no corners).
        let red = svg.lines().find(|l| l.contains("#c80000")).expect("red path");
        assert!(!red.contains('L'), "{red}");
        assert_eq!(info.total, 0);
        // Its junctions with the boundary between the backgrounds were moved onto the circle:
        // every end point of the red path is on it (center 40,30, radius ≈ 20).
        let ends: Vec<(f64, f64)> = red
            .split(['M', 'C'])
            .filter_map(|seg| {
                let v: Vec<f64> = seg.split([' ', '"', 'Z']).filter_map(|t| t.parse().ok()).collect();
                (v.len() >= 2).then(|| (v[v.len() - 2], v[v.len() - 1]))
            })
            .collect();
        let radii: Vec<f64> = ends.iter().map(|&(x, y)| hypot(x - 40.0, y - 30.0)).collect();
        let (lo, hi) = radii.iter().fold((f64::MAX, f64::MIN), |(l, h), &r| (l.min(r), h.max(r)));
        assert!(hi - lo < 0.05, "{radii:?}");
    }

    #[test]
    fn symmetric_shape_across_two_backgrounds_is_made_symmetric() {
        // A plus sign (arms 8 px wide, 40 px across) over a white/blue boundary, with one
        // stray pixel on its right arm: its outline has several runs.
        let q = quantized(80, 60, |x, y| {
            let (dx, dy) = (i64::from(x) - 40, i64::from(y) - 30);
            let plus = (dx.abs() < 4 && dy.abs() < 20) || (dy.abs() < 4 && dx.abs() < 20);
            if plus || (x, y) == (58, 34) { 1 } else { u16::from(y >= 30) * 2 }
        });
        let options = Options { geometry: Some(1.0), ..Options::default() };
        let (_, info) = to_svg(&q, None, &options, &params());
        let sym = info.guides.iter().find(|g| g.kind == GuideKind::Symmetry).expect("symmetry guide");
        assert_eq!(sym.status, crate::guide::GuideStatus::Followed, "{:?}", info.guides);
    }

    #[test]
    fn seams_are_filled_under_the_later_shape() {
        // Red and blue halves: the first drawn gets a stroke along their shared boundary only.
        let q = quantized(20, 10, |x, _| if x < 10 { 1 } else { 2 });
        let svg = to_svg(&q, None, &Options::default(), &params()).0;
        let lines: Vec<&str> = svg.lines().filter(|l| l.starts_with("<path")).collect();
        assert_eq!(lines.len(), 3, "{svg}");
        assert!(lines[1].contains("stroke=") && lines[1].contains("M10 "), "{svg}");
        // Same color as the shape it belongs to (the one just before it).
        let fill = &lines[0][lines[0].find("fill=").expect("fill")..][6..13];
        assert!(lines[1].contains(&format!("stroke=\"{fill}")), "{svg}");
        // Off: no stroke.
        let plain = to_svg(&q, None, &Options { fill_gaps: false, ..Options::default() }, &params()).0;
        assert!(!plain.contains("stroke="), "{plain}");
    }

    #[test]
    fn transparent_hole_is_kept_when_stacked() {
        let mut q = quantized(12, 12, |x, y| u16::from(!((4..8).contains(&x) && (4..8).contains(&y))));
        for l in &mut q.labels {
            if *l == 0 {
                *l = TRANSPARENT;
            }
        }
        let svg = svg(&q, Stacking::Stacked);
        assert_eq!(svg.matches('M').count(), 2, "{svg}");
    }
}
