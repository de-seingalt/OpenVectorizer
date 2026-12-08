//! The guide arena of stage E (docs/ALGORITHME.md §7.1, §7.2): every primitive of stage D with
//! its geometry, covariance, scale, significance and support, in a `Vec` with a spatial grid.
//! Same-kind guides are fused by the test of §3.4 on their parameters, with the covariance of the
//! difference Σ₁ + Σ₂ − 2Σ₁₂ when they share points. The exported `guide::Guide` stays a separate
//! transfer object ([`Arena::export`]); in P4 every guide is a candidate.

use super::arcs::{Conic, Model};
use super::blobs::Blob;
use super::corners::{Corner, ForstnerCorner, direction, unit};
use super::fit::{Circle, Ellipse, Pt, invert};
use super::lines::Segment;
use super::{Ctx, lambda_mdl};
use crate::guide::{self, GuideKind};
use crate::num::math::{atan2, sin_cos};
use crate::num::sq;

/// What a raster guide is (§7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Segment,
    Corner,
    Junction,
    Arc,
    Circle,
    Ellipse,
    Blob,
}

/// Type of a junction from the angles of its branches (§6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JunctionClass {
    /// Fewer than three branches measured.
    Unknown,
    L,
    T,
    Y,
    Arrow,
    X,
}

/// Geometry of a raster guide.
#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    Segment {
        a: Pt,
        b: Pt,
    },
    /// Wedge angle in (0, π); radius 0 for a sharp corner.
    Corner {
        vertex: Pt,
        u1: Pt,
        u2: Pt,
        angle: f64,
        radius: f64,
    },
    /// Directions of the branches (radians), number of zones that meet.
    Junction {
        at: Pt,
        branches: Vec<f64>,
        order: u8,
        class: JunctionClass,
    },
    /// Circle or arc: polar angle of the start and signed sweep.
    Circle {
        circle: Circle,
        start: f64,
        sweep: f64,
    },
    Ellipse {
        ellipse: Ellipse,
        start: f64,
        sweep: f64,
    },
    Blob {
        c: Pt,
        r: f64,
    },
}

/// A guide of the arena.
#[derive(Debug, Clone, PartialEq)]
pub struct RasterGuide {
    pub kind: Kind,
    pub geometry: Geometry,
    /// Parameters and their covariance (row-major, × `κ_c)`: segment (θ, offset at the centre);
    /// corner, junction (x, y); circle (cx, cy, r); ellipse (cx, cy, a, b, angle); blob (x, y, r).
    pub params: Vec<f64>,
    pub cov: Vec<f64>,
    /// Detection scale σ (px).
    pub scale: f64,
    /// −log₁₀ NFA.
    pub significance: f64,
    /// Supporting edge points (ranges) and their weight Σ w.
    pub support: Vec<(u32, u32)>,
    pub weight: f64,
    /// Key point for the editor and its standard deviation (px).
    pub key: Pt,
    pub key_sigma: f64,
}

/// The arena: guides and a grid of their key points.
#[derive(Debug, Clone, Default)]
pub struct Arena {
    pub guides: Vec<RasterGuide>,
    /// Fusions made (§7.2).
    pub fusions: u32,
}

/// \[technique] Grid cell of the key points (px).
const CELL: f64 = 16.0;

fn topmost_circle(c: &Circle) -> Pt {
    (c.c.0, c.c.1 - c.r)
}

fn topmost_ellipse(e: &Ellipse) -> Pt {
    // Topmost point: minimise y(t) = cy + a sinθ cos t + b cosθ sin t.
    let (s, c) = sin_cos(e.angle);
    let t = atan2(-e.b * c, -e.a * s);
    let (st, ct) = sin_cos(t);
    (e.c.0 + e.a * c * ct - e.b * s * st, e.c.1 + e.a * s * ct + e.b * c * st)
}

fn support_weight(ctx: &Ctx, support: &[(u32, u32)]) -> f64 {
    support.iter().flat_map(|&(a, b)| a as usize..b as usize).map(|i| ctx.w[i]).sum()
}

impl Arena {
    pub fn count(&self, kind: Kind) -> u32 {
        self.guides.iter().filter(|g| g.kind == kind).count() as u32
    }

