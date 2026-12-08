//! Guides: the geometric patterns found on the boundaries (straight lines, tangent arcs,
//! circles, ellipses, symmetries). The tracing follows them; the user can see them and turn
//! each one off. A guide is identified by its kind and a key point, found again at every
//! tracing (like corner edits).

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::fit::P;
use crate::num::math::sin_cos;

/// What a guide is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GuideKind {
    /// A straight part of a boundary (key: its middle).
    Line,
    /// An arc tangent to two straight parts (key: its middle).
    Arc,
    /// A whole circle (key: its topmost point).
    Circle,
    /// A whole ellipse (key: its topmost point).
    Ellipse,
    /// Mirror axes and/or rotation of a shape (key: its topmost point).
    Symmetry,
    /// A shape made identical to another one it repeats (key: its topmost point).
    Repeat,
    /// A line shared by straight segments of the whole image, even far apart (key: its middle).
    Align,
    /// A straight segment measured on the raster edges (key: its middle).
    Segment,
    /// A point where three or more zones meet (key: its position).
    Junction,
    /// A small round spot (key: its center).
    Blob,
    /// A thin stroke whose broken region was joined (stage F′; key: its middle).
    Stroke,
}

/// A guide turned off by the user.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GuideKey {
    pub kind: GuideKind,
    pub x: f32,
    pub y: f32,
}

/// Lists of guide keys in saved settings. Keys of a kind that no longer exists (the raster
/// corners, removed: corners belong to the vector tracing) are skipped when read.
pub mod keys {
    use serde::de::IntoDeserializer;
    use serde::de::value::{Error, StrDeserializer};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{GuideKey, GuideKind};

    /// # Errors
    /// Those of the serializer.
    pub fn serialize<S: Serializer>(keys: &[GuideKey], s: S) -> Result<S::Ok, S::Error> {
        keys.serialize(s)
    }

    /// # Errors
    /// Those of the list's format; a key of an unknown kind is skipped.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<GuideKey>, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            kind: String,
            x: f32,
            y: f32,
        }
        let raw = Vec::<Raw>::deserialize(d)?;
        Ok(raw
            .into_iter()
            .filter_map(|r| {
                let name: StrDeserializer<'_, Error> = r.kind.as_str().into_deserializer();
                let kind = GuideKind::deserialize(name).ok()?;
                Some(GuideKey { kind, x: r.x, y: r.y })
            })
            .collect())
    }
}

/// \[taste] How far (px) a disabled key looks for its guide.
pub const GUIDE_REACH: f64 = 2.0;

/// Whether the tracing follows a guide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum GuideStatus {
    /// Within the tolerance of the Geometry setting: followed.
    Followed,
    /// Beyond the tolerance, but the user asked for it: followed.
    Forced,
    /// Turned off by the user: ignored.
    Off,
    /// Found with a looser tolerance than the setting allows: shown, not followed.
    Candidate,
}

/// \[taste] Geometry setting used to look for candidate guides (looser than the slider's maximum).
pub const CANDIDATE_GEOMETRY: f64 = 1.5;

/// A guide of the result, for the editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Guide {
    pub kind: GuideKind,
    /// Key point (see [`GuideKind`]).
    pub x: f32,
    pub y: f32,
    pub status: GuideStatus,
    /// SVG path data drawing the guide (image px).
    pub d: String,
}

/// Guides turned off or forced by the user, and guides found while tracing.
#[derive(Debug, Clone, Default)]
pub struct Guides {
    pub disabled: Vec<GuideKey>,
    pub forced: Vec<GuideKey>,
    pub found: Vec<Guide>,
}

fn listed(keys: &[GuideKey], kind: GuideKind, key: P) -> bool {
    keys.iter().any(|k| k.kind == kind && (P::new(f64::from(k.x), f64::from(k.y)) - key).len() <= GUIDE_REACH)
}

impl Guides {
    pub fn new(disabled: &[GuideKey], forced: &[GuideKey]) -> Self {
        Guides { disabled: disabled.to_vec(), forced: forced.to_vec(), found: Vec::new() }
    }

