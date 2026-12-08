//! Step 4 of pixel art: the shapes of the grid, written as SVG.
//!
//! The cells of one color are joined into polygons along the grid lines (4-connectivity: two
//! cells that touch only at a corner are two shapes), traced clockwise so that holes come out
//! reversed and the nonzero rule fills them right. Coordinates are those of the regular grid at
//! the size of the source image.
//!
//! **Rounding** (0..=1) turns right angles into quarter ellipses of radii `r · cell / 2` (one per
//! axis): at 1, an isolated cell is a circle (an ellipse for non-square cells) and a 2 × 1 group a
//! stadium. Whether a corner is rounded is decided at its grid vertex, from the four cells around
//! it: only where one cell differs from the three others, which are of one color. There the odd
//! cell has a convex corner and the three others a concave one: the convex corner is cut by the
//! arc and the concave one filled by the same arc, so the two shapes share their boundary and no
//! gap nor overlap appears. Everywhere else the corner stays square: where two cells of one color
//! touch diagonally (each keeps its corner: they meet at a point, as on the grid) and where three
//! or four colors meet. Diagonals are never reshaped: this is not a depixelization.

use std::fmt::Write;

use super::{PixelArt, TRANSPARENT};
use crate::Stacking;

/// Format a coordinate with at most 3 decimals.
fn num(out: &mut String, v: f64) {
    let r = (v * 1000.0).round() / 1000.0;
    let r = if r == 0.0 { 0.0 } else { r };
    let _ = write!(out, "{r}");
}

/// A vertex of the grid (column and row of the boundary).
type Vertex = (i64, i64);

/// The label of cell (`i`, `j`), the edges replicated beyond the grid (so the frame of the image
/// is neither a corner nor rounded).
fn label(p: &PixelArt, i: i64, j: i64) -> u16 {
    let i = i.clamp(0, p.columns as i64 - 1) as usize;
    let j = j.clamp(0, p.rows as i64 - 1) as usize;
    p.labels[j * p.columns + i]
}

/// Whether the corner at vertex `v` is rounded: one of the four cells around it differs from the
/// three others, which share a color.
fn rounded_at(p: &PixelArt, v: Vertex) -> bool {
    let q = [label(p, v.0 - 1, v.1 - 1), label(p, v.0, v.1 - 1), label(p, v.0, v.1), label(p, v.0 - 1, v.1)];
    (0..4).any(|odd| {
        let others: Vec<u16> = (0..4).filter(|&k| k != odd).map(|k| q[k]).collect();
        others.iter().all(|&o| o == others[0]) && q[odd] != others[0]
    })
}

/// The clockwise boundary loops of the cells labeled `l`: corner vertices only.
fn loops(p: &PixelArt, l: u16) -> Vec<Vec<Vertex>> {
    let (w, h) = (p.columns as i64, p.rows as i64);
    let inside = |i: i64, j: i64| i >= 0 && j >= 0 && i < w && j < h && p.labels[(j * w + i) as usize] == l;
    // Directed edges, interior on the right (screen coordinates, y down): from vertex to vertex.
    let mut out: std::collections::BTreeMap<Vertex, Vec<Vertex>> = std::collections::BTreeMap::new();
    for j in 0..h {
        for i in 0..w {
            if !inside(i, j) {
                continue;
            }
            if !inside(i, j - 1) {
                out.entry((i, j)).or_default().push((i + 1, j));
            }
            if !inside(i + 1, j) {
                out.entry((i + 1, j)).or_default().push((i + 1, j + 1));
            }
            if !inside(i, j + 1) {
                out.entry((i + 1, j + 1)).or_default().push((i, j + 1));
            }
            if !inside(i - 1, j) {
                out.entry((i, j + 1)).or_default().push((i, j));
            }
        }
    }
    let mut result = Vec::new();
    while let Some((&start, _)) = out.iter().find(|(_, v)| !v.is_empty()) {
        let mut path = vec![start];
        let mut at = start;
        let mut dir = (0i64, 0i64);
        loop {
            let nexts = out.get_mut(&at).expect("an edge leaves every vertex reached");
            // At a vertex where the shape touches itself diagonally, turn right (toward the
            // interior): the cells that only touch at a corner stay separate (4-connectivity).
            let pick = if nexts.len() > 1 && dir != (0, 0) {
                let right = (-dir.1, dir.0);
                nexts.iter().position(|n| (n.0 - at.0, n.1 - at.1) == right).unwrap_or(0)
            } else {
                0
            };
            let next = nexts.remove(pick);
            dir = (next.0 - at.0, next.1 - at.1);
            at = next;
            if at == start {
                break;
            }
            path.push(at);
        }
        // Keep the corners only.
        let n = path.len();
        let corners: Vec<Vertex> = (0..n)
            .filter(|&k| {
                let (a, b, c) = (path[(k + n - 1) % n], path[k], path[(k + 1) % n]);
                (b.0 - a.0, b.1 - a.1) != (c.0 - b.0, c.1 - b.1)
            })
            .map(|k| path[k])
            .collect();
        result.push(corners);
    }
    result
}