    /// Rounded corners.
    pub fn rounded(&self) -> u32 {
        self.guides
            .iter()
            .filter(|g| matches!(g.geometry, Geometry::Corner { radius, .. } if radius > 0.0))
            .count() as u32
    }

    /// Fill the arena from the detectors' output. Segments absorbed by a conic, and the corners
    /// they were a branch of, are dropped; segment ends attached to a corner take its vertex
    /// (sharp) or tangent point (rounded).
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)] // one list per detector, one block each
    pub(crate) fn build(
        &mut self,
        ctx: &Ctx,
        segments: &[Segment],
        corners: &[Corner],
        forstner: &[ForstnerCorner],
        conics: &[Conic],
        blobs: &[Blob],
        absorbed: &[Option<usize>],
    ) {
        let mut ends: Vec<(Pt, Pt)> = segments.iter().map(|s| (s.a, s.b)).collect();
        for c in corners {
            let (i, j) = c.branches;
            if absorbed[i].is_some() || absorbed[j].is_some() {
                continue;
            }
            let (t1, t2) = c.tangents();
            ends[i].1 = t1;
            ends[j].0 = t2;
            let sigma = f64::midpoint(c.cov[0][0], c.cov[1][1]).max(0.0).sqrt();
            self.guides.push(RasterGuide {
                kind: Kind::Corner,
                geometry: Geometry::Corner {
                    vertex: c.v,
                    u1: c.u1,
                    u2: c.u2,
                    angle: c.angle,
                    radius: c.radius,
                },
                params: vec![c.v.0, c.v.1],
                cov: vec![c.cov[0][0], c.cov[0][1], c.cov[1][0], c.cov[1][1]],
                scale: c.scale,
                significance: -c.log_nfa,
                support: segments[i].support.iter().chain(&segments[j].support).copied().collect(),
                weight: segments[i].line.w + segments[j].line.w,
                key: c.v,
                key_sigma: sigma,
            });
        }
        for (k, s) in segments.iter().enumerate() {
            if absorbed[k].is_some() {
                continue;
            }
            let (a, b) = ends[k];
            let (vp, vo) = s.variances();
            let mid = (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1));
            let along = (mid.0 - s.line.c.0) * s.line.t.0 + (mid.1 - s.line.c.1) * s.line.t.1;
            self.guides.push(RasterGuide {
                kind: Kind::Segment,
                geometry: Geometry::Segment { a, b },
                params: vec![direction(s.line.t), s.line.c.0 * s.line.n().0 + s.line.c.1 * s.line.n().1],
                cov: vec![vp, 0.0, 0.0, vo],
                scale: ctx.scale(s.support[0].0 as usize),
                significance: -s.log_nfa,
                support: s.support.clone(),
                weight: s.line.w,
                key: mid,
                key_sigma: s.offset_variance(along).max(0.0).sqrt(),
            });
        }
        for f in forstner {
            self.guides.push(RasterGuide {
                kind: Kind::Corner,
                geometry: Geometry::Corner {
                    vertex: f.v,
                    u1: (0.0, 0.0),
                    u2: (0.0, 0.0),
                    angle: 0.0,
                    radius: 0.0,
                },
                params: vec![f.v.0, f.v.1],
                cov: vec![f.cov[0][0], f.cov[0][1], f.cov[1][0], f.cov[1][1]],
                scale: 0.0,
                significance: -f.log_nfa,
                support: Vec::new(),
                weight: 0.0,
                key: f.v,
                key_sigma: f64::midpoint(f.cov[0][0], f.cov[1][1]).max(0.0).sqrt(),
            });
        }
        for c in conics {
            let sigma =
                f64::midpoint(c.cov[0], c.cov[if c.model.dof() == 3 { 4 } else { 6 }]).max(0.0).sqrt();
            let scale = ctx.scale(c.support[0].0 as usize);
            let weight = support_weight(ctx, &c.support);
            let (kind, geometry, params, key) = match c.model {
                Model::Circle(circle) => {
                    let full = c.full();
                    let key = if full {
                        topmost_circle(&circle)
                    } else {
                        let (s, co) = sin_cos(c.start + 0.5 * c.sweep);
                        (circle.c.0 + circle.r * co, circle.c.1 + circle.r * s)
                    };
                    (
                        if full { Kind::Circle } else { Kind::Arc },
                        Geometry::Circle { circle, start: c.start, sweep: c.sweep },
                        vec![circle.c.0, circle.c.1, circle.r],
                        key,
                    )
                }
                Model::Ellipse(e) => (
                    Kind::Ellipse,
                    Geometry::Ellipse { ellipse: e, start: c.start, sweep: c.sweep },
                    vec![e.c.0, e.c.1, e.a, e.b, e.angle],
                    topmost_ellipse(&e),
                ),
            };
            self.guides.push(RasterGuide {
                kind,
                geometry,
                params,
                cov: c.cov.clone(),
                scale,
                significance: -c.log_nfa,
                support: c.support.clone(),
                weight,
                key,
                key_sigma: sigma,
            });
        }
        for b in blobs {
            // A blob that a circle of the contours already describes adds nothing (§6.5).
            let known = conics.iter().any(|c| match c.model {
                Model::Circle(ci) => {
                    sq(ci.c.0 - b.c.0) + sq(ci.c.1 - b.c.1) <= sq(1.0f64.max(0.3 * b.r))
                        && (ci.r / b.r - 1.0).abs() < 0.3
                }
                Model::Ellipse(_) => false,
            });
            if known {
                continue;
            }
            self.guides.push(RasterGuide {
                kind: Kind::Blob,
                geometry: Geometry::Blob { c: b.c, r: b.r },
                params: vec![b.c.0, b.c.1, b.r],
                cov: vec![b.var, 0.0, 0.0, 0.0, b.var, 0.0, 0.0, 0.0, b.var],
                scale: b.sigma,
                significance: -b.log_nfa,
                support: Vec::new(),
                weight: 0.0,
                key: b.c,
                key_sigma: b.var.sqrt(),
            });
        }
        self.fuse(ctx.config.max_partners);
    }

    /// Fuse same-kind guides of the same object (§7.2): Mahalanobis distance of their parameters
    /// with the covariance Σ₁ + Σ₂ − 2Σ₁₂ against λ·Δk (Δk = number of parameters). The better
    /// determined is kept and the supports are united. Corners, circles, ellipses and blobs
    /// (segments are fused by stage D itself).
    pub fn fuse(&mut self, max_partners: usize) {
        let n = self.guides.len();
        let mut alive = vec![true; n];
        let mut cells: std::collections::BTreeMap<(i64, i64), Vec<usize>> = std::collections::BTreeMap::new();
        for (k, g) in self.guides.iter().enumerate() {
            cells
                .entry(((g.key.0 / CELL).floor() as i64, (g.key.1 / CELL).floor() as i64))
                .or_default()
                .push(k);
        }
        for a in 0..n {
            if !alive[a] || matches!(self.guides[a].kind, Kind::Segment | Kind::Junction) {
                continue;
            }
            let ga = &self.guides[a];
            let (cx, cy) = ((ga.key.0 / CELL).floor() as i64, (ga.key.1 / CELL).floor() as i64);
            let mut partners: Vec<usize> = Vec::new();
            for y in cy - 1..=cy + 1 {
                for x in cx - 1..=cx + 1 {
                    if let Some(v) = cells.get(&(x, y)) {
                        partners.extend(v.iter().copied().filter(|&b| b > a && alive[b]));
                    }
                }
            }
            partners.sort_unstable();
            partners.truncate(max_partners);
            for b in partners {
                let (ga, gb) = (&self.guides[a], &self.guides[b]);
                if ga.kind != gb.kind || ga.params.len() != gb.params.len() {
                    continue;
                }
                let Some(d2) = fusion_distance(ga, gb) else { continue };
                let length = 2.0 * std::f64::consts::PI * ga.key_sigma.max(1.0);
                let lambda = lambda_mdl(length.max(10.0), ga.key_sigma.max(gb.key_sigma).max(1e-3));
                if d2 > lambda * ga.params.len() as f64 {
                    continue;
                }
                // Keep the better determined (smaller trace of the covariance).
                let tr =
                    |g: &RasterGuide| (0..g.params.len()).map(|i| g.cov[i * g.params.len() + i]).sum::<f64>();
                let (keep, drop) = if tr(gb) < tr(ga) { (b, a) } else { (a, b) };
                let extra = self.guides[drop].support.clone();
                let extra_sig = self.guides[drop].significance;
                let g = &mut self.guides[keep];
                g.support.extend(extra);
                g.support.sort_unstable();
                g.support.dedup();
                g.significance = g.significance.max(extra_sig);
                alive[drop] = false;
                self.fusions += 1;
                if drop == a {
                    break;
                }
            }
        }
        let mut k = 0;
        self.guides.retain(|_| {
            k += 1;
            alive[k - 1]
        });
    }

    /// Topological junctions (§6.2): pixel corners where at least three labels of the
    /// posterization meet, kept where the edges end near them (else they are junctions of
    /// gradient bands); refined by the covariance-weighted intersection of the branch segments
    /// ending there, typed L, T, Y, arrow or X by the angles of the branches.
    #[allow(clippy::too_many_lines)] // scan, filter, branches, refinement, typing
    pub fn add_junctions(
        &mut self,
        labels: &[u16],
        width: u32,
        height: u32,
        edges: &crate::edges::Edges,
    ) -> u32 {
        /// \[taste] How far (px) a guide key looks for the boundary it stands for.
        const REACH: f64 = 5.0;
        let w = width as usize;
        // Edge points by cell.
        let gw = (f64::from(width) / CELL).ceil() as i64 + 1;
        let gh = (f64::from(height) / CELL).ceil() as i64 + 1;
        let mut grid: Vec<Vec<u32>> = vec![Vec::new(); (gw * gh) as usize];
        for i in 0..edges.points.len() {
            let e = (edges.points.x[i], edges.points.y[i]);
            let (x, y) = (
                ((e.0 / CELL).floor() as i64).clamp(0, gw - 1),
                ((e.1 / CELL).floor() as i64).clamp(0, gh - 1),
            );
            grid[(y * gw + x) as usize].push(i as u32);
        }
        let segments: Vec<(Pt, Pt, Pt, Vec<f64>)> = self
            .guides
            .iter()
            .filter_map(|g| match g.geometry {
                Geometry::Segment { a, b } => Some((a, b, (b.0 - a.0, b.1 - a.1), g.cov.clone())),
                _ => None,
            })
            .collect();
        let mut found: Vec<Pt> = Vec::new();
        let mut added = 0;
        for y in 1..height as usize {
            for x in 1..w {
                let q = [
                    labels[(y - 1) * w + x - 1],
                    labels[(y - 1) * w + x],
                    labels[y * w + x - 1],
                    labels[y * w + x],
                ];
                // Number of distinct labels, without allocating (most corners have one).
                if q[0] == q[1] && q[2] == q[3] {
                    continue;
                }
                let distinct = 1
                    + usize::from(q[1] != q[0])
                    + usize::from(q[2] != q[0] && q[2] != q[1])
                    + usize::from(q[3] != q[0] && q[3] != q[1] && q[3] != q[2]);
                if distinct < 3 {
                    continue;
                }
                let at = (x as f64, y as f64);
                let (cx, cy) = ((at.0 / CELL).floor() as i64, (at.1 / CELL).floor() as i64);
                // Real edges meet there: points of at least two chains within reach (the
                // junctions of gradient bands have none).
                let mut chains: Vec<u32> = Vec::new();
                for gy in (cy - 1).max(0)..=(cy + 1).min(gh - 1) {
                    for gx in (cx - 1).max(0)..=(cx + 1).min(gw - 1) {
                        for &i in &grid[(gy * gw + gx) as usize] {
                            let i = i as usize;
                            let e = (edges.points.x[i], edges.points.y[i]);
                            if sq(e.0 - at.0) + sq(e.1 - at.1) <= REACH * REACH {
                                chains.push(edges.points.chain[i]);
                            }
                        }
                    }
                }
                chains.sort_unstable();
                chains.dedup();
                let near = chains.len();
                // Junctions are found in raster order: a close one is among the last rows.
                let close = found
                    .iter()
                    .rev()
                    .take_while(|f| f.1 >= at.1 - 2.0)
                    .any(|f| sq(f.0 - at.0) + sq(f.1 - at.1) < 4.0);
                if near < 2 || close {
                    continue;
                }
                found.push(at);
                // Branches: segments with an end within reach, directed away from the junction.
                let mut branches = Vec::new();
                let mut lines = Vec::new();
                for (a, b, d, cov) in &segments {
                    let (da, db) = (sq(a.0 - at.0) + sq(a.1 - at.1), sq(b.0 - at.0) + sq(b.1 - at.1));
                    let len = (d.0 * d.0 + d.1 * d.1).sqrt().max(1e-9);
                    let u = (d.0 / len, d.1 / len);
                    let along = (at.0 - a.0) * u.0 + (at.1 - a.1) * u.1;
                    let across = ((at.0 - a.0) * u.1 - (at.1 - a.1) * u.0).abs();
                    if da <= REACH * REACH * 4.0 {
                        branches.push(direction(u));
                        lines.push((*a, u, cov[0], cov[3]));
                    } else if db <= REACH * REACH * 4.0 {
                        branches.push(direction((-u.0, -u.1)));
                        lines.push((*b, u, cov[0], cov[3]));
                    } else if across <= REACH && along > 0.0 && along < len {
                        // A segment passing through: two branches.
                        branches.push(direction(u));
                        branches.push(direction((-u.0, -u.1)));
                        lines.push((*a, u, cov[0], cov[3]));
                    }
                }
                let mut pos = at;
                let mut cov = [0.25, 0.0, 0.0, 0.25];
                if lines.len() >= 2 {
                    let mut a = [[0.0; 2]; 2];
                    let mut rhs = [0.0; 2];
                    for &(p, u, vp, vo) in &lines {
                        let n = (-u.1, u.0);
                        let s = (at.0 - p.0) * u.0 + (at.1 - p.1) * u.1;
                        let wt = 1.0 / (vo + s * s * vp).max(1e-12);
                        let r = n.0 * p.0 + n.1 * p.1;
                        a[0][0] += wt * n.0 * n.0;
                        a[0][1] += wt * n.0 * n.1;
                        a[1][1] += wt * n.1 * n.1;
                        rhs[0] += wt * n.0 * r;
                        rhs[1] += wt * n.1 * r;
                    }
                    a[1][0] = a[0][1];
                    if let Some(inv) = invert(a) {
                        let p = (
                            inv[0][0] * rhs[0] + inv[0][1] * rhs[1],
                            inv[1][0] * rhs[0] + inv[1][1] * rhs[1],
                        );
                        if sq(p.0 - at.0) + sq(p.1 - at.1) <= REACH * REACH {
                            pos = p;
                            cov = [inv[0][0], inv[0][1], inv[1][0], inv[1][1]];
                        }
                    }
                }
                branches.sort_by(f64::total_cmp);
                let class = classify(&branches);
                self.guides.push(RasterGuide {
                    kind: Kind::Junction,
                    geometry: Geometry::Junction { at: pos, branches, order: distinct as u8, class },
                    params: vec![pos.0, pos.1],
                    cov: cov.to_vec(),
                    scale: 0.0,
                    significance: 0.0,
                    support: Vec::new(),
                    weight: 0.0,
                    key: pos,
                    key_sigma: f64::midpoint(cov[0], cov[3]).max(0.0).sqrt(),
                });
                added += 1;
            }
        }
        added
    }

    /// The guides as transfer objects for the editor, most significant first, at most `max`.
    /// `old` are the guides of the current tracing: a raster arc, circle or ellipse at the key
    /// of an old one of the same kind is not repeated. Statuses follow the edits in `edits`
    /// (§7.3: a key is found again within max(`GUIDE_REACH`, 3σ of the guide)); the tracing does
    /// not follow raster guides yet, so a forced one is recorded but only shown as forced.
    pub fn export(
        &self,
        edits: &guide::Guides,
        old: &[guide::Guide],
        followed: &[usize],
        max: usize,
    ) -> Vec<guide::Guide> {
        let mut order: Vec<usize> = (0..self.guides.len()).collect();
        order.sort_by(|&a, &b| {
            self.guides[b].significance.total_cmp(&self.guides[a].significance).then(a.cmp(&b))
        });
        let mut out = Vec::new();
        for k in order {
            if out.len() >= max {
                break;
            }
            let g = &self.guides[k];
            let kind = dto_kind(g.kind);
            let key = crate::fit::P::new(g.key.0, g.key.1);
            if matches!(kind, GuideKind::Arc | GuideKind::Circle | GuideKind::Ellipse)
                && old.iter().any(|o| {
                    o.kind == kind
                        && sq(f64::from(o.x) - g.key.0) + sq(f64::from(o.y) - g.key.1)
                            <= sq(guide::GUIDE_REACH)
                })
            {
                continue;
            }
            let d = path(g);
            let status = match edits.status_on_path(kind, key, g.key_sigma, &d) {
                guide::GuideStatus::Candidate if followed.binary_search(&k).is_ok() => {
                    guide::GuideStatus::Followed
                }
                s => s,
            };
            out.push(guide::Guide { kind, x: g.key.0 as f32, y: g.key.1 as f32, status, d });
        }
        out
    }
}

