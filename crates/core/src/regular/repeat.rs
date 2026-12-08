//! Repeated shapes (docs/ALGORITHME.md §11.4, phase P6a): isolated outlines that are copies of
//! one another, up to a rotation and a translation (the stars of a flag, dots, letters). The
//! first one of a group is its master: its outline becomes the mean of all the copies (the noise
//! drops as 1/√k), it is traced once, and every copy is that tracing moved (`<use>` in the SVG).
//!
//! Candidates are filed by size (area and perimeter, 5 % steps) and compared by their second
//! moments first; the rotation comes from the principal axes (two candidates, half a turn
//! apart), or, for an isotropic shape, from the direction of its farthest point. A copy is
//! accepted when the distances of the moved master to its outline are compatible with the points'
//! variances (§3.4), the part under the perception scale being free (§3.5); no detail may differ.

use std::collections::BTreeMap;

use super::{AreaMoments, Judge, follow, follow_while};
use crate::fit::P;
use crate::guide::{GuideKind, Guides};
use crate::num::math::{atan2, ln, sin_cos};

/// \[numeric] Fewest points of an outline.
const MIN_POINTS: usize = 12;
/// \[budget] Shapes whose area or perimeter differ by more than this fraction are not compared.
const SIZE_SLACK: f64 = 0.05;
/// \[budget] Shapes whose normalized second moments differ by more than this fraction are not compared.
const MOMENT_SLACK: f64 = 0.1;
/// \[numeric] Below this anisotropy, the principal axes do not give the rotation.
const ISOTROPIC: f64 = 0.05;
/// \[taste] Largest share of the points of a copy beyond the Šidák deviation (the corners of a small shape
/// rounded by the pixels differently in each copy).
const MAX_DETAIL: f64 = 0.05;
/// \[budget] Slack of the first look at a placement, before it is refined.
const LOOSE: f64 = 4.0;
/// \[budget] Iterations of the closest points that refine a placement.
const ICP_PASSES: usize = 4;
/// \[budget] Most masters a shape is compared with.
const MAX_TRIES: usize = 16;

/// How a copy is placed: `R(angle) (p − from) + to` for a point `p` of its master.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub master: usize,
    pub angle: f64,
    pub from: P,
    pub to: P,
}

impl Placement {
    pub fn apply(&self, p: P) -> P {
        let (s, c) = sin_cos(self.angle);
        let d = p - self.from;
        self.to + P::new(d.x * c - d.y * s, d.x * s + d.y * c)
    }

    fn back(&self, p: P) -> P {
        let (s, c) = sin_cos(-self.angle);
        let d = p - self.to;
        self.from + P::new(d.x * c - d.y * s, d.x * s + d.y * c)
    }
}

/// An outline and the variances of its points.
pub type Outline = (Vec<P>, Vec<f64>);
/// The points of a copy seen from its master (in the master's frame), with their variances.
type Seen = Vec<(P, f64)>;

struct Signature {
    m: AreaMoments,
    perimeter: f64,
    /// Normalized second moments: (μ20 + μ02)/A and the anisotropy.
    spread: f64,
    anisotropy: f64,
    axis: f64,
    /// Direction of the farthest point from the centroid.
    far: f64,
}

impl Signature {
    fn of(pts: &[P]) -> Option<Signature> {
        if pts.len() < MIN_POINTS {
            return None;
        }
        let m = AreaMoments::of(pts)?;
        let perimeter = (0..pts.len()).map(|i| (pts[(i + 1) % pts.len()] - pts[i]).len()).sum();
        let (axis, anisotropy) = m.axis();
        let far = pts
            .iter()
            .enumerate()
            .max_by(|a, b| (*a.1 - m.c).len().total_cmp(&(*b.1 - m.c).len()).then(b.0.cmp(&a.0)))
            .map_or(0.0, |(_, &p)| atan2(p.y - m.c.y, p.x - m.c.x));
        Some(Signature { m, perimeter, spread: (m.mu20 + m.mu02) / m.area.abs(), anisotropy, axis, far })
    }

    fn bucket(&self) -> (i64, i64) {
        let q = |v: f64| (ln(v.max(1e-9)) / ln(1.0 + SIZE_SLACK)).floor() as i64;
        (q(self.m.area.abs()), q(self.perimeter))
    }

    fn close(&self, o: &Signature) -> bool {
        let near = |a: f64, b: f64, slack: f64| (a - b).abs() <= slack * a.abs().max(b.abs());
        near(self.m.area.abs(), o.m.area.abs(), SIZE_SLACK)
            && near(self.perimeter, o.perimeter, SIZE_SLACK)
            && near(self.spread, o.spread, MOMENT_SLACK)
            && (self.anisotropy - o.anisotropy).abs() <= MOMENT_SLACK
            && self.m.area.signum() == o.m.area.signum()
    }
}

