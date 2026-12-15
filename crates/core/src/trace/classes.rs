//! The tracing by relevance class (docs/ALGORITHM.md §9.5, research 13 §6): each real-edge
//! sub-piece of a boundary gets the relevance of the edge chains it follows, and that decides how
//! much precision it is worth. Nothing is deleted: the relevance ranks, the tracing spends.
//!
//! - **kept** (R ≥ the minimum): traced as before;
//! - **simplified** (R between the detail limit and the minimum): a boundary with no kept piece
//!   is traced with its tolerance and perception scale loosened, without raster guides, its
//!   corners only at the sharper turns (whole shapes, repeats and symmetries stay: they save
//!   nodes);
//! - **detail** (R under the detail limit): traced like a posterization edge (Béziers only), and
//!   a small region bounded by detail alone may merge with its most similar neighbor.
//!
//! The guard of the graphics (research 13 §5.4) keeps a long or strongly contrasted chain out of
//! the detail class, and an image with few chains (a drawing) has no detail class at all.

use crate::assoc::NONE;
use crate::fit::Prepared;
use crate::relevance::cues::Cues;

/// The relevance of every edge chain of an image, and what the guard says of it.
#[derive(Debug, Clone, Default)]
pub struct Relevance {
    /// Per chain: its relevance (0..=1) and whether the guard keeps it out of the detail class.
    pub score: Vec<f32>,
    pub guarded: Vec<bool>,
    /// Too few chains for a detail class (a drawing, not a photograph).
    pub sparse: bool,
}

impl Relevance {
    /// The scores of the chains of `cues` (research 13 §5.2).
    pub fn of(cues: &Cues) -> Self {
        let (score, guarded) = (0..cues.chains.len())
            .map(|k| {
                let (_, r, g) =
                    crate::relevance::measured_score(&crate::relevance::chain_measured(cues, k), &cues.image);
                (r, g)
            })
            .unzip();
        Relevance { score, guarded, sparse: crate::relevance::sparse(&cues.image) }
    }

    /// Bytes held.
    pub fn bytes(&self) -> usize {
        self.score.len() * 5
    }
}

/// The class of a real-edge sub-piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Kept,
    Simplified,
    Detail,
}

/// The limits of the classes and what the tracing does with them, resolved from the options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClassSettings {
    /// The minimum relevance of a kept piece.
    pub min: f64,
    /// Under this relevance a piece is detail (a share of `min` resolved).
    pub detail: f64,
    /// Factor on the tolerance and the perception scale of a boundary with no kept piece.
    pub loosen: f64,
    /// Area factor of the merge of the small regions bounded by detail alone (0: no merge).
    pub merge: f64,
}

/// What the tracing by class reads: the chains' relevance, the chain of each edge point, the
/// settings.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub relevance: &'a Relevance,
    pub chain_of: &'a [u32],
    pub settings: ClassSettings,
}

/// \[taste] A simplified boundary keeps its corners only where they turn this many times the
/// Smoothness angle (research 13 §6 point 2).
pub const CORNER_TURN_FACTOR: f64 = 1.5;

/// The class of each point of `run` that lies on a real-edge sub-piece with edge points matched
/// (`None` on a posterization edge, or a sub-piece with no matched point: the frame, a stretch
/// absorbed next to a junction). The class is that of the length-weighted mean relevance of the
/// chains of the sub-piece's matched points; the guard counts when it covers half of them.
pub fn point_classes(
    run: &Prepared,
    chain_of: &[u32],
    rel: &Relevance,
    s: &ClassSettings,
) -> Vec<Option<Class>> {
    let n = run.pts().len();
    let mut out = vec![None; n];
    if n == 0 || run.matched.len() != n {
        return out;
    }
    let on_edge: Vec<bool> = (0..n).map(|i| !run.is_poster(i)).collect();
    // On a loop, start at a posterization point so that no sub-piece is cut in two.
    let start = if run.closed { on_edge.iter().position(|&r| !r).unwrap_or(0) } else { 0 };
    let mut k = 0;
    while k < n {
        let i0 = (start + k) % n;
        if !on_edge[i0] {
            k += 1;
            continue;
        }
        let mut end = k;
        while end < n && on_edge[(start + end) % n] {
            end += 1;
        }
        let (mut sum, mut count, mut guarded) = (0.0f64, 0usize, 0usize);
        for j in k..end {
            let q = run.matched[(start + j) % n];
            if q == NONE {
                continue;
            }
            let Some(&c) = chain_of.get(q as usize) else { continue };
            let (Some(&r), Some(&g)) = (rel.score.get(c as usize), rel.guarded.get(c as usize)) else {
                continue;
            };
            sum += f64::from(r);
            count += 1;
            guarded += usize::from(g);
        }
        if count > 0 {
            let r = sum / count as f64;
            let class = if r >= s.min {
                Class::Kept
            } else if r >= s.detail || rel.sparse || 2 * guarded >= count {
                Class::Simplified
            } else {
                Class::Detail
            };
            for j in k..end {
                out[(start + j) % n] = Some(class);
            }
        }
        k = end;
    }
    out
}

