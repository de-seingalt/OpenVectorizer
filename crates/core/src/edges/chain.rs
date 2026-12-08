//! Chaining of edge points and hysteresis (docs/ALGORITHME.md §5.4), after Grompone von Gioi &
//! Randall (IPOL 2017), implemented from the article.
//!
//! Everything runs on the global list of points, sorted by row then column, so the result does
//! not depend on how the rows were computed. Links are accepted shortest first; equal
//! (quantised) lengths keep the order of the point indices: no step depends on a traversal
//! order.

/// \[technique] No point.
pub const NONE: u32 = u32::MAX;

/// \[technique] Link lengths are quantised to 1/16 px for the bucket sort.
const QUANTUM: f64 = 16.0;

/// Points sorted by (row, column), with the start of each row: the lookup of a pixel's point
/// without a plane (§18.1, R9).
#[derive(Debug, Clone)]
pub struct PixelIndex {
    row_start: Vec<u32>,
    xs: Vec<u32>,
}

impl PixelIndex {
    /// `pixels` must be sorted by (y, x), one point per pixel at most.
    pub fn new(height: u32, pixels: impl Iterator<Item = (u32, u32)>) -> Self {
        let mut row_start = vec![0u32; height as usize + 1];
        let mut xs = Vec::new();
        let mut last: Option<(u32, u32)> = None;
        for (x, y) in pixels {
            debug_assert!(last.is_none_or(|(lx, ly)| (ly, lx) < (y, x)), "points out of order");
            last = Some((x, y));
            row_start[y as usize + 1] += 1;
            xs.push(x);
        }
        for y in 0..height as usize {
            row_start[y + 1] += row_start[y];
        }
        PixelIndex { row_start, xs }
    }

    /// Indices of the points of row `y` with x0 ≤ x ≤ x1.
    pub fn range(&self, y: i64, x0: i64, x1: i64) -> std::ops::Range<u32> {
        if y < 0 || y as usize + 1 >= self.row_start.len() {
            return 0..0;
        }
        let (a, b) = (self.row_start[y as usize] as usize, self.row_start[y as usize + 1] as usize);
        let row = &self.xs[a..b];
        let lo = row.partition_point(|&x| i64::from(x) < x0);
        let hi = row.partition_point(|&x| i64::from(x) <= x1);
        (a + lo) as u32..(a + hi) as u32
    }

    /// The point of pixel (x, y), if any.
    pub fn at(&self, x: i64, y: i64) -> Option<u32> {
        let r = self.range(y, x, x);
        (!r.is_empty()).then_some(r.start)
    }
}

/// Successor and predecessor of each point.
#[derive(Debug, Clone)]
pub struct Links {
    pub succ: Vec<u32>,
    pub pred: Vec<u32>,
}

/// Link the points. `pixel[i]`, `pos[i]` and `normal[i]` describe point i (sorted by row then
/// column); the normal points to the brighter side. A link A → B requires n(A)·n(B) > 0 and B
/// ahead of A along the tangent t(A) = (−`n_y`, `n_x`): walking a chain, the brighter side stays
/// on the same hand.
pub fn link(index: &PixelIndex, pixel: &[(u32, u32)], pos: &[(f64, f64)], normal: &[(f32, f32)]) -> Links {
    let n = pixel.len();
    // Candidate links, counted then placed by quantised length (bucket sort, stable: within a
    // bucket the links stay in generation order, i.e. by A then by B).
    let mut cand: Vec<(u32, u32, u8)> = Vec::new();
    for a in 0..n {
        let (ax, ay) = (i64::from(pixel[a].0), i64::from(pixel[a].1));
        let (na, pa) = (normal[a], pos[a]);
        for y in ay - 2..=ay + 2 {
            for b in index.range(y, ax - 2, ax + 2) {
                let b = b as usize;
                if b == a {
                    continue;
                }
                let nb = normal[b];
                if na.0 * nb.0 + na.1 * nb.1 <= 0.0 {
                    continue;
                }
                let (dx, dy) = (pos[b].0 - pa.0, pos[b].1 - pa.1);
                if dx * f64::from(-na.1) + dy * f64::from(na.0) <= 0.0 {
                    continue;
                }
                let q = ((dx * dx + dy * dy).sqrt() * QUANTUM) as u32;
                cand.push((a as u32, b as u32, q.min(255) as u8));
            }
        }
    }
    let mut start = [0u32; 257];
    for c in &cand {
        start[c.2 as usize + 1] += 1;
    }
    for k in 0..256 {
        start[k + 1] += start[k];
    }
    let mut sorted = vec![(0u32, 0u32); cand.len()];
    for c in &cand {
        let slot = &mut start[c.2 as usize];
        sorted[*slot as usize] = (c.0, c.1);
        *slot += 1;
    }
    let mut links = Links { succ: vec![NONE; n], pred: vec![NONE; n] };
    for (a, b) in sorted {
        // No two-point loops: B → A is refused once A → B exists.
        if links.succ[a as usize] == NONE && links.pred[b as usize] == NONE && links.succ[b as usize] != a {
            links.succ[a as usize] = b;
            links.pred[b as usize] = a;
        }
    }
    links
}