    /// Whether the guide of `kind` at `key` is turned off.
    pub fn is_disabled(&self, kind: GuideKind, key: P) -> bool {
        listed(&self.disabled, kind, key)
    }

    /// Whether the guide of `kind` at `key` is forced on.
    pub fn is_forced(&self, kind: GuideKind, key: P) -> bool {
        listed(&self.forced, kind, key)
    }

    /// Record a guide found within the setting's tolerance (`within`) or only as a candidate;
    /// returns whether the tracing follows it.
    pub fn add(&mut self, kind: GuideKind, key: P, d: String, within: bool) -> bool {
        let status = if self.is_disabled(kind, key) {
            GuideStatus::Off
        } else if within {
            GuideStatus::Followed
        } else if listed(&self.forced, kind, key) {
            GuideStatus::Forced
        } else {
            GuideStatus::Candidate
        };
        self.found.push(Guide { kind, x: key.x as f32, y: key.y as f32, status, d });
        matches!(status, GuideStatus::Followed | GuideStatus::Forced)
    }
}

fn num(out: &mut String, v: f64) {
    let r = (v * 100.0).round() / 100.0;
    let r = if r == 0.0 { 0.0 } else { r };
    let _ = write!(out, "{r}");
}

fn pt(out: &mut String, p: P) {
    num(out, p.x);
    out.push(' ');
    num(out, p.y);
}

/// Path data of a segment.
pub fn segment(a: P, b: P) -> String {
    let mut d = String::from("M");
    pt(&mut d, a);
    d.push('L');
    pt(&mut d, b);
    d
}

/// Append a straight line to `p` to path data `d`.
pub fn line_to(d: &mut String, p: P) {
    d.push('L');
    pt(d, p);
}

/// Append an arc of radius `r` to `b` (less than 180°) to path data `d`.
pub fn arc_to(d: &mut String, b: P, r: f64, sweep: bool) {
    d.push('A');
    num(d, r);
    d.push(' ');
    num(d, r);
    let _ = write!(d, " 0 0 {} ", u8::from(sweep));
    pt(d, b);
}

/// Path data of a closed polygon.
pub fn polygon(pts: &[P]) -> String {
    let mut d = String::new();
    for (i, &p) in pts.iter().enumerate() {
        d.push(if i == 0 { 'M' } else { 'L' });
        pt(&mut d, p);
    }
    d.push('Z');
    d
}

/// Path data of an arc of radius `r` from `a` to `b` (`sweep`: SVG sweep flag; less than 180°).
pub fn arc(a: P, b: P, r: f64, sweep: bool) -> String {
    let mut d = String::from("M");
    pt(&mut d, a);
    d.push('A');
    num(&mut d, r);
    d.push(' ');
    num(&mut d, r);
    let _ = write!(d, " 0 0 {} ", u8::from(sweep));
    pt(&mut d, b);
    d
}

/// Path data of a full ellipse (a circle when `a == b`), `angle` in radians.
pub fn ellipse(center: P, a: f64, b: f64, angle: f64) -> String {
    let (s, c) = sin_cos(angle);
    let p0 = center + P::new(a * c, a * s);
    let p1 = center - P::new(a * c, a * s);
    let mut d = String::from("M");
    pt(&mut d, p0);
    for p in [p1, p0] {
        d.push('A');
        num(&mut d, a);
        d.push(' ');
        num(&mut d, b);
        d.push(' ');
        num(&mut d, angle.to_degrees());
        d.push_str(" 0 1 ");
        pt(&mut d, p);
    }
    d
}

/// A key point as the engine's point type.
pub fn point(x: f32, y: f32) -> P {
    P::new(f64::from(x), f64::from(y))
}

/// \[taste] Edits look this far (px) from their key for the path of a guide (§7.3, migration).
pub const PATH_REACH: f64 = 1.0;