/// What [`apply`] made of a run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Boundary points by class: kept, simplified, detail.
    pub points: [u64; 3],
}

/// Give `run` the treatment of its classes: the detail points become posterization points, and a
/// boundary with no kept piece but some of a lower class becomes loose. Returns the points of each
/// class.
pub fn apply(run: &mut Prepared, classes: &[Option<Class>]) -> Counts {
    let mut counts = Counts::default();
    for c in classes.iter().flatten() {
        counts.points[*c as usize] += 1;
    }
    let n = run.pts().len();
    if counts.points[2] > 0 {
        let mut poster: Vec<bool> = (0..n).map(|i| run.is_poster(i)).collect();
        for (p, c) in poster.iter_mut().zip(classes) {
            if *c == Some(Class::Detail) {
                *p = true;
            }
        }
        // Whole-shape geometry needs a boundary that is mostly a real edge (§9.3).
        let real = poster.iter().filter(|&&p| !p).count();
        run.soft = run.soft || 2 * real < n;
        run.poster = poster.into();
    }
    run.loose = counts.points[0] == 0 && counts.points[1] + counts.points[2] > 0;
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fit::{P, prepare};

    /// A straight open run of `n` crack edges along y = 0.5, each matched to edge point i.
    fn run(n: usize) -> Prepared {
        let vertices: Vec<(i64, i64)> = (0..=n as i64).map(|x| (x, 0)).collect();
        let mids: Vec<P> = (0..n).map(|i| P::new(i as f64 + 0.5, 0.0)).collect();
        let mut r = prepare(&vertices, &mids, (P::new(0.0, 0.0), P::new(n as f64, 0.0)), false);
        let mut matched = vec![NONE];
        matched.extend(0..n as u32);
        matched.push(NONE);
        r.matched = matched.into();
        r
    }

    fn settings() -> ClassSettings {
        ClassSettings { min: 0.35, detail: 0.175, loosen: 2.0, merge: 4.0 }
    }

    #[test]
    fn a_piece_takes_the_class_of_its_chains() {
        // Points 0..10 on chain 0 (relevant), 10..20 on chain 1 (texture).
        let chain_of: Vec<u32> = (0..20).map(|i| u32::from(i >= 10)).collect();
        let rel = Relevance { score: vec![0.8, 0.1], guarded: vec![false, false], sparse: false };
        let mut r = run(20);
        let classes = point_classes(&r, &chain_of, &rel, &settings());
        // One sub-piece (all real): the mean is 0.45, kept.
        assert!(classes[1..21].iter().all(|c| *c == Some(Class::Kept)), "{classes:?}");
        // On texture alone it is detail, and the run becomes a loose posterization edge.
        let chain_of = vec![1u32; 20];
        let classes = point_classes(&r, &chain_of, &rel, &settings());
        assert!(classes[1..21].iter().all(|c| *c == Some(Class::Detail)), "{classes:?}");
        let counts = apply(&mut r, &classes);
        assert_eq!(counts.points, [0, 0, 22]); // the end junctions included
        assert!(r.loose && r.soft);
        assert!((1..21).all(|i| r.is_poster(i)));
    }

    #[test]
    fn the_guard_and_a_sparse_image_have_no_detail_class() {
        let chain_of = vec![0u32; 20];
        let guarded = Relevance { score: vec![0.1], guarded: vec![true], sparse: false };
        let sparse = Relevance { score: vec![0.1], guarded: vec![false], sparse: true };
        for rel in [guarded, sparse] {
            let mut r = run(20);
            let classes = point_classes(&r, &chain_of, &rel, &settings());
            assert!(classes[1..21].iter().all(|c| *c == Some(Class::Simplified)), "{classes:?}");
            apply(&mut r, &classes);
            assert!(r.loose && !r.soft);
        }
    }

    #[test]
    fn a_kept_piece_keeps_its_boundary_precise() {
        let chain_of: Vec<u32> = (0..40).map(|i| u32::from(i >= 20)).collect();
        let rel = Relevance { score: vec![0.9, 0.05], guarded: vec![false, false], sparse: false };
        let mut r = run(40);
        // A posterization stretch between the two chains splits the run into two sub-pieces.
        let mut poster = vec![false; 42];
        poster[21] = true;
        r.poster = poster.into();
        let classes = point_classes(&r, &chain_of, &rel, &settings());
        assert_eq!(classes[5], Some(Class::Kept));
        assert_eq!(classes[21], None);
        assert_eq!(classes[30], Some(Class::Detail));
        apply(&mut r, &classes);
        assert!(!r.loose && !r.soft);
        assert!(r.is_poster(30) && !r.is_poster(5));
    }
}
