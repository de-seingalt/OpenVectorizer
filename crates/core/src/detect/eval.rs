//! Measurement of stage D against synthetic ground truth (docs/ALGORITHME.md §13.1): segments
//! (recall, error at the ends), corners (detection, position, sharp or rounded, radius),
//! circles and ellipses (centre, axes, angle), and the guides found on images without any
//! structure. Used by the tests and by `openvectorizer detect`.

use super::{DetectConfig, Detections, Geometry, Kind, detect};
use crate::RgbaImage;
use crate::analysis::analyze;
use crate::edges::{EdgeConfig, detect as edges};
use crate::synth::{Feature, Pt, Scene};

/// Truth segments shorter than this (px) are not counted: the a contrario test cannot find
/// them in a 256 px image (≈ 12 px, §6.1), and they are mostly the short sides of fillets.
pub const MIN_SEGMENT: f64 = 15.0;

/// Stages A to D on `image`.
pub fn run(image: &RgbaImage, config: &DetectConfig) -> Detections {
    let mut clock = || 0.0;
    let (analysis, _) = analyze(image, &mut clock);
    let (e, _) = edges(image, &analysis, &EdgeConfig::default(), &mut clock);
    detect(image, &analysis, &e, config, &mut clock).0
}

/// Accuracy of stage D over one or several scenes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Accuracy {
    pub segments: usize,
    pub segments_found: usize,
    /// Sum of squared end errors, and ends measured.
    pub end_sq: f64,
    pub ends: usize,
    pub corners: usize,
    pub corners_found: usize,
    pub corner_sq: f64,
    /// Found corners whose sharp/rounded decision is right.
    pub kind_right: usize,
    /// Rounded corners found rounded: sum of |relative radius error|, count.
    pub radius_err: f64,
    pub radius_n: usize,
    pub circles: usize,
    pub circles_found: usize,
    pub circle_sq: f64,
    pub circle_r_rel: f64,
    pub ellipses: usize,
    pub ellipses_found: usize,
    pub ellipse_sq: f64,
    pub axes_rel: f64,
    pub angle_deg: f64,
    /// Detected segments, corners and conics that match no truth feature.
    pub extra_segments: usize,
    pub extra_corners: usize,
    pub extra_conics: usize,
    /// Blobs (the measurement scenes have no dot: all are extra).
    pub blobs: usize,
}

impl Accuracy {
    pub fn merge(&mut self, o: &Accuracy) {
        macro_rules! add {
            ($($f:ident),*) => { $(self.$f += o.$f;)* };
        }
        add!(
            segments,
            segments_found,
            end_sq,
            ends,
            corners,
            corners_found,
            corner_sq,
            kind_right,
            radius_err,
            radius_n,
            circles,
            circles_found,
            circle_sq,
            circle_r_rel,
            ellipses,
            ellipses_found,
            ellipse_sq,
            axes_rel,
            angle_deg,
            extra_segments,
            extra_corners,
            extra_conics,
            blobs
        );
    }

    fn ratio(a: usize, b: usize) -> f64 {
        a as f64 / b.max(1) as f64
    }

    pub fn segment_recall(&self) -> f64 {
        Self::ratio(self.segments_found, self.segments)
    }

    pub fn end_rms(&self) -> f64 {
        (self.end_sq / self.ends.max(1) as f64).sqrt()
    }

    pub fn corner_rate(&self) -> f64 {
        Self::ratio(self.corners_found, self.corners)
    }

    pub fn corner_rms(&self) -> f64 {
        (self.corner_sq / self.corners_found.max(1) as f64).sqrt()
    }

    pub fn kind_rate(&self) -> f64 {
        Self::ratio(self.kind_right, self.corners_found)
    }

    pub fn radius_error(&self) -> f64 {
        self.radius_err / self.radius_n.max(1) as f64
    }

    pub fn circle_rms(&self) -> f64 {
        (self.circle_sq / self.circles_found.max(1) as f64).sqrt()
    }

    pub fn circle_radius_error(&self) -> f64 {
        self.circle_r_rel / self.circles_found.max(1) as f64
    }

    pub fn ellipse_rms(&self) -> f64 {
        (self.ellipse_sq / self.ellipses_found.max(1) as f64).sqrt()
    }

    pub fn axes_error(&self) -> f64 {
        self.axes_rel / (2 * self.ellipses_found).max(1) as f64
    }

    pub fn angle_error(&self) -> f64 {
        self.angle_deg / self.ellipses_found.max(1) as f64
    }
}

