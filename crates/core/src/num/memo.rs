//! Memo of a function of an 8-bit RGB colour (docs/ALGORITHME.md §14.2, P7).
//!
//! An image has far fewer distinct colours than pixels: a flat logo a few hundred, a noisy
//! photograph rarely more than a few per cent of its pixels in a neighbourhood. The colour
//! conversions (three cube roots per pixel) are therefore computed once per colour and looked
//! up afterwards. The table is direct-mapped: a colour evicts the one in its slot. A hit
//! returns the value the function gave for that colour, so the result is the same bits as
//! calling the function for every pixel, whatever the order of the pixels.

/// \[technique] Slots of the table (a power of two).
const SLOTS: usize = 1 << 16;
/// \[technique] Key of an empty slot (no colour has bits above 24).
const EMPTY: u32 = u32::MAX;

/// Values of `f` for the recently seen colours.
#[derive(Debug)]
pub struct ColorMemo<T> {
    keys: Vec<u32>,
    values: Vec<T>,
}

impl<T: Copy + Default> Default for ColorMemo<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + Default> ColorMemo<T> {
    pub fn new() -> Self {
        ColorMemo { keys: vec![EMPTY; SLOTS], values: vec![T::default(); SLOTS] }
    }

    /// `f(rgb)`, computed only when `rgb` is not in the table.
    #[inline]
    pub fn get(&mut self, rgb: [u8; 3], f: impl FnOnce([u8; 3]) -> T) -> T {
        let key = (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2]);
        // Fibonacci hashing: neighbouring colours land in distant slots.
        let slot = (key.wrapping_mul(0x9E37_79B1) >> 16) as usize;
        if self.keys[slot] == key {
            return self.values[slot];
        }
        let v = f(rgb);
        self.keys[slot] = key;
        self.values[slot] = v;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_the_function_value_for_every_colour() {
        let f = |c: [u8; 3]| u32::from(c[0]) * 65_599 + u32::from(c[1]) * 257 + u32::from(c[2]) * 3 + 1;
        let mut memo = ColorMemo::new();
        let mut rng = super::super::rng::Pcg32::new(3, 5);
        for _ in 0..200_000 {
            let v = rng.next_u32();
            // Few distinct colours (hits) mixed with random ones (collisions).
            let c = if v.is_multiple_of(3) {
                [v as u8, (v >> 8) as u8, (v >> 16) as u8]
            } else {
                [(v % 7) as u8, 9, 200]
            };
            assert_eq!(memo.get(c, f), f(c));
        }
    }
}