/// Repeats among the closed `loops` (variances `vars`, perception scales `taus`): the placement
/// of every copy, and the new outline of every master (point for point with its input: the mean
/// of the group). A group is a guide (key: the master's topmost point) that the user can turn off.
pub fn group(
    loops: &[Vec<P>],
    vars: &[&[f64]],
    taus: &[f64],
    guides: &mut Guides,
) -> (Vec<Option<Placement>>, Vec<Option<Outline>>) {
    let n = loops.len();
    let signatures: Vec<Option<Signature>> = loops
        .iter()
        .zip(vars)
        .map(|(l, v)| if v.len() == l.len() { Signature::of(l) } else { None })
        .collect();
    let mut placements: Vec<Option<Placement>> = vec![None; n];
    // Masters by size bucket; the copies' points seen from each master (for the mean).
    let mut by_size: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    let mut members: BTreeMap<usize, Vec<(usize, Seen)>> = BTreeMap::new();
    for i in 0..n {
        let Some(sig) = &signatures[i] else { continue };
        let (ba, bp) = sig.bucket();
        let mut candidates: Vec<usize> = (ba - 1..=ba + 1)
            .flat_map(|a| (bp - 1..=bp + 1).map(move |p| (a, p)))
            .filter_map(|key| by_size.get(&key))
            .flatten()
            .copied()
            .filter(|&k| signatures[k].as_ref().is_some_and(|s| s.close(sig)))
            .collect();
        candidates.sort_unstable();
        let mut placed = false;
        for &master in candidates.iter().take(MAX_TRIES) {
            let Some(ms) = &signatures[master] else { continue };
            let pair = (vars[master], vars[i]);
            if let Some((placement, seen)) =
                matches(&loops[master], ms, master, &loops[i], sig, pair, taus[i])
            {
                placements[i] = Some(placement);
                members.entry(master).or_default().push((i, seen));
                placed = true;
                break;
            }
        }
        if !placed {
            by_size.entry((ba, bp)).or_default().push(i);
        }
    }
    let mut outlines: Vec<Option<Outline>> = vec![None; n];
    for (master, copies) in members {
        let pts = &loops[master];
        let top = pts.iter().copied().min_by(|p, q| p.y.total_cmp(&q.y)).unwrap_or_default();
        let d = crate::guide::polygon(pts);
        if !guides.add(GuideKind::Repeat, top, d, true) {
            for (i, _) in &copies {
                placements[*i] = None;
            }
            continue;
        }
        // The mean outline, point for point with the master's, weighted by the precisions.
        let var = vars[master];
        let (mut mean, mut mean_var) = (Vec::with_capacity(pts.len()), Vec::with_capacity(pts.len()));
        for j in 0..pts.len() {
            let (mut sum, mut weight) = (pts[j] * (1.0 / var[j]), 1.0 / var[j]);
            for (_, seen) in &copies {
                let (q, v) = seen[j];
                sum = sum + q * (1.0 / v);
                weight += 1.0 / v;
            }
            mean.push(sum * (1.0 / weight));
            mean_var.push(1.0 / weight);
        }
        outlines[master] = Some((mean, mean_var));
    }
    (placements, outlines)
}

/// Whether `b` is a copy of master `a`: the placement and, for each point of `a`, its
/// counterpart on `b` brought back into `a`'s frame.
fn matches(
    a: &[P],
    sa: &Signature,
    master: usize,
    b: &[P],
    sb: &Signature,
    (var_a, var_b): (&[f64], &[f64]),
    tau: f64,
) -> Option<(Placement, Seen)> {
    let angles: Vec<f64> = if sa.anisotropy >= ISOTROPIC && sb.anisotropy >= ISOTROPIC {
        let d = sb.axis - sa.axis;
        vec![d, d + std::f64::consts::PI]
    } else {
        vec![sb.far - sa.far]
    };
    let mut best: Option<(f64, Placement, Seen)> = None;
    for angle in angles {
        let mut placement = Placement { master, angle, from: sa.m.c, to: sb.m.c };
        // A first look, loose (the placement is not refined yet), stopped as soon as it fails.
        let moved: Vec<P> = a.iter().map(|&p| placement.apply(p)).collect();
        let mut judge = Judge::new(a.len(), super::DEAD_ZONE * tau, MAX_DETAIL, LOOSE);
        if follow_while(b, &moved, false, |i, f| judge.add(i, f.d, var_a[i] + f.at(var_b))).is_none() {
            continue;
        }
        // Iterated closest points: correspondences, then the rigid motion that fits them best
        // (Procrustes), a few times; the last pass is judged.
        for pass in 0..=ICP_PASSES {
            let moved: Vec<P> = a.iter().map(|&p| placement.apply(p)).collect();
            let near = follow(b, &moved, false);
            if pass < ICP_PASSES {
                let k = moved.len() as f64;
                let (mut cm, mut cf) = (P::default(), P::default());
                for (p, q) in moved.iter().zip(&near) {
                    cm = cm + *p * (1.0 / k);
                    cf = cf + q.p * (1.0 / k);
                }
                let (mut cross, mut dot) = (0.0, 0.0);
                for (p, q) in moved.iter().zip(&near) {
                    let (u, v) = (*p - cm, q.p - cf);
                    cross += u.x * v.y - u.y * v.x;
                    dot += u.dot(v);
                }
                // New motion: rotate by δ about cm, then move cm onto cf (Procrustes, first pass);
                // then the motion that cancels the distances along the normals of `b`
                // (point to line: it does not slide along the outline).
                let step = if pass == 0 {
                    Placement { master, angle: atan2(cross, dot), from: cm, to: cf }
                } else {
                    let (mut h, mut g) = ([[0.0; 3]; 3], [0.0; 3]);
                    for (p, q) in moved.iter().zip(&near) {
                        let t = b[(q.k + 1) % b.len()] - b[q.k % b.len()];
                        let n = P::new(-t.y, t.x).normalized_or_x();
                        let r = n.dot(*p - q.p);
                        let arm = *p - cm;
                        let jac = [n.dot(P::new(-arm.y, arm.x)), n.x, n.y];
                        for i in 0..3 {
                            g[i] -= jac[i] * r;
                            for j in 0..3 {
                                h[i][j] += jac[i] * jac[j];
                            }
                        }
                    }
                    for (i, row) in h.iter_mut().enumerate() {
                        row[i] += 1e-9;
                    }
                    let Some(x) = crate::detect::fit::solve(h, g) else { break };
                    Placement { master, angle: x[0], from: cm, to: cm + P::new(x[1], x[2]) }
                };
                placement = Placement {
                    master,
                    angle: placement.angle + step.angle,
                    from: placement.from,
                    to: step.apply(placement.to),
                };
                continue;
            }
            let mut judge = Judge::new(a.len(), super::DEAD_ZONE * tau, MAX_DETAIL, 1.0);
            if near.iter().enumerate().all(|(i, f)| judge.add(i, f.d, var_a[i] + f.at(var_b)))
                && judge.detail.iter().enumerate().all(|(i, &d)| !d || corner(a, i))
                && best.as_ref().is_none_or(|x| judge.total() < x.0)
            {
                let seen = near.iter().map(|f| (placement.back(f.p), f.at(var_b))).collect();
                best = Some((judge.total(), placement, seen));
            }
        }
    }
    best.map(|(_, p, s)| (p, s))
}