/// Mahalanobis distance of the parameters of two guides with the covariance of their difference
/// Σ₁ + Σ₂ − 2Σ₁₂ (§7.2). Σ₁₂ comes from the shared support: for estimates sharing points of
/// weight `W_s`, Σ₁₂ ≈ ½ (`W_s/W₁` · Σ₂ + `W_s/W₂` · Σ₁) (exact for weighted means).
fn fusion_distance(a: &RasterGuide, b: &RasterGuide) -> Option<f64> {
    let n = a.params.len();
    let shared = shared_fraction(a, b);
    let mut s = vec![0.0; n * n];
    for (k, v) in s.iter_mut().enumerate() {
        let cross = f64::midpoint(shared.0 * b.cov[k], shared.1 * a.cov[k]);
        *v = a.cov[k] + b.cov[k] - 2.0 * cross;
    }
    // Floor on the diagonal: identical supports would give a zero covariance.
    for i in 0..n {
        s[i * n + i] = s[i * n + i].max(1e-10);
    }
    let mut d: Vec<f64> = a.params.iter().zip(&b.params).map(|(x, y)| x - y).collect();
    if matches!(a.kind, Kind::Ellipse) {
        // Angle difference in (−π/2, π/2].
        let pi = std::f64::consts::PI;
        d[4] = (d[4] + 0.5 * pi).rem_euclid(pi) - 0.5 * pi;
    }
    let inv: Vec<f64> = match n {
        2 => invert([[s[0], s[1]], [s[2], s[3]]])?.iter().flatten().copied().collect(),
        3 => invert([[s[0], s[1], s[2]], [s[3], s[4], s[5]], [s[6], s[7], s[8]]])?
            .iter()
            .flatten()
            .copied()
            .collect(),
        5 => {
            let m: [[f64; 5]; 5] = std::array::from_fn(|i| std::array::from_fn(|j| s[i * 5 + j]));
            invert(m)?.iter().flatten().copied().collect()
        }
        _ => return None,
    };
    let mut q = 0.0;
    for i in 0..n {
        for j in 0..n {
            q += d[i] * inv[i * n + j] * d[j];
        }
    }
    Some(q)
}

