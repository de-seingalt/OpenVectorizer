//! The two-level noise of an image (docs/research/15-fine-detail.md §4): the noise of the luma
//! where the image is flat, away from its strong steps, and where it is clipped against black or
//! white. The noise model (§4.3 of docs/ALGORITHM.md) samples the flat, unclipped pixels: on a
//! flat-color drawing those are the antialiased pixels of its outlines (or an engraving's
//! hatching), which it reads as noise, while uniform noise on pure black and white is clipped
//! and reads as its floor. These two measurements read the noise where it is.

use crate::RgbaImage;

/// \[technique] A strong step: a luma difference between neighbors of at least this many codes.
pub const STEP_CODES: i32 = 40;
/// \[technique] The pixels within this many px of a strong step are left out of the far noise
/// (the dilation runs from −`NEAR` to `NEAR` + 1: a step lies between two pixels).
const NEAR: i64 = 2;
/// \[technique] A clipped tile has every luma value at most this many codes from 0 or 255.
pub const CLIPPED_CODES: i32 = 40;
/// \[technique] Side of the tiles of the clipped measurement (px).
const TILE: usize = 8;
/// \[numeric] At least this many far samples (and clipped tiles), else the level reads 0.
const MIN_FAR: usize = 64;
const MIN_TILES: usize = 4;
/// \[theory] Immerkær's mask N has Σ N² = 36; median(|r|) = 0.6745 · 6 · σ for Gaussian noise.
const MAD: f64 = 0.674_489_75 * 6.0;
/// \[technique] |Immerkær response| of the luma in codes is at most 16 × 255.
const RESPONSE_BINS: usize = 16 * 255 + 1;

/// The two levels of noise of an image, in 8-bit codes of luma.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TwoLevelNoise {
    /// The Immerkær MAD of the luma over the pixels more than 2 px from a strong step, whose 3 × 3
    /// neighborhood is not clipped: the noise of the flat areas.
    pub far: f64,
    /// The median standard deviation of the 8 × 8 tiles at a clipped level (every value within
    /// [`CLIPPED_CODES`] of 0 or 255) without a strong step: noise clipped against black or white.
    pub clip: f64,
}

impl TwoLevelNoise {
    /// The larger of the two: the noise the image has where it can be read.
    pub fn level(&self) -> f64 {
        self.far.max(self.clip)
    }

    /// Both levels measured on `img` (its color, whatever its opacity). Integer arithmetic and
    /// order statistics: deterministic.
    pub fn measure(img: &RgbaImage) -> TwoLevelNoise {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let y: Vec<i32> = img
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| (77 * i32::from(p[0]) + 150 * i32::from(p[1]) + 29 * i32::from(p[2])) >> 8)
            .collect();
        let mut step = vec![false; w * h];
        for yy in 0..h {
            for xx in 0..w {
                let i = yy * w + xx;
                step[i] = (xx + 1 < w && (y[i] - y[i + 1]).abs() >= STEP_CODES)
                    || (yy + 1 < h && (y[i] - y[i + w]).abs() >= STEP_CODES);
            }
        }
        let near = dilate(&step, w, h);
        let far = far_noise(&y, &near, w, h);
        let clip = clipped_noise(&y, &step, w, h);
        TwoLevelNoise { far, clip }
    }
}

/// The steps dilated by −[`NEAR`]..=[`NEAR`] + 1 on both axes (separable: rows, then columns).
fn dilate(step: &[bool], w: usize, h: usize) -> Vec<bool> {
    let spread = |src: &[bool], len: usize, at: &dyn Fn(usize) -> usize, out: &mut [bool]| {
        // A pixel j is marked when a step lies at j − NEAR − 1 ..= j + NEAR.
        for j in 0..len {
            let lo = j.saturating_sub(NEAR as usize + 1);
            let hi = (j + NEAR as usize).min(len - 1);
            out[at(j)] = (lo..=hi).any(|k| src[at(k)]);
        }
    };
    let mut rows = vec![false; w * h];
    for yy in 0..h {
        spread(step, w, &|x| yy * w + x, &mut rows);
    }
    let mut both = vec![false; w * h];
    for xx in 0..w {
        spread(&rows, h, &|r| r * w + xx, &mut both);
    }
    both
}

/// The Immerkær MAD (codes) of the interior pixels away from the steps whose 3 × 3 neighborhood
/// does not touch 0 or 255; 0 with fewer than [`MIN_FAR`] of them.
fn far_noise(y: &[i32], near: &[bool], w: usize, h: usize) -> f64 {
    /// \[theory] Immerkær's mask.
    const N: [[i32; 3]; 3] = [[1, -2, 1], [-2, 4, -2], [1, -2, 1]];
    let mut hist = vec![0u32; RESPONSE_BINS];
    let mut count = 0usize;
    for yy in 1..h.saturating_sub(1) {
        for xx in 1..w.saturating_sub(1) {
            if near[yy * w + xx] {
                continue;
            }
            let (mut clipped, mut r) = (false, 0i32);
            for (dy, row) in N.iter().enumerate() {
                for (dx, k) in row.iter().enumerate() {
                    let v = y[(yy + dy - 1) * w + xx + dx - 1];
                    clipped |= v <= 0 || v >= 255;
                    r += k * v;
                }
            }
            if !clipped {
                hist[r.unsigned_abs() as usize] += 1;
                count += 1;
            }
        }
    }
    if count < MIN_FAR {
        return 0.0;
    }
    // The element of rank count / 2 of the sorted responses.
    let rank = count / 2;
    let mut seen = 0usize;
    for (k, &n) in hist.iter().enumerate() {
        seen += n as usize;
        if seen > rank {
            return k as f64 / MAD;
        }
    }
    0.0
}