/// The SVG of pixel art `p` at the size `width` × `height` of the source, with corners rounded
/// by `rounding` (0..=1). Stacked: the most frequent color is drawn first as the whole frame
/// (when no cell is transparent), the others over it; cut-out: every color exactly.
pub fn svg(p: &PixelArt, width: u32, height: u32, rounding: f32, stacking: Stacking) -> String {
    let spec = p.fit.spec;
    let (cw, ch) = (f64::from(spec.cell_width), f64::from(spec.cell_height));
    let x_of = |i: i64| f64::from(spec.offset_x) + (i + i64::from(p.fit.first_column)) as f64 * cw;
    let y_of = |j: i64| f64::from(spec.offset_y) + (j + i64::from(p.fit.first_row)) as f64 * ch;
    let (rx, ry) = (0.5 * f64::from(rounding) * cw, 0.5 * f64::from(rounding) * ch);
    let mut svg = String::new();
    let _ = write!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}"{}>"#,
        if rounding > 0.0 { "" } else { r#" shape-rendering="crispEdges""# }
    );
    svg.push('\n');
    let mut area = vec![0u32; p.colors.len()];
    for &l in &p.labels {
        if l != TRANSPARENT {
            area[l as usize] += 1;
        }
    }
    let mut order: Vec<usize> = (0..p.colors.len()).filter(|&c| area[c] > 0).collect();
    order.sort_by(|&a, &b| area[b].cmp(&area[a]).then(a.cmp(&b)));
    let frame = stacking == Stacking::Stacked && !p.labels.contains(&TRANSPARENT);
    for (k, &c) in order.iter().enumerate() {
        let mut d = String::new();
        if k == 0 && frame {
            let (x0, y0, x1, y1) = (x_of(0), y_of(0), x_of(p.columns as i64), y_of(p.rows as i64));
            d.push('M');
            num(&mut d, x0);
            d.push(' ');
            num(&mut d, y0);
            d.push('H');
            num(&mut d, x1);
            d.push('V');
            num(&mut d, y1);
            d.push('H');
            num(&mut d, x0);
            d.push('Z');
        } else {
            for corners in loops(p, c as u16) {
                write_loop(&mut d, p, &corners, &x_of, &y_of, rx, ry);
            }
        }
        let [r, g, b, a] = p.colors[c];
        let opacity =
            if a < 255 { format!(r#" fill-opacity="{:.3}""#, f64::from(a) / 255.0) } else { String::new() };
        let _ = writeln!(svg, r##"<path fill="#{r:02x}{g:02x}{b:02x}"{opacity} d="{d}"/>"##);
    }
    svg.push_str("</svg>\n");
    svg
}

/// Where a corner's arc starts and ends (both the corner when it stays square), and its sweep.
type Turn = ((f64, f64), (f64, f64), Option<u8>);

/// One loop of corner vertices, rounded where [`rounded_at`] says so.
fn write_loop(
    d: &mut String,
    p: &PixelArt,
    corners: &[Vertex],
    x_of: &dyn Fn(i64) -> f64,
    y_of: &dyn Fn(i64) -> f64,
    rx: f64,
    ry: f64,
) {
    let n = corners.len();
    let round = rx > 0.0 && ry > 0.0;
    // Per corner: the point where its arc starts and ends (or the corner itself), and the
    // sweep of the arc (1: a right turn, convex on a clockwise loop).
    let pts: Vec<Turn> = (0..n)
        .map(|k| {
            let (a, v, b) = (corners[(k + n - 1) % n], corners[k], corners[(k + 1) % n]);
            let at = (x_of(v.0), y_of(v.1));
            if !round || !rounded_at(p, v) {
                return (at, at, None);
            }
            let din = ((v.0 - a.0).signum(), (v.1 - a.1).signum());
            let dout = ((b.0 - v.0).signum(), (b.1 - v.1).signum());
            let start = (at.0 - din.0 as f64 * rx, at.1 - din.1 as f64 * ry);
            let end = (at.0 + dout.0 as f64 * rx, at.1 + dout.1 as f64 * ry);
            let cross = din.0 * dout.1 - din.1 * dout.0;
            (start, end, Some(u8::from(cross > 0)))
        })
        .collect();
    let point = |d: &mut String, q: (f64, f64)| {
        num(d, q.0);
        d.push(' ');
        num(d, q.1);
    };
    let line = |d: &mut String, from: (f64, f64), to: (f64, f64)| {
        if (from.0 - to.0).abs() < 1e-9 && (from.1 - to.1).abs() < 1e-9 {
            return;
        }
        if (from.1 - to.1).abs() < 1e-9 {
            d.push('H');
            num(d, to.0);
        } else if (from.0 - to.0).abs() < 1e-9 {
            d.push('V');
            num(d, to.1);
        } else {
            d.push('L');
            point(d, to);
        }
    };
    d.push('M');
    point(d, pts[0].1);
    let mut at = pts[0].1;
    for k in 1..=n {
        let (start, end, sweep) = pts[k % n];
        // The last side is drawn by the closing Z when it ends where the loop began.
        if k == n && sweep.is_none() {
            break;
        }
        line(d, at, start);
        if let Some(s) = sweep {
            d.push('A');
            num(d, rx);
            d.push(' ');
            num(d, ry);
            let _ = write!(d, " 0 0 {s} ");
            point(d, end);
        }
        at = end;
    }
    d.push('Z');
}