/// (`W_s/W₁`, `W_s/W₂`) from the overlap of the supports (weights counted as point counts when
/// the guides carry no weight).
fn shared_fraction(a: &RasterGuide, b: &RasterGuide) -> (f64, f64) {
    let count = |s: &[(u32, u32)]| s.iter().map(|r| f64::from(r.1 - r.0)).sum::<f64>();
    let (na, nb) = (count(&a.support), count(&b.support));
    if na == 0.0 || nb == 0.0 {
        return (0.0, 0.0);
    }
    let mut common = 0.0;
    for x in &a.support {
        for y in &b.support {
            let lo = x.0.max(y.0);
            let hi = x.1.min(y.1);
            if hi > lo {
                common += f64::from(hi - lo);
            }
        }
    }
    (common / na, common / nb)
}

/// Junction type from the sorted branch directions (§6.2): X for four, else by the largest gap
/// between consecutive branches: ≈ 180° T, > 180° arrow, < 180° Y; L for two.
fn classify(branches: &[f64]) -> JunctionClass {
    let n = branches.len();
    match n {
        2 => JunctionClass::L,
        3 => {
            let two_pi = 2.0 * std::f64::consts::PI;
            let gaps =
                [branches[1] - branches[0], branches[2] - branches[1], branches[0] + two_pi - branches[2]];
            let big = gaps.iter().copied().fold(0.0, f64::max);
            let tol = 15f64.to_radians();
            if (big - std::f64::consts::PI).abs() <= tol {
                JunctionClass::T
            } else if big > std::f64::consts::PI {
                JunctionClass::Arrow
            } else {
                JunctionClass::Y
            }
        }
        k if k >= 4 => JunctionClass::X,
        _ => JunctionClass::Unknown,
    }
}

