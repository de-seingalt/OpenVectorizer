//! Rendering of the engine's own SVG output with the coverage rasterizer of `core`, and the
//! seam measurement of docs/ALGORITHME.md §8.3.
//!
//! Browsers anti-alias each shape on its own and then compose it over what is already drawn:
//! where two shapes share a boundary, the boundary pixel is covered at, say, 75 % then 25 %,
//! and the colour beneath shows through (about 19 % of it here). [`composite`] reproduces that
//! composition, shape by shape. [`tiled`] is the same geometry without that artefact: each
//! pixel takes the colours of the filled paths in proportion to the area they cover (exact for
//! the cut-out output, whose paths tile the plane). A seam is the difference between the two
//! on the pixels of shared boundaries.
//!
//! Only the subset of SVG that the engine writes is read: `<path>` elements with `fill` or
//! `stroke` / `stroke-width`, and path data made of absolute `M`, `L`, `C` and `Z`.

use super::{Pt, Rgb};
use crate::raster::oklab::{decode, to_oklab};
use crate::raster::{Coverage, Plane};

/// One `<path>` of the document.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub color: [u8; 3],
    /// `None` for a filled path, the stroke width for a stroked one.
    pub stroke: Option<f64>,
    /// Polylines, Béziers flattened; closed for a filled path.
    pub contours: Vec<Vec<Pt>>,
}

/// A parsed document: its size and its paths in painting order.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub width: u32,
    pub height: u32,
    pub paths: Vec<Path>,
}

/// Flattening of the Béziers: segments per pixel of control polygon length (at scale 1).
const FLATTEN_PER_PX: f64 = 4.0;
/// Sides of the polygon that stands for the round joins of a stroke.
const JOIN_SIDES: usize = 16;

/// Parse the engine's SVG output. `None` if it is not of that form.
pub fn parse(svg: &str) -> Option<Document> {
    let view = attribute(svg, "viewBox")?;
    let size: Vec<f64> = view.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    let (width, height) = (*size.get(2)? as u32, *size.get(3)? as u32);
    let mut paths = Vec::new();
    // Shared outlines (`<defs>`, drawn by `<use>` with a fill and a transform).
    let mut shared: Vec<(&str, Vec<Vec<Pt>>)> = Vec::new();
    for element in svg.split('<').skip(1) {
        if let Some(rest) = element.strip_prefix("path") {
            let element = &rest[..rest.find("/>")?];
            if let Some(id) = attribute(element, "id") {
                shared.push((id, path_data(attribute(element, "d")?)?));
                continue;
            }
            let (color, stroke) = match attribute(element, "stroke") {
                Some(c) => (hex(c)?, Some(attribute(element, "stroke-width")?.parse().ok()?)),
                None => (hex(attribute(element, "fill")?)?, None),
            };
            paths.push(Path { color, stroke, contours: path_data(attribute(element, "d")?)? });
        } else if let Some(rest) = element.strip_prefix("use") {
            let element = &rest[..rest.find("/>")?];
            let id = attribute(element, "href")?.strip_prefix('#')?;
            let contours = &shared.iter().find(|(k, _)| *k == id)?.1;
            let m: Vec<f64> = match attribute(element, "transform") {
                Some(t) => t
                    .strip_prefix("matrix(")?
                    .strip_suffix(')')?
                    .split_whitespace()
                    .map(|v| v.parse().ok())
                    .collect::<Option<Vec<f64>>>()?,
                None => vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            };
            let moved = contours
                .iter()
                .map(|c| {
                    c.iter().map(|&(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])).collect()
                })
                .collect();
            paths.push(Path { color: hex(attribute(element, "fill")?)?, stroke: None, contours: moved });
        }
    }
    Some(Document { width, height, paths })
}

fn attribute<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let start = text.find(&key)? + key.len();
    Some(&text[start..start + text[start..].find('"')?])
}

