//! Memo of the span costs between two tracings of one session (docs/ALGORITHME.md §18.1 R7): the
//! exact cost of a model over a span of a boundary depends on its points, their variances, the
//! perception scale and the end tangents, but neither on Geometry (λ only weighs the penalties) nor
//! on Smoothness. A change of those settings, or an edit of a corner or a guide elsewhere, traces
//! again with the costs already known.
//!
//! A span is identified by a hash of everything its costs depend on (FNV-1a over the bits, so the
//! same on every platform), and its length. The memo keeps two generations: what the last tracing
//! used, and what this one uses; the rest is dropped after each tracing (bounded memory).

use std::collections::BTreeMap;

use super::segment::Model;

/// Exact cost (without penalties) of a model over the nodes `(from, to)` of a span, its model (the
/// parameters of a robust refit) and whether a robust refit is due.
pub(crate) type Entry = (f64, Model, bool);

/// The known costs of one span: by (first node, last node, kind of model).
#[derive(Debug, Clone, Default)]
pub(crate) struct SpanCosts {
    pub entries: BTreeMap<(u32, u32, u8), Entry>,
}

/// \[technique] Kinds of model in the memo (a robust refit has its own).
pub(crate) const KIND_LINE: u8 = 0;
pub(crate) const KIND_ARC: u8 = 1;
pub(crate) const KIND_ELLIPSE: u8 = 2;
pub(crate) const KIND_BEZIER: u8 = 3;
pub(crate) const KIND_ROBUST: u8 = 8;

/// The memo of a session.
#[derive(Debug, Default)]
pub struct Memo {
    old: BTreeMap<(u64, u32), SpanCosts>,
    new: BTreeMap<(u64, u32), SpanCosts>,
    /// Costs found in the memo and computed, over the session.
    pub hits: u64,
    pub misses: u64,
}

impl Memo {
    /// The known costs of span `key` (empty if none).
    pub(crate) fn take(&mut self, key: (u64, u32)) -> SpanCosts {
        self.new.remove(&key).or_else(|| self.old.remove(&key)).unwrap_or_default()
    }

    /// Keep the costs of span `key` for the next tracing.
    pub(crate) fn put(&mut self, key: (u64, u32), costs: SpanCosts) {
        self.new.insert(key, costs);
    }

    /// End of a tracing: what it used becomes the memo of the next one.
    pub fn rotate(&mut self) {
        self.old = std::mem::take(&mut self.new);
    }
}

/// FNV-1a over 64-bit words.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fnv(u64);

impl Fnv {
    pub fn new() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    pub fn word(&mut self, w: u64) {
        for b in w.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn f64(&mut self, v: f64) {
        self.word(v.to_bits());
    }

    pub fn finish(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_memo_keeps_what_the_last_tracing_used() {
        let mut memo = Memo::default();
        let mut costs = SpanCosts::default();
        costs.entries.insert((0, 1, KIND_LINE), (1.0, Model::Bezier, false));
        memo.put((7, 3), costs);
        memo.rotate();
        let used = memo.take((7, 3));
        assert_eq!(used.entries.len(), 1);
        memo.put((7, 3), used);
        memo.rotate();
        // Not used by the next tracing: dropped.
        memo.rotate();
        assert!(memo.take((7, 3)).entries.is_empty());
        let (mut a, mut b) = (Fnv::new(), Fnv::new());
        a.f64(1.0);
        b.f64(1.0 + f64::EPSILON);
        assert_ne!(a.finish(), b.finish());
    }
}