fn dist(a: Pt, b: Pt) -> f64 {
    ((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)).sqrt()
}

/// Whether detected segment (a, b) lies on the truth line (from, to): direction within 3°,
/// ends within 1.5 px of the line. Returns the overlap of the projections (px).
fn on_line(a: Pt, b: Pt, from: Pt, to: Pt) -> Option<f64> {
    let len = dist(from, to);
    let t = ((to.0 - from.0) / len, (to.1 - from.1) / len);
    let dl = dist(a, b).max(1e-9);
    let d = ((b.0 - a.0) / dl, (b.1 - a.1) / dl);
    if (t.0 * d.0 + t.1 * d.1).abs() < crate::num::math::cos(3f64.to_radians()) {
        return None;
    }
    let lateral = |p: Pt| ((p.0 - from.0) * t.1 - (p.1 - from.1) * t.0).abs();
    if lateral(a) > 1.5 || lateral(b) > 1.5 {
        return None;
    }
    let s = |p: Pt| (p.0 - from.0) * t.0 + (p.1 - from.1) * t.1;
    let (lo, hi) = (s(a).min(s(b)), s(a).max(s(b)));
    Some((hi.min(len) - lo.max(0.0)).max(0.0))
}

/// Compare the guides of `d` with the features of `scene`.
#[allow(clippy::too_many_lines)]
pub fn measure(d: &Detections, scene: &Scene) -> Accuracy {
    let mut acc = Accuracy::default();
    let features = scene.features();
    let guides = &d.arena.guides;
    let segs: Vec<(Pt, Pt)> = guides
        .iter()
        .filter_map(|g| match g.geometry {
            Geometry::Segment { a, b } => Some((a, b)),
            _ => None,
        })
        .collect();
    let corners: Vec<(Pt, f64)> = guides
        .iter()
        .filter_map(|g| match g.geometry {
            Geometry::Corner { vertex, radius, .. } => Some((vertex, radius)),
            _ => None,
        })
        .collect();
    let mut seg_used = vec![false; segs.len()];
    let mut corner_used = vec![false; corners.len()];
    let mut conic_used = vec![false; guides.len()];
    for f in &features {
        match *f {
            Feature::Segment { from, to } => {
                let matches: Vec<(usize, f64)> = segs
                    .iter()
                    .enumerate()
                    .filter_map(|(k, &(a, b))| on_line(a, b, from, to).map(|o| (k, o)))
                    .collect();
                for &(k, _) in &matches {
                    seg_used[k] = true;
                }
                if dist(from, to) < MIN_SEGMENT {
                    continue;
                }
                acc.segments += 1;
                let best = matches.iter().copied().max_by(|x, y| x.1.total_cmp(&y.1).then(y.0.cmp(&x.0)));
                if let Some((k, overlap)) = best
                    && overlap >= 0.5 * dist(from, to)
                {
                    acc.segments_found += 1;
                    let (a, b) = segs[k];
                    let e1 = dist(a, from) * dist(a, from) + dist(b, to) * dist(b, to);
                    let e2 = dist(a, to) * dist(a, to) + dist(b, from) * dist(b, from);
                    acc.end_sq += e1.min(e2);
                    acc.ends += 2;
                }
            }
            Feature::Corner { vertex, radius, .. } => {
                acc.corners += 1;
                let reach = 3.0 + 0.5 * radius;
                let best = corners
                    .iter()
                    .enumerate()
                    .map(|(k, &(v, _))| (k, dist(v, vertex)))
                    .filter(|&(_, e)| e <= reach)
                    .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
                if let Some((k, e)) = best {
                    corner_used[k] = true;
                    acc.corners_found += 1;
                    acc.corner_sq += e * e;
                    let r = corners[k].1;
                    if (r > 0.0) == (radius > 0.0) {
                        acc.kind_right += 1;
                    }
                    if r > 0.0 && radius > 0.0 {
                        acc.radius_err += (r / radius - 1.0).abs();
                        acc.radius_n += 1;
                    }
                }
            }
            Feature::Circle { center, r } => {
                acc.circles += 1;
                let best = guides
                    .iter()
                    .enumerate()
                    .filter_map(|(k, g)| match g.geometry {
                        Geometry::Circle { circle, .. } if (circle.r / r - 1.0).abs() < 0.1 => {
                            Some((k, dist(circle.c, center), circle.r))
                        }
                        _ => None,
                    })
                    .filter(|&(_, e, _)| e <= 2.0)
                    .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
                if let Some((k, e, rr)) = best {
                    conic_used[k] = true;
                    acc.circles_found += 1;
                    acc.circle_sq += e * e;
                    acc.circle_r_rel += (rr / r - 1.0).abs();
                }
            }
            Feature::Ellipse { center, a, b, angle } => {
                acc.ellipses += 1;
                let best = guides
                    .iter()
                    .enumerate()
                    .filter_map(|(k, g)| match g.geometry {
                        Geometry::Ellipse { ellipse, .. } => Some((k, dist(ellipse.c, center), ellipse)),
                        _ => None,
                    })
                    .filter(|&(_, e, _)| e <= 3.0)
                    .min_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
                if let Some((k, e, el)) = best {
                    conic_used[k] = true;
                    acc.ellipses_found += 1;
                    acc.ellipse_sq += e * e;
                    acc.axes_rel += (el.a / a - 1.0).abs() + (el.b / b - 1.0).abs();
                    let pi = std::f64::consts::PI;
                    let da = (el.angle - angle).rem_euclid(pi);
                    acc.angle_deg += da.min(pi - da).to_degrees();
                }
            }
        }
    }
    acc.extra_segments = seg_used.iter().filter(|u| !**u).count();
    acc.extra_corners = corner_used.iter().filter(|u| !**u).count();
    acc.extra_conics = guides
        .iter()
        .enumerate()
        .filter(|(k, g)| matches!(g.kind, Kind::Arc | Kind::Circle | Kind::Ellipse) && !conic_used[*k])
        .count();
    acc.blobs = guides.iter().filter(|g| g.kind == Kind::Blob).count();
    acc
}