fn hex(c: &str) -> Option<[u8; 3]> {
    let c = c.strip_prefix('#')?;
    let v = u32::from_str_radix(c, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Contours of path data; Béziers are flattened.
fn path_data(d: &str) -> Option<Vec<Vec<Pt>>> {
    let mut tokens: Vec<Token> = Vec::new();
    let mut number = String::new();
    let flush = |number: &mut String, tokens: &mut Vec<Token>| -> Option<()> {
        if !number.is_empty() {
            tokens.push(Token::Number(number.parse().ok()?));
            number.clear();
        }
        Some(())
    };
    for ch in d.chars() {
        match ch {
            'M' | 'L' | 'C' | 'Z' => {
                flush(&mut number, &mut tokens)?;
                tokens.push(Token::Command(ch));
            }
            '-' if !number.is_empty() && !number.ends_with('e') => {
                flush(&mut number, &mut tokens)?;
                number.push(ch);
            }
            ' ' | ',' => flush(&mut number, &mut tokens)?,
            _ => number.push(ch),
        }
    }
    flush(&mut number, &mut tokens)?;
    let mut contours: Vec<Vec<Pt>> = Vec::new();
    let mut i = 0;
    let mut command = 'M';
    let take = |i: &mut usize| -> Option<Pt> {
        match (tokens.get(*i), tokens.get(*i + 1)) {
            (Some(&Token::Number(x)), Some(&Token::Number(y))) => {
                *i += 2;
                Some((x, y))
            }
            _ => None,
        }
    };
    while i < tokens.len() {
        if let Token::Command(c) = tokens[i] {
            command = c;
            i += 1;
            if c == 'Z' {
                continue;
            }
        }
        match command {
            'M' => contours.push(vec![take(&mut i)?]),
            'L' => {
                let p = take(&mut i)?;
                contours.last_mut()?.push(p);
            }
            'C' => {
                let (c1, c2, e) = (take(&mut i)?, take(&mut i)?, take(&mut i)?);
                let contour = contours.last_mut()?;
                let s = *contour.last()?;
                let len = dist(s, c1) + dist(c1, c2) + dist(c2, e);
                let n = ((len * FLATTEN_PER_PX).ceil() as usize).clamp(1, 1000);
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let u = 1.0 - t;
                    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    contour.push((
                        a * s.0 + b * c1.0 + c * c2.0 + d * e.0,
                        a * s.1 + b * c1.1 + c * c2.1 + d * e.1,
                    ));
                }
            }
            _ => return None,
        }
    }
    Some(contours)
}

#[derive(Debug, Clone, Copy)]
enum Token {
    Command(char),
    Number(f64),
}

fn dist(a: Pt, b: Pt) -> f64 {
    ((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)).sqrt()
}

/// Coverage of one path at `scale`, over its bounding box: (left, top, coverage).
fn coverage(path: &Path, scale: f64, width: u32, height: u32) -> Option<(u32, u32, Plane<f64>)> {
    let mut shapes: Vec<Vec<Pt>> = Vec::new();
    match path.stroke {
        None => shapes
            .extend(path.contours.iter().map(|c| c.iter().map(|p| (p.0 * scale, p.1 * scale)).collect())),
        Some(w) => {
            // Union of the segments as rectangles and of the joins as discs. They are added to
            // one accumulator, whose clamped winding slightly overestimates the coverage of
            // the pixels where two pieces overlap partly.
            let r = 0.5 * w * scale;
            for c in &path.contours {
                let pts: Vec<Pt> = c.iter().map(|p| (p.0 * scale, p.1 * scale)).collect();
                for pair in pts.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let len = dist(a, b);
                    if len < 1e-12 {
                        continue;
                    }
                    let (nx, ny) = (-(b.1 - a.1) / len * r, (b.0 - a.0) / len * r);
                    shapes.push(vec![
                        (a.0 + nx, a.1 + ny),
                        (b.0 + nx, b.1 + ny),
                        (b.0 - nx, b.1 - ny),
                        (a.0 - nx, a.1 - ny),
                    ]);
                }
                for &p in &pts {
                    shapes.push(
                        (0..JOIN_SIDES)
                            .map(|k| {
                                let t = std::f64::consts::TAU * k as f64 / JOIN_SIDES as f64;
                                (p.0 + r * crate::num::math::cos(t), p.1 + r * crate::num::math::sin(t))
                            })
                            .collect(),
                    );
                }
            }
        }
    }
    let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for p in shapes.iter().flatten() {
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
    }
    let x0 = lo.0.floor().clamp(0.0, f64::from(width)) as u32;
    let y0 = lo.1.floor().clamp(0.0, f64::from(height)) as u32;
    let x1 = hi.0.ceil().clamp(0.0, f64::from(width)) as u32;
    let y1 = hi.1.ceil().clamp(0.0, f64::from(height)) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut cov = Coverage::new(x1 - x0, y1 - y0);
    for s in &shapes {
        let local: Vec<Pt> = s.iter().map(|p| (p.0 - f64::from(x0), p.1 - f64::from(y0))).collect();
        cov.contour(&local);
    }
    Some((x0, y0, cov.finish()))
}