/// Whether an edit made on a guide of kind `edit` applies to a guide of kind `kind`: the same
/// kind, or its counterpart in the other tracer (§7.3: Line → Segment, …).
pub fn compatible(edit: GuideKind, kind: GuideKind) -> bool {
    use GuideKind as K;
    edit == kind
        || matches!(
            (edit, kind),
            (K::Line, K::Segment | K::Align)
                | (K::Segment | K::Align, K::Line)
                | (K::Arc, K::Circle)
                | (K::Circle, K::Arc)
        )
}

/// Whether the edit `edit` applies to guide `g`: compatible kinds, and the edit's key within
/// [`GUIDE_REACH`] of the guide's key or within [`PATH_REACH`] of its drawing (the key of a
/// line moves when the tracing cuts it elsewhere; its path does not).
pub fn edit_applies(edit: &GuideKey, kind: GuideKind, key: P, d: &str) -> bool {
    let k = P::new(f64::from(edit.x), f64::from(edit.y));
    compatible(edit.kind, kind) && ((k - key).len() <= GUIDE_REACH || path_distance(d, k) <= PATH_REACH)
}

impl Guides {
    /// Status of a raster guide of `kind` at `key` (known to `sigma` px) drawn by `d`: the edits
    /// apply within max(`GUIDE_REACH`, 3σ) of the key (§7.3) or along the drawing
    /// ([`edit_applies`]).
    pub fn status_on_path(&self, kind: GuideKind, key: P, sigma: f64, d: &str) -> GuideStatus {
        let reach = GUIDE_REACH.max(3.0 * sigma);
        let hit = |keys: &[GuideKey]| {
            keys.iter().any(|e| {
                (e.kind == kind && (P::new(f64::from(e.x), f64::from(e.y)) - key).len() <= reach)
                    || edit_applies(e, kind, key, d)
            })
        };
        if hit(&self.disabled) {
            GuideStatus::Off
        } else if hit(&self.forced) {
            GuideStatus::Forced
        } else {
            GuideStatus::Candidate
        }
    }

    /// [`Guides::add`] with the migration rule of [`edit_applies`].
    pub fn add_on_path(&mut self, kind: GuideKind, key: P, d: String, within: bool) -> bool {
        let hit = |keys: &[GuideKey]| keys.iter().any(|e| edit_applies(e, kind, key, &d));
        let status = if hit(&self.disabled) {
            GuideStatus::Off
        } else if within {
            GuideStatus::Followed
        } else if hit(&self.forced) {
            GuideStatus::Forced
        } else {
            GuideStatus::Candidate
        };
        self.found.push(Guide { kind, x: key.x as f32, y: key.y as f32, status, d });
        matches!(status, GuideStatus::Followed | GuideStatus::Forced)
    }
}

/// Path data of absolute `M`, `L`, `A` and `Z` commands scaled by `kx` along x and `ky` along y
/// (the radii of the arcs by their geometric mean; the rotation and the flags are kept).
pub fn scale_path(d: &str, kx: f64, ky: f64) -> String {
    let kr = (kx * ky).sqrt();
    let mut out = String::with_capacity(d.len());
    let mut cmd = 'M';
    let mut slot = 0usize;
    for t in tokenize(d) {
        if t.len() == 1 && t.chars().all(|c| c.is_ascii_alphabetic()) {
            cmd = t.chars().next().unwrap_or('M');
            slot = 0;
            out.push(cmd);
            continue;
        }
        let Ok(v) = t.parse::<f64>() else { return d.to_owned() };
        // Position of the number within its command's arguments (repeated arguments wrap).
        let (factor, last) = match cmd {
            'M' | 'L' => (if slot.is_multiple_of(2) { Some(kx) } else { Some(ky) }, 2),
            'A' => (
                match slot % 7 {
                    0 | 1 => Some(kr),
                    5 => Some(kx),
                    6 => Some(ky),
                    _ => None,
                },
                7,
            ),
            _ => return d.to_owned(),
        };
        if !out.ends_with(cmd) {
            out.push(' ');
        }
        match factor {
            Some(k) => num(&mut out, v * k),
            None => out.push_str(&t),
        }
        slot = (slot + 1) % last;
    }
    out
}

