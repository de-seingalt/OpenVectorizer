//! Fake pixel art with an exact ground truth: a random sprite upscaled by a factor that need
//! not be an integer, with slowly drifting cell boundaries, then blurred and noised (the defects
//! of generated or resampled pixel art). The sprite is the ground truth of the normalization.

use super::Plane;
use super::degrade::{blur, noise};
use crate::RgbaImage;
use crate::num::math::sin;
use crate::num::rng::Pcg32;

/// How a sprite is turned into an image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Upscale {
    /// Cell size (px) and the position of the first boundary.
    pub cell: (f64, f64),
    pub offset: (f64, f64),
    /// Amplitude (px) of the drift of the boundaries (a slow sine over the image).
    pub drift: f64,
    /// Gaussian blur σ (px) and noise σ (in [0, 1] units).
    pub blur: f64,
    pub noise: f64,
}

/// A random sprite of `cols` × `rows` cells of `colors` distinct colors (RGBA, opaque), drawn in
/// blobs so that it has the runs and single cells of real sprites.
pub fn sprite(cols: u32, rows: u32, colors: usize, seed: u64) -> (Vec<u8>, Vec<[u8; 4]>) {
    // Well apart (ΔE ≥ 0.15), in an order that depends on the seed.
    const COLORS: [[u8; 4]; 8] = [
        [24, 20, 37, 255],
        [228, 166, 114, 255],
        [62, 137, 72, 255],
        [184, 111, 80, 255],
        [44, 232, 245, 255],
        [192, 203, 220, 255],
        [158, 40, 53, 255],
        [254, 231, 97, 255],
    ];
    let mut rng = Pcg32::new(seed, 0x0070_6978);
    let mut order: Vec<usize> = (0..COLORS.len()).collect();
    for i in (1..order.len()).rev() {
        order.swap(i, rng.below(i as u32 + 1) as usize);
    }
    let palette: Vec<[u8; 4]> = order[..colors.min(COLORS.len())].iter().map(|&k| COLORS[k]).collect();
    let mut cells = vec![0u8; (cols * rows) as usize];
    for _ in 0..(cols * rows / 3) {
        let (x, y) = (rng.below(cols), rng.below(rows));
        let (w, h) = (1 + rng.below(3), 1 + rng.below(2));
        let color = rng.below(palette.len() as u32) as u8;
        for j in y..(y + h).min(rows) {
            for i in x..(x + w).min(cols) {
                cells[(j * cols + i) as usize] = color;
            }
        }
    }
    (cells, palette)
}

/// Boundary `k` along an axis.
fn boundary(k: f64, cell: f64, offset: f64, drift: f64, n: f64) -> f64 {
    let x = offset + k * cell;
    x + drift * sin(2.0 * std::f64::consts::PI * x / n)
}

/// The sprite `cells` (`cols` wide) of `palette` drawn as a `width` × `height` image with `up`.
pub fn render(
    cells: &[u8],
    cols: u32,
    palette: &[[u8; 4]],
    width: u32,
    height: u32,
    up: Upscale,
    seed: u64,
) -> RgbaImage {
    let rows = cells.len() as u32 / cols;
    let (w, h) = (f64::from(width), f64::from(height));
    // Cell of a coordinate (the boundaries are increasing: drift < cell / (2π) · n / cell).
    let cell_of = |v: f64, cell: f64, offset: f64, n: f64, count: u32| -> u32 {
        let mut k = ((v - offset) / cell).floor();
        while boundary(k + 1.0, cell, offset, up.drift, n) <= v {
            k += 1.0;
        }
        while boundary(k, cell, offset, up.drift, n) > v {
            k -= 1.0;
        }
        k.clamp(0.0, f64::from(count - 1)) as u32
    };
    // 4 × 4 samples per pixel: anti-aliased boundaries.
    let mut planes = [0, 1, 2, 3].map(|_| Plane::new(width, height, 0.0f64));
    for y in 0..height {
        for x in 0..width {
            let mut acc = [0.0; 4];
            for sy in 0..4 {
                for sx in 0..4 {
                    let (px, py) = (
                        f64::from(x) + (f64::from(sx) + 0.5) / 4.0,
                        f64::from(y) + (f64::from(sy) + 0.5) / 4.0,
                    );
                    let i = cell_of(px, up.cell.0, up.offset.0, w, cols);
                    let j = cell_of(py, up.cell.1, up.offset.1, h, rows);
                    let c = palette[cells[(j * cols + i) as usize] as usize];
                    for k in 0..4 {
                        acc[k] += f64::from(c[k]) / 255.0 / 16.0;
                    }
                }
            }
            for k in 0..4 {
                planes[k].set(x, y, acc[k]);
            }
        }
    }
    let planes = blur(&planes, up.blur);
    let planes = if up.noise > 0.0 { noise(&planes, up.noise, seed) } else { planes };
    super::quantize(&planes)
}