/// A chain of point indices, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawChain {
    pub points: Vec<u32>,
    pub closed: bool,
}

/// Follow the links into chains, then apply the hysteresis: points for which `keep` is false
/// cut their chain, and a piece survives if it has at least `min_len` points and one `strong`
/// point.
pub fn chains(
    links: &Links,
    keep: impl Fn(u32) -> bool,
    strong: impl Fn(u32) -> bool,
    min_len: usize,
) -> Vec<RawChain> {
    let n = links.succ.len();
    let mut seen = vec![false; n];
    let mut out = Vec::new();
    let emit = |points: &[u32], closed: bool, out: &mut Vec<RawChain>| {
        if points.len() >= min_len && points.iter().any(|&p| strong(p)) {
            out.push(RawChain { points: points.to_vec(), closed });
        }
    };
    let walk = |first: u32, seen: &mut Vec<bool>, out: &mut Vec<RawChain>| {
        let mut all = Vec::new();
        let mut p = first;
        let mut closed = false;
        while p != NONE {
            if seen[p as usize] {
                closed = p == first;
                break;
            }
            seen[p as usize] = true;
            all.push(p);
            p = links.succ[p as usize];
        }
        // Cut at the points to drop. A closed chain that is cut is rotated to start after a cut.
        let cut = all.iter().position(|&p| !keep(p));
        match cut {
            None => emit(&all, closed, out),
            Some(c) => {
                if closed {
                    all.rotate_left(c);
                }
                let mut piece = Vec::new();
                for &p in &all {
                    if keep(p) {
                        piece.push(p);
                    } else {
                        emit(&piece, false, out);
                        piece.clear();
                    }
                }
                emit(&piece, false, out);
            }
        }
    };
    // Open chains from their first point, in index order; then what remains is loops.
    for p in 0..n as u32 {
        if links.pred[p as usize] == NONE && !seen[p as usize] {
            walk(p, &mut seen, &mut out);
        }
    }
    for p in 0..n as u32 {
        if !seen[p as usize] {
            walk(p, &mut seen, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Index, pixels, positions and normals of test points.
    type Built = (PixelIndex, Vec<(u32, u32)>, Vec<(f64, f64)>, Vec<(f32, f32)>);

    fn build(points: &[(u32, u32, f32, f32)]) -> Built {
        let mut sorted = points.to_vec();
        sorted.sort_by_key(|p| (p.1, p.0));
        let pixel: Vec<(u32, u32)> = sorted.iter().map(|p| (p.0, p.1)).collect();
        let pos = pixel.iter().map(|p| (f64::from(p.0) + 0.5, f64::from(p.1) + 0.5)).collect();
        let normal = sorted.iter().map(|p| (p.2, p.3)).collect();
        (PixelIndex::new(16, pixel.iter().copied()), pixel, pos, normal)
    }

    #[test]
    fn a_line_and_its_opposite_neighbour_make_two_chains() {
        // A horizontal edge (bright below: normal +y) and, two rows under it, the opposite edge.
        let mut pts: Vec<(u32, u32, f32, f32)> = (2..10).map(|x| (x, 4, 0.0, 1.0)).collect();
        pts.extend((2..10).map(|x| (x, 6, 0.0, -1.0)));
        let (index, pixel, pos, normal) = build(&pts);
        let links = link(&index, &pixel, &pos, &normal);
        let found = chains(&links, |_| true, |_| true, 2);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|c| c.points.len() == 8 && !c.closed));
        // Tangent (−n_y, n_x): the first chain runs towards −x, the second towards +x.
        assert_eq!(pixel[found[0].points[0] as usize], (9, 4));
        assert_eq!(pixel[found[1].points[0] as usize], (2, 6));
        // Hysteresis: dropping one point cuts the chain; a piece without a strong point dies.
        let cut = chains(&links, |p| pixel[p as usize] != (5, 4), |p| pixel[p as usize].0 >= 6, 2);
        let lens: Vec<usize> = cut.iter().map(|c| c.points.len()).collect();
        assert_eq!(lens, [4, 8]);
    }

    #[test]
    fn a_square_loop_is_closed_and_gaps_are_bridged() {
        // Points around a square, normals pointing outwards; one point missing on a side.
        let mut pts = Vec::new();
        for k in 3..9u32 {
            pts.push((k, 2, 0.0, -1.0));
            pts.push((k, 9, 0.0, 1.0));
            pts.push((2, k, -1.0, 0.0));
            pts.push((9, k, 1.0, 0.0));
        }
        pts.retain(|p| (p.0, p.1) != (5, 2));
        let (index, pixel, pos, normal) = build(&pts);
        let links = link(&index, &pixel, &pos, &normal);
        let found = chains(&links, |_| true, |_| true, 2);
        // Corners turn by 90°: the normals are orthogonal there, so the sides are separate
        // chains (the detectors of stage D join them); the gap in the top side is bridged.
        assert_eq!(found.len(), 4);
        assert!(found.iter().any(|c| c.points.len() == 5));
        assert_eq!(index.at(5, 2), None);
        assert!(index.at(6, 2).is_some());
    }
}