/// \[taste] Points on each side of a point that measure its turn.
const TURN_REACH: usize = 2;
/// \[taste] A point where the outline turns this much (radians) is at a corner: the pixels round it
/// differently in each copy, and it may differ beyond the noise.
const CORNER_TURN: f64 = 0.5;

/// Whether point `i` of the closed outline `pts` is at a corner.
fn corner(pts: &[P], i: usize) -> bool {
    let n = pts.len();
    let (a, b, c) = (pts[(i + n - TURN_REACH) % n], pts[i], pts[(i + TURN_REACH) % n]);
    let (u, v) = ((b - a).normalized_or_x(), (c - b).normalized_or_x());
    atan2(u.x * v.y - u.y * v.x, u.dot(v)).abs() >= CORNER_TURN
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::math::{cos, sin};

    /// A 5-pointed star outline, rotated by `phase`, at `center`, with a small `wobble`.
    fn star(center: P, phase: f64, wobble: f64) -> Vec<P> {
        let tips: Vec<P> = (0..10)
            .map(|i| {
                let r = if i % 2 == 0 { 20.0 } else { 8.0 };
                let a = phase + f64::from(i) * std::f64::consts::PI / 5.0;
                center + P::new(r * cos(a), r * sin(a))
            })
            .collect();
        let mut pts = Vec::new();
        for i in 0..10 {
            let (a, b) = (tips[i], tips[(i + 1) % 10]);
            for k in 0..12 {
                let w = if pts.len() % 2 == 0 { wobble } else { -wobble };
                pts.push(a + (b - a) * (f64::from(k) / 12.0) + P::new(0.0, w));
            }
        }
        pts
    }

    #[test]
    fn copies_are_placed_on_their_master() {
        let loops = vec![
            star(P::new(30.0, 30.0), 0.0, 0.05),
            star(P::new(100.0, 40.0), 0.4, -0.05),
            // A different shape: a bigger star.
            star(P::new(60.0, 100.0), 0.0, 0.0)
                .iter()
                .map(|&p| P::new(60.0, 100.0) + (p - P::new(60.0, 100.0)) * 1.5)
                .collect(),
        ];
        let var: Vec<Vec<f64>> = loops.iter().map(|l| vec![0.01; l.len()]).collect();
        let vars: Vec<&[f64]> = var.iter().map(Vec::as_slice).collect();
        let mut guides = Guides::default();
        let (placements, outlines) = group(&loops, &vars, &[0.0; 3], &mut guides);
        assert!(placements[0].is_none() && placements[2].is_none());
        let p = placements[1].expect("the turned star is a copy");
        assert_eq!(p.master, 0);
        // Every moved master point lies on the copy.
        let mean = &outlines[0].as_ref().expect("the master's mean outline").0;
        let moved: Vec<P> = mean.iter().map(|&q| p.apply(q)).collect();
        let worst = follow(&loops[1], &moved, false).iter().map(|x| x.d).fold(0.0, f64::max);
        assert!(worst < 0.15, "{worst}");
        assert_eq!(guides.found.len(), 1);
    }
}