/// Number of guides of each kind in `d` (segments, corners and junctions, arcs/circles/ellipses,
/// blobs): on an image without structure, all are false detections.
pub fn counts(d: &Detections) -> [usize; 4] {
    let mut out = [0; 4];
    for g in &d.arena.guides {
        let k = match g.kind {
            Kind::Segment => 0,
            Kind::Corner | Kind::Junction => 1,
            Kind::Arc | Kind::Circle | Kind::Ellipse => 2,
            Kind::Blob => 3,
        };
        out[k] += 1;
    }
    out
}

/// Lines describing what `d` misses or gets wrong against `scene` (debugging aid).
pub fn mismatches(d: &Detections, scene: &Scene) -> Vec<String> {
    let mut out = Vec::new();
    let segs: Vec<(Pt, Pt)> = d
        .arena
        .guides
        .iter()
        .filter_map(|g| match g.geometry {
            Geometry::Segment { a, b } => Some((a, b)),
            _ => None,
        })
        .collect();
    for f in scene.features() {
        match f {
            Feature::Segment { from, to } if dist(from, to) >= MIN_SEGMENT => {
                let best = segs
                    .iter()
                    .filter(|&&(a, b)| on_line(a, b, from, to).is_some())
                    .map(|&(a, b)| (dist(a, from).max(dist(b, to)).min(dist(a, to).max(dist(b, from))), a, b))
                    .min_by(|x, y| x.0.total_cmp(&y.0));
                match best {
                    Some((e, a, b)) if e > 1.0 => {
                        out.push(format!("segment {from:.1?}->{to:.1?}: {a:.1?}->{b:.1?} ({e:.1} px)"));
                    }
                    None => out.push(format!("segment {from:.1?}->{to:.1?}: missing")),
                    _ => {}
                }
            }
            Feature::Corner { vertex, radius, angle } => {
                let best = d
                    .arena
                    .guides
                    .iter()
                    .filter_map(|g| match g.geometry {
                        Geometry::Corner { vertex: v, radius: r, .. } => Some((dist(v, vertex), r)),
                        _ => None,
                    })
                    .min_by(|x, y| x.0.total_cmp(&y.0));
                match best {
                    Some((e, r)) if e <= 3.0 + 0.5 * radius => {
                        if (r > 0.0) != (radius > 0.0) {
                            out.push(format!(
                                "corner {vertex:.1?} {:.0}° r {radius:.1}: found r {r:.2}",
                                angle.to_degrees()
                            ));
                        }
                    }
                    _ => out.push(format!(
                        "corner {vertex:.1?} {:.0}° r {radius:.1}: missing",
                        angle.to_degrees()
                    )),
                }
            }
            _ => {}
        }
    }
    for g in &d.arena.guides {
        if matches!(g.kind, Kind::Arc | Kind::Circle | Kind::Ellipse) {
            out.push(format!("conic {:?} {:.1?} sig {:.1}", g.kind, g.params, g.significance));
        }
    }
    out
}