pub(crate) fn dto_kind(k: Kind) -> GuideKind {
    match k {
        Kind::Segment => GuideKind::Segment,
        Kind::Corner => GuideKind::Corner,
        Kind::Junction => GuideKind::Junction,
        Kind::Arc => GuideKind::Arc,
        Kind::Circle => GuideKind::Circle,
        Kind::Ellipse => GuideKind::Ellipse,
        Kind::Blob => GuideKind::Blob,
    }
}

/// SVG path drawing a raster guide.
pub(crate) fn path(g: &RasterGuide) -> String {
    use crate::fit::P;
    let p = |q: Pt| P::new(q.0, q.1);
    match &g.geometry {
        Geometry::Segment { a, b } => guide::segment(p(*a), p(*b)),
        Geometry::Corner { vertex, u1, u2, radius, .. } => {
            if u1.0 == 0.0 && u1.1 == 0.0 {
                return guide::ellipse(p(*vertex), 1.5, 1.5, 0.0);
            }
            // The two sides near the vertex, and the fillet when rounded.
            let leg = 6.0f64.max(2.0 * radius);
            let c = super::fit::Composite { v: *vertex, u1: *u1, u2: *u2 };
            let (t1, t2, centre) = c.fillet(*radius);
            let a = (t1.0 + u1.0 * leg, t1.1 + u1.1 * leg);
            let b = (t2.0 + u2.0 * leg, t2.1 + u2.1 * leg);
            let mut d = guide::segment(p(a), p(t1));
            if *radius > 0.0 {
                let (x, y) = ((t1.0 - centre.0, t1.1 - centre.1), (t2.0 - centre.0, t2.1 - centre.1));
                guide::arc_to(&mut d, p(t2), *radius, x.0 * y.1 - x.1 * y.0 > 0.0);
            }
            guide::line_to(&mut d, p(b));
            d
        }
        Geometry::Junction { at, branches, .. } => {
            let mut d = String::new();
            if branches.is_empty() {
                return guide::polygon(&[
                    p((at.0, at.1 - 2.0)),
                    p((at.0 + 2.0, at.1)),
                    p((at.0, at.1 + 2.0)),
                    p((at.0 - 2.0, at.1)),
                ]);
            }
            for &b in branches {
                let u = unit(b);
                d.push_str(&guide::segment(p(*at), p((at.0 + 6.0 * u.0, at.1 + 6.0 * u.1))));
            }
            d
        }
        Geometry::Circle { circle, start, sweep } => {
            if g.kind == Kind::Circle {
                guide::ellipse(p(circle.c), circle.r, circle.r, 0.0)
            } else {
                // An arc of less than 180° per SVG command: split the sweep in two halves.
                let at = |t: f64| {
                    let (s, c) = sin_cos(t);
                    p((circle.c.0 + circle.r * c, circle.c.1 + circle.r * s))
                };
                let mid = start + 0.5 * sweep;
                let mut d = guide::arc(at(*start), at(mid), circle.r, *sweep > 0.0);
                guide::arc_to(&mut d, at(start + sweep), circle.r, *sweep > 0.0);
                d
            }
        }
        Geometry::Ellipse { ellipse, .. } => {
            guide::ellipse(p(ellipse.c), ellipse.a, ellipse.b, ellipse.angle)
        }
        Geometry::Blob { c, r } => guide::ellipse(p(*c), *r, *r, 0.0),
    }
}