/// The commands and numbers of path data.
fn tokenize(d: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() && ch != 'e' {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            tokens.push(ch.to_string());
        } else if ch == ' ' || ch == ',' {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else if ch == '-' && !cur.is_empty() && !cur.ends_with('e') {
            tokens.push(std::mem::take(&mut cur));
            cur.push(ch);
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

/// Points along path data made of absolute `M`, `L`, `A` and `Z` commands (what the guides
/// draw), every half pixel at most.
pub fn path_points(d: &str) -> Vec<P> {
    let tokens = tokenize(d);
    let mut out = Vec::new();
    let (mut at, mut start) = (P::default(), P::default());
    let mut i = 0;
    let mut cmd = 'M';
    let num = |t: Option<&String>| t.and_then(|v| v.parse::<f64>().ok());
    let line = |out: &mut Vec<P>, a: P, b: P| {
        let k = (2.0 * (b - a).len()).ceil().max(1.0) as usize;
        out.extend((1..=k).map(|j| a + (b - a) * (j as f64 / k as f64)));
    };
    while i < tokens.len() {
        if tokens[i].len() == 1 && tokens[i].chars().all(|c| c.is_ascii_alphabetic()) {
            cmd = tokens[i].chars().next().unwrap_or('M');
            i += 1;
            if cmd == 'Z' || cmd == 'z' {
                line(&mut out, at, start);
                at = start;
                continue;
            }
        }
        match cmd {
            'M' | 'L' => {
                let (Some(x), Some(y)) = (num(tokens.get(i)), num(tokens.get(i + 1))) else { break };
                i += 2;
                let p = P::new(x, y);
                if cmd == 'M' {
                    out.push(p);
                    start = p;
                    cmd = 'L';
                } else {
                    line(&mut out, at, p);
                }
                at = p;
            }
            'A' => {
                let v: Vec<f64> = (0..7).filter_map(|k| num(tokens.get(i + k))).collect();
                if v.len() < 7 {
                    break;
                }
                i += 7;
                let to = P::new(v[5], v[6]);
                out.extend(arc_points(at, to, v[0], v[1], v[2].to_radians(), v[3] != 0.0, v[4] != 0.0));
                at = to;
            }
            _ => break,
        }
    }
    out
}

/// Points of an SVG elliptical arc (endpoint parametrization, SVG 1.1 F.6.5).
fn arc_points(a: P, b: P, rx: f64, ry: f64, phi: f64, large: bool, sweep: bool) -> Vec<P> {
    let (s, c) = sin_cos(phi);
    let (dx, dy) = ((a.x - b.x) / 2.0, (a.y - b.y) / 2.0);
    let (x1, y1) = (c * dx + s * dy, -s * dx + c * dy);
    let (mut rx, mut ry) = (rx.abs().max(1e-9), ry.abs().max(1e-9));
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large == sweep {
        k = -k;
    }
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let center =
        P::new(c * cx1 - s * cy1 + f64::midpoint(a.x, b.x), s * cx1 + c * cy1 + f64::midpoint(a.y, b.y));
    let angle = |ux: f64, uy: f64| crate::num::math::atan2(uy, ux);
    let t1 = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dt = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - t1;
    let tau = std::f64::consts::TAU;
    if sweep && dt < 0.0 {
        dt += tau;
    } else if !sweep && dt > 0.0 {
        dt -= tau;
    }
    let steps = ((dt.abs() * rx.max(ry)) * 2.0).ceil().clamp(1.0, 2000.0) as usize;
    (1..=steps)
        .map(|j| {
            let t = t1 + dt * j as f64 / steps as f64;
            let (st, ct) = sin_cos(t);
            let (x, y) = (rx * ct, ry * st);
            center + P::new(c * x - s * y, s * x + c * y)
        })
        .collect()
}

/// Distance from `p` to the drawing of a guide (path data).
pub fn path_distance(d: &str, p: P) -> f64 {
    path_points(d).iter().map(|&q| (q - p).len()).fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_guides_are_found_again_by_kind_and_position() {
        let off = [GuideKey { kind: GuideKind::Circle, x: 10.0, y: 10.0 }];
        let forced = [GuideKey { kind: GuideKind::Arc, x: 0.0, y: 0.0 }];
        let mut guides = Guides::new(&off, &forced);
        // Slightly moved (the tracing changed a little): still off.
        let circle = ellipse(P::new(11.0, 10.5), 5.0, 5.0, 0.0);
        assert!(!guides.add(GuideKind::Circle, P::new(11.0, 10.5), circle, true));
        // Other kind or too far: on.
        assert!(guides.add(GuideKind::Ellipse, P::new(10.0, 10.0), String::new(), true));
        assert!(guides.add(GuideKind::Circle, P::new(14.0, 10.0), String::new(), true));
        // A candidate is followed only when forced.
        assert!(!guides.add(GuideKind::Arc, P::new(30.0, 0.0), String::new(), false));
        assert!(guides.add(GuideKind::Arc, P::new(0.5, 0.5), String::new(), false));
        let status: Vec<GuideStatus> = guides.found.iter().map(|g| g.status).collect();
        assert_eq!(
            status,
            [
                GuideStatus::Off,
                GuideStatus::Followed,
                GuideStatus::Followed,
                GuideStatus::Candidate,
                GuideStatus::Forced
            ]
        );
        assert!(guides.found[0].d.starts_with("M16 10.5A5 5 0 0 1 6 10.5"), "{}", guides.found[0].d);
    }

    #[test]
    fn paths_scale_with_their_arcs() {
        let d = format!(
            "{}{}",
            segment(P::new(1.0, 2.0), P::new(3.0, 4.0)),
            ellipse(P::new(10.0, 10.0), 4.0, 2.0, 0.5)
        );
        let scaled = scale_path(&d, 2.0, 2.0);
        let (a, b) = (path_points(&d), path_points(&scaled));
        assert!(scaled.starts_with("M2 4L6 8M"), "{scaled}");
        // Same drawing at twice the size (the rotation in degrees kept).
        let near = |p: P| b.iter().map(|&q| (q - p * 2.0).len()).fold(f64::INFINITY, f64::min);
        assert!(a.iter().all(|&p| near(p) < 0.6), "{scaled}");
    }

    #[test]
    fn edits_migrate_along_the_drawing_of_the_guides() {
        // A line edit made on the middle of an old line applies to a new line cut elsewhere and
        // to a segment through it; an arc edit to a rounded corner.
        let line = GuideKey { kind: GuideKind::Line, x: 50.0, y: 10.0 };
        assert!(edit_applies(
            &line,
            GuideKind::Line,
            P::new(30.0, 10.2),
            &segment(P::new(0.0, 10.2), P::new(60.0, 10.2))
        ));
        assert!(edit_applies(
            &line,
            GuideKind::Segment,
            P::new(70.0, 10.0),
            &segment(P::new(40.0, 10.0), P::new(100.0, 10.0))
        ));
        assert!(!edit_applies(
            &line,
            GuideKind::Line,
            P::new(30.0, 13.0),
            &segment(P::new(0.0, 13.0), P::new(60.0, 13.0))
        ));
        assert!(!edit_applies(&line, GuideKind::Circle, P::new(50.0, 10.0), ""));
        // A circle of radius 5 around (10, 10): its path passes by (15, 10) and (10, 5).
        let d = ellipse(P::new(10.0, 10.0), 5.0, 5.0, 0.0);
        let arc_edit = GuideKey { kind: GuideKind::Arc, x: 10.0, y: 4.6 };
        assert!(edit_applies(&arc_edit, GuideKind::Circle, P::new(10.0, 15.0), &d));
        let pts = path_points(&arc(P::new(0.0, 0.0), P::new(10.0, 0.0), 5.0, true));
        assert!(pts.iter().all(|p| ((*p - P::new(5.0, 0.0)).len() - 5.0).abs() < 1e-6), "{pts:?}");
        assert!(pts.iter().any(|p| (p.y.abs() - 5.0).abs() < 0.1));
    }
}