fn rgb(c: [u8; 3]) -> Rgb {
    c.map(|v| f64::from(v) / 255.0)
}

/// The document at `scale`, composed shape by shape like a browser (source-over in gamma
/// encoded sRGB). Planes: R, G, B premultiplied by alpha, and alpha.
pub fn composite(doc: &Document, scale: u32) -> [Plane<f64>; 4] {
    let (w, h) = (doc.width * scale, doc.height * scale);
    let mut out = [0, 1, 2, 3].map(|_| Plane::new(w, h, 0.0));
    for path in &doc.paths {
        let Some((x0, y0, cov)) = coverage(path, f64::from(scale), w, h) else { continue };
        let c = rgb(path.color);
        for y in 0..cov.height() {
            for x in 0..cov.width() {
                let k = cov.get(x, y);
                if k == 0.0 {
                    continue;
                }
                let (px, py) = (x0 + x, y0 + y);
                for (i, plane) in out.iter_mut().enumerate() {
                    let src = if i == 3 { 1.0 } else { c[i] };
                    plane.set(px, py, src * k + plane.get(px, py) * (1.0 - k));
                }
            }
        }
    }
    out
}

/// The filled paths of the document at `scale`, each pixel the area-weighted sum of their
/// colours (premultiplied, as [`composite`]), and the number of paths that cover part of it.
pub fn tiled(doc: &Document, scale: u32) -> ([Plane<f64>; 4], Plane<u8>) {
    let (w, h) = (doc.width * scale, doc.height * scale);
    let mut out = [0, 1, 2, 3].map(|_| Plane::new(w, h, 0.0));
    let mut count = Plane::new(w, h, 0u8);
    for path in doc.paths.iter().filter(|p| p.stroke.is_none()) {
        let Some((x0, y0, cov)) = coverage(path, f64::from(scale), w, h) else { continue };
        let c = rgb(path.color);
        for y in 0..cov.height() {
            for x in 0..cov.width() {
                let k = cov.get(x, y);
                if k <= PARTIAL {
                    continue;
                }
                let (px, py) = (x0 + x, y0 + y);
                for (i, plane) in out.iter_mut().enumerate() {
                    let src = if i == 3 { 1.0 } else { c[i] };
                    plane.set(px, py, plane.get(px, py) + src * k);
                }
                count.set(px, py, count.get(px, py).saturating_add(1));
            }
        }
    }
    (out, count)
}

/// Coverage under which a path does not count as touching a pixel.
const PARTIAL: f64 = 0.01;

/// Colour error on the pixels of shared boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Seams {
    /// Pixels covered in part by two filled paths or more (at the scale of the render).
    pub pixels: u64,
    /// Mean and 95th percentile of the Oklab distance between the browser-like composition and
    /// the seamless one, over those pixels (both over white).
    pub mean: f64,
    pub p95: f64,
}

/// Seams of `drawn` (the document as a browser draws it) against the seamless rendering of
/// `cutout` (the same boundaries, written as paths that tile the plane), at `scale`.
pub fn seams(drawn: &Document, cutout: &Document, scale: u32) -> Seams {
    let shown = composite(drawn, scale);
    let (ideal, count) = tiled(cutout, scale);
    let over_white = |p: &[Plane<f64>; 4], x: u32, y: u32| {
        let a = p[3].get(x, y).min(1.0);
        to_oklab([0, 1, 2].map(|i| decode((p[i].get(x, y) + (1.0 - a)).clamp(0.0, 1.0))))
    };
    let mut errors = Vec::new();
    for y in 0..count.height() {
        for x in 0..count.width() {
            if count.get(x, y) < 2 {
                continue;
            }
            let (a, b) = (over_white(&shown, x, y), over_white(&ideal, x, y));
            errors.push(
                ((a[0] - b[0]) * (a[0] - b[0])
                    + (a[1] - b[1]) * (a[1] - b[1])
                    + (a[2] - b[2]) * (a[2] - b[2]))
                    .sqrt(),
            );
        }
    }
    if errors.is_empty() {
        return Seams::default();
    }
    let mean = errors.iter().sum::<f64>() / errors.len() as f64;
    errors.sort_by(f64::total_cmp);
    let p95 = errors[((errors.len() - 1) as f64 * 0.95).round() as usize];
    Seams { pixels: errors.len() as u64, mean, p95 }
}