/// The median standard deviation (codes) of the clipped tiles without a step; 0 with fewer than
/// [`MIN_TILES`] of them.
fn clipped_noise(y: &[i32], step: &[bool], w: usize, h: usize) -> f64 {
    let mut tiles = Vec::new();
    for ty in 0..h / TILE {
        for tx in 0..w / TILE {
            let (mut lo, mut hi, mut s, mut s2, mut st) = (255, 0, 0.0f64, 0.0f64, false);
            for yy in ty * TILE..ty * TILE + TILE {
                for xx in tx * TILE..tx * TILE + TILE {
                    let v = y[yy * w + xx];
                    lo = lo.min(v);
                    hi = hi.max(v);
                    s += f64::from(v);
                    s2 += f64::from(v * v);
                    st |= step[yy * w + xx];
                }
            }
            if !st && (hi <= CLIPPED_CODES || lo >= 255 - CLIPPED_CODES) {
                let n = (TILE * TILE) as f64;
                let m = s / n;
                tiles.push((s2 / n - m * m).max(0.0).sqrt());
            }
        }
    }
    if tiles.len() < MIN_TILES {
        return 0.0;
    }
    tiles.sort_by(f64::total_cmp);
    tiles[tiles.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::rng::Pcg32;

    /// A flat logo: a light background with a dark disc whose rim is antialiased (exact coverage
    /// by 4 × 4 supersampling), plus `noise` (a function of the generator) on every channel.
    fn logo(noise: &mut dyn FnMut() -> f64) -> RgbaImage {
        let (w, h) = (160u32, 120u32);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for py in 0..h {
            for px in 0..w {
                let mut inside = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let x = f64::from(px) + (f64::from(sx) + 0.5) / 4.0 - 80.0;
                        let y = f64::from(py) + (f64::from(sy) + 0.5) / 4.0 - 60.0;
                        inside += i32::from(x * x + y * y < 40.0 * 40.0);
                    }
                }
                let cover = f64::from(inside) / 16.0;
                let base = 245.0 * (1.0 - cover) + 20.0 * cover;
                for _ in 0..3 {
                    data.push((base + noise()).round().clamp(0.0, 255.0) as u8);
                }
                data.push(255);
            }
        }
        RgbaImage::new(w, h, data).expect("valid size")
    }

    #[test]
    fn a_flat_antialiased_logo_has_no_noise() {
        let n = TwoLevelNoise::measure(&logo(&mut || 0.0));
        assert_eq!(n.level(), 0.0, "{n:?}");
    }

    #[test]
    fn uniform_noise_on_black_and_white_is_read_at_the_clipped_levels() {
        let mut rng = Pcg32::new(15, 1);
        let mut noise = || (rng.next_f64() * 2.0 - 1.0) * 16.0;
        let n = TwoLevelNoise::measure(&logo(&mut noise));
        assert!(n.level() >= 3.0, "{n:?}");
    }

    #[test]
    fn gaussian_noise_on_gray_is_read_far_from_the_steps() {
        let mut rng = Pcg32::new(15, 2);
        let mut gaussian = || {
            use crate::num::math::{ln, sin_cos};
            let u1 = 1.0 - rng.next_f64();
            let (_, c) = sin_cos(2.0 * std::f64::consts::PI * rng.next_f64());
            (-2.0 * ln(u1)).sqrt() * c
        };
        let (w, h) = (128u32, 128u32);
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..w * h {
            // The same noise on R, G and B: the luma carries σ 10.
            let v = (128.0 + 10.0 * gaussian()).round().clamp(0.0, 255.0) as u8;
            data.extend([v, v, v, 255]);
        }
        let img = RgbaImage::new(w, h, data).expect("valid size");
        let n = TwoLevelNoise::measure(&img);
        assert!((8.0..=12.0).contains(&n.far), "{n:?}");
        assert_eq!(n, TwoLevelNoise::measure(&img), "deterministic");
    }

    #[test]
    fn the_dilation_is_the_window_of_the_definition() {
        let mut rng = Pcg32::new(15, 3);
        let (w, h) = (23usize, 17usize);
        let step: Vec<bool> = (0..w * h).map(|_| rng.next_f64() < 0.03).collect();
        let near = dilate(&step, w, h);
        for yy in 0..h {
            for xx in 0..w {
                let mut want = false;
                for (sy, sx) in (0..h).flat_map(|a| (0..w).map(move |b| (a, b))) {
                    let (dx, dy) = (xx as i64 - sx as i64, yy as i64 - sy as i64);
                    want |= step[sy * w + sx]
                        && (-NEAR..=NEAR + 1).contains(&dx)
                        && (-NEAR..=NEAR + 1).contains(&dy);
                }
                assert_eq!(near[yy * w + xx], want, "({xx}, {yy})");
            }
        }
    }
}
