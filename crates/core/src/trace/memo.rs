//! Memo of the span costs between two tracings of one session (docs/ALGORITHM.md §18.1 R7): the
//! exact cost of a model over a span of a boundary depends on its points, their variances, the
//! perception scale and the end tangents, but neither on Geometry (λ only weighs the penalties) nor
//! on Smoothness. A change of those settings, or an edit of a corner or a guide elsewhere, traces
//! again with the costs already known.
//!
//! A span is identified by a hash of everything its costs depend on (FNV-1a over the bits, so the
//! same on every platform), and its length. The memo keeps two generations: what the last tracing
//! used, and what this one uses; the rest is dropped after each tracing. Both together stay within
//! [`MEMO_BUDGET`] bytes (docs/research/09-memory.md): past it, the last tracing's spans are
//! dropped first, in the order of their keys, then the new ones are no longer kept. The memo only
//! caches exact costs, so what it drops is computed again, to the same bits.

use std::collections::BTreeMap;

use super::segment::Model;

/// Exact cost (without penalties) of a model over the nodes `(from, to)` of a span, its model (the
/// parameters of a robust refit) and whether a robust refit is due.
pub(crate) type Entry = (f64, Model, bool);

/// The known costs of one span: by (first node, last node, kind of model); the Bézier costs, the
/// most numerous, without a model.
#[derive(Debug, Clone, Default)]
pub(crate) struct SpanCosts {
    pub entries: BTreeMap<(u32, u32, u8), Entry>,
    pub bezier: BTreeMap<(u32, u32), f64>,
}

/// \[budget] Bytes of the memo of a session (both generations); see the module.
pub const MEMO_BUDGET: usize = 64 << 20;

/// \[technique] Items of a leaf node of the standard B-tree map (its `CAPACITY`), and the share of
/// it filled on average after splits.
const NODE_ITEMS: usize = 11;
const NODE_FILL: f64 = 0.5;

/// Estimated heap bytes of a B-tree map of `len` items of `item` bytes: whole nodes, partly
/// filled; a map of one item takes a whole node.
fn map_bytes(len: usize, item: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let per_node = (NODE_ITEMS as f64 * NODE_FILL) as usize;
    len.div_ceil(per_node) * (NODE_ITEMS * item + 2 * std::mem::size_of::<usize>())
}

impl SpanCosts {
    /// Estimated heap bytes of the costs of a span kept in the memo, with its slot in the memo.
    fn bytes(&self) -> usize {
        use std::mem::size_of;
        size_of::<((u64, u32), SpanCosts)>() * NODE_ITEMS / (NODE_ITEMS as f64 * NODE_FILL) as usize
            + map_bytes(self.entries.len(), size_of::<((u32, u32, u8), Entry)>())
            + map_bytes(self.bezier.len(), size_of::<((u32, u32), f64)>())
    }
}

/// \[technique] Kinds of model in the memo (a robust refit has its own).
pub(crate) const KIND_LINE: u8 = 0;
pub(crate) const KIND_ARC: u8 = 1;
pub(crate) const KIND_ELLIPSE: u8 = 2;
pub(crate) const KIND_BEZIER: u8 = 3;
pub(crate) const KIND_ROBUST: u8 = 8;

/// The memo of a session.
#[derive(Debug)]
pub struct Memo {
    old: BTreeMap<(u64, u32), SpanCosts>,
    new: BTreeMap<(u64, u32), SpanCosts>,
    /// Estimated bytes of `old` and of `new`, and their bound.
    bytes: (usize, usize),
    budget: usize,
    /// Costs found in the memo and computed, over the session.
    pub hits: u64,
    pub misses: u64,
}

impl Default for Memo {
    fn default() -> Self {
        Memo::with_budget(MEMO_BUDGET)
    }
}

impl Memo {
    /// An empty memo kept within `budget` bytes.
    pub fn with_budget(budget: usize) -> Self {
        Memo { old: BTreeMap::new(), new: BTreeMap::new(), bytes: (0, 0), budget, hits: 0, misses: 0 }
    }

    /// The known costs of span `key` (empty if none).
    pub(crate) fn take(&mut self, key: (u64, u32)) -> SpanCosts {
        if let Some(c) = self.new.remove(&key) {
            self.bytes.1 -= c.bytes();
            return c;
        }
        if let Some(c) = self.old.remove(&key) {
            self.bytes.0 -= c.bytes();
            return c;
        }
        SpanCosts::default()
    }

    /// Keep the costs of span `key` for the next tracing, within the budget: the last tracing's
    /// spans are dropped first (smallest key first); if that is not enough, `costs` is dropped.
    pub(crate) fn put(&mut self, key: (u64, u32), costs: SpanCosts) {
        let b = costs.bytes();
        while self.bytes.0 + self.bytes.1 + b > self.budget {
            let Some((_, c)) = self.old.pop_first() else { return };
            self.bytes.0 -= c.bytes();
        }
        if let Some(c) = self.new.insert(key, costs) {
            self.bytes.1 -= c.bytes();
        }
        self.bytes.1 += b;
    }

    /// End of a tracing: what it used becomes the memo of the next one.
    pub fn rotate(&mut self) {
        self.old = std::mem::take(&mut self.new);
        self.bytes = (self.bytes.1, 0);
    }

    /// Estimated bytes kept.
    pub fn bytes(&self) -> usize {
        self.bytes.0 + self.bytes.1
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
    fn the_memo_stays_within_its_budget() {
        let span = |n: u32| {
            let mut c = SpanCosts::default();
            for k in 0..n {
                c.bezier.insert((k, k + 1), f64::from(k));
            }
            c
        };
        let one = span(10).bytes();
        let mut memo = Memo::with_budget(3 * one);
        for k in 0..3 {
            memo.put((k, 1), span(10));
        }
        memo.rotate();
        // The new tracing's spans push out the last one's, smallest key first.
        memo.put((9, 1), span(10));
        assert_eq!(memo.bytes(), 3 * one);
        assert!(memo.take((0, 1)).bezier.is_empty());
        assert_eq!(memo.take((1, 1)).bezier.len(), 10);
        // Taken out, then too large to keep with the others: dropped.
        memo.put((10, 1), span(10));
        memo.put((11, 1), span(10));
        memo.put((12, 1), span(10));
        assert_eq!(memo.bytes(), 3 * one);
        assert!(memo.take((12, 1)).bezier.is_empty());
    }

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
        assert_eq!(memo.bytes(), 0);
        let (mut a, mut b) = (Fnv::new(), Fnv::new());
        a.f64(1.0);
        b.f64(1.0 + f64::EPSILON);
        assert_ne!(a.finish(), b.finish());
    }
}
