//! Clean-up of compression artifacts before the colours are analysed: an edge-preserving
//! (bilateral) filter in Oklab. Each pixel becomes the mean of its neighbours weighted by
//! distance and by colour similarity: JPEG blocks, ringing halos and noise are smoothed, edges
//! between different colours are not (their pixels are too far apart in colour to mix).

use crate::RgbaImage;
use crate::color::{Lab, oklab_to_srgb, srgb_to_oklab};
use crate::num::math::exp;
use crate::num::memo::ColorMemo;

/// \[taste] Neighbours whose opacity differs more than this are ignored (transparency edges stay).
const ALPHA_SLACK: i32 = 64;

/// \[technique] Entries of the colour-weight table, which covers squared distances up to `RANGE_SIGMAS²/2`
/// in units of `σ_c²` (weights beyond are below `e^-4.5` ≈ 1 % and are dropped).
const RANGE_STEPS: usize = 4096;
const RANGE_SIGMAS: f32 = 5.0;

/// \[technique] Side of the tiles tested for flatness.
const TILE: usize = 8;

/// The filtered image for `strength` in 0..=1 (`None` at 0: nothing to do).
pub fn denoise(image: &RgbaImage, strength: f32) -> Option<RgbaImage> {
    denoise_with(image, strength, false)
}

/// [`denoise`]; `per_pixel` forces the pixel-by-pixel loop (the reference of the row-wise one).
fn denoise_with(image: &RgbaImage, strength: f32, per_pixel: bool) -> Option<RgbaImage> {
    if strength <= 0.0 {
        return None;
    }
    let f = Filter::new(image, strength);
    let mut out = image.data().to_vec();
    if f.uniform_alpha && !per_pixel {
        if f.alpha[0] != 0 {
            f.by_rows(&mut out);
        }
    } else {
        f.by_pixels(&mut out);
    }
    RgbaImage::new(image.width(), image.height(), out).ok()
}

/// The bilateral filter of one image: its colours in Oklab and the weights.
struct Filter {
    w: usize,
    h: usize,
    /// L, a, b planes (structure of arrays for the inner loops).
    lab: [Vec<f32>; 3],
    alpha: Vec<u8>,
    /// One opacity everywhere: no neighbour is ever left out for its opacity.
    uniform_alpha: bool,
    radius: usize,
    /// Spatial weights of the window, row by row.
    spatial: Vec<f32>,
    /// Colour weight by bin of squared distance, then a zero for the colours beyond the table:
    /// adding a zero weight changes no sum, so the loops need no branch (unpredictable on noise).
    range: Vec<f32>,
    inv_bin: f32,
    /// Tiles with some colour difference within the radius (the others are left as they are).
    busy: Vec<bool>,
}

impl Filter {
    fn new(image: &RgbaImage, strength: f32) -> Filter {
        let (w, h) = (image.width() as usize, image.height() as usize);
        let data = image.data();
        let mut memo = ColorMemo::new();
        let mut lab = [Vec::with_capacity(w * h), Vec::with_capacity(w * h), Vec::with_capacity(w * h)];
        for p in data.as_chunks::<4>().0 {
            let c = memo.get([p[0], p[1], p[2]], srgb_to_oklab);
            lab[0].push(c.l);
            lab[1].push(c.a);
            lab[2].push(c.b);
        }
        let alpha: Vec<u8> = data.as_chunks::<4>().0.iter().map(|p| p[3]).collect();
        let uniform_alpha = alpha.iter().all(|&a| a == alpha[0]);
        // Radius 1..=3 px; colour scale from 0.015 (only near-identical tints mix) to 0.065.
        let radius = 1 + (strength * 2.0).round() as usize;
        let sigma_c = 0.015 + 0.05 * strength;
        let sigma_s = radius as f32 / 1.5;
        let r = radius as i64;
        let spatial: Vec<f32> = (-r..=r)
            .flat_map(|dy| (-r..=r).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| exp(-((dx * dx + dy * dy) as f64) / f64::from(2.0 * sigma_s * sigma_s)) as f32)
            .collect();
        // Colour weight exp(−d²/2σ_c²), tabulated on d² (bin centres): no exponential per pixel.
        let d2_max = RANGE_SIGMAS * RANGE_SIGMAS * sigma_c * sigma_c;
        let bin = d2_max / RANGE_STEPS as f32;
        let range: Vec<f32> = (0..RANGE_STEPS)
            .map(|k| exp(-f64::from((k as f32 + 0.5) * bin) / f64::from(2.0 * sigma_c * sigma_c)) as f32)
            .chain([0.0])
            .collect();
        let busy = busy_tiles(data, w, h, radius);
        Filter { w, h, lab, alpha, uniform_alpha, radius, spatial, range, inv_bin: 1.0 / bin, busy }
    }

    /// Weight of a neighbour at squared colour distance `d2` (from its bin).
    #[inline]
    fn range_weight(&self, d2: f32) -> f32 {
        self.range[((d2 * self.inv_bin) as usize).min(RANGE_STEPS)]
    }

    /// Pixel by pixel: the reference, and the case of varying opacity.
    fn by_pixels(&self, out: &mut [u8]) {
        let (w, h, radius) = (self.w, self.h, self.radius);
        let side = 2 * radius + 1;
        let [pl, pa, pb] = &self.lab;
        let tiles_w = w.div_ceil(TILE);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let a0 = self.alpha[i];
                // A pixel whose whole neighbourhood has its colour keeps it exactly.
                if a0 == 0 || !self.busy[(y / TILE) * tiles_w + x / TILE] {
                    continue;
                }
                let (cl, ca, cb) = (pl[i], pa[i], pb[i]);
                let (mut sl, mut sa, mut sb, mut total) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
                // The window, clipped to the image; the spatial weights keep their offsets.
                let (x0, x1) = (x.saturating_sub(radius), (x + radius).min(w - 1));
                for ny in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
                    let row = ny * w;
                    let ws = &self.spatial[(ny + radius - y) * side + (x0 + radius - x)..][..=x1 - x0];
                    for (k, &weight_s) in ws.iter().enumerate() {
                        let j = row + x0 + k;
                        if !self.uniform_alpha
                            && (i32::from(self.alpha[j]) - i32::from(a0)).abs() > ALPHA_SLACK
                        {
                            continue;
                        }
                        let (dl, da, db) = (cl - pl[j], ca - pa[j], cb - pb[j]);
                        let weight = weight_s * self.range_weight(dl * dl + da * da + db * db);
                        sl += pl[j] * weight;
                        sa += pa[j] * weight;
                        sb += pb[j] * weight;
                        total += weight;
                    }
                }
                let k = 1.0 / total;
                out[i * 4..][..3].copy_from_slice(&oklab_to_srgb(Lab { l: sl * k, a: sa * k, b: sb * k }));
            }
        }
    }

    /// One opacity everywhere: the window offsets are walked in the outer loops and the pixels of
    /// a run of busy tiles in the inner one. Each pixel still adds its neighbours in the order of
    /// the window (row by row), so the sums are the same bits as [`Filter::by_pixels`], but the
    /// inner loop has no branch and no dependency from one pixel to the next.
    fn by_rows(&self, out: &mut [u8]) {
        let (w, h, radius) = (self.w, self.h, self.radius);
        let (side, r) = (2 * radius + 1, radius as i64);
        let [pl, pa, pb] = &self.lab;
        let tiles_w = w.div_ceil(TILE);
        let mut acc = [vec![0.0f32; w], vec![0.0f32; w], vec![0.0f32; w], vec![0.0f32; w]];
        for y in 0..h {
            let busy = &self.busy[(y / TILE) * tiles_w..][..tiles_w];
            let mut tx = 0;
            while tx < tiles_w {
                if !busy[tx] {
                    tx += 1;
                    continue;
                }
                let start = tx;
                while tx < tiles_w && busy[tx] {
                    tx += 1;
                }
                let (x0, x1) = (start * TILE, (tx * TILE).min(w));
                for a in &mut acc {
                    a[x0..x1].fill(0.0);
                }
                let [sl, sa, sb, total] = &mut acc;
                let (cl, ca, cb) =
                    (&pl[y * w + x0..y * w + x1], &pa[y * w + x0..y * w + x1], &pb[y * w + x0..y * w + x1]);
                for ny in y.saturating_sub(radius)..=(y + radius).min(h - 1) {
                    let (rl, ra, rb) = (&pl[ny * w..][..w], &pa[ny * w..][..w], &pb[ny * w..][..w]);
                    for dx in -r..=r {
                        let ws = self.spatial[(ny + radius - y) * side + (dx + r) as usize];
                        // Pixels of the run whose neighbour at dx is inside the image.
                        let lo = x0.max((-dx).max(0) as usize);
                        let hi = x1.min((w as i64 - dx.max(0)) as usize);
                        if lo >= hi {
                            continue;
                        }
                        let j0 = (lo as i64 + dx) as usize;
                        let n = hi - lo;
                        let (nl, na, nb) = (&rl[j0..j0 + n], &ra[j0..j0 + n], &rb[j0..j0 + n]);
                        let (ql, qa, qb) =
                            (&cl[lo - x0..hi - x0], &ca[lo - x0..hi - x0], &cb[lo - x0..hi - x0]);
                        let (ol, oa, ob, ot) =
                            (&mut sl[lo..hi], &mut sa[lo..hi], &mut sb[lo..hi], &mut total[lo..hi]);
                        for k in 0..n {
                            let (dl, da, db) = (ql[k] - nl[k], qa[k] - na[k], qb[k] - nb[k]);
                            let weight = ws * self.range_weight(dl * dl + da * da + db * db);
                            ol[k] += nl[k] * weight;
                            oa[k] += na[k] * weight;
                            ob[k] += nb[k] * weight;
                            ot[k] += weight;
                        }
                    }
                }
                for x in x0..x1 {
                    let k = 1.0 / total[x];
                    let rgb = oklab_to_srgb(Lab { l: sl[x] * k, a: sa[x] * k, b: sb[x] * k });
                    out[(y * w + x) * 4..][..3].copy_from_slice(&rgb);
                }
            }
        }
    }
}

/// For each `TILE × TILE` tile, whether some pixel within `radius` of it differs from the
/// others (flat tiles are left untouched: filtering identical pixels changes nothing).
fn busy_tiles(data: &[u8], w: usize, h: usize, radius: usize) -> Vec<bool> {
    let (tw, th) = (w.div_ceil(TILE), h.div_ceil(TILE));
    let mut busy = vec![false; tw * th];
    for ty in 0..th {
        for tx in 0..tw {
            let (x0, y0) = ((tx * TILE).saturating_sub(radius), (ty * TILE).saturating_sub(radius));
            let (x1, y1) = (((tx + 1) * TILE + radius).min(w), ((ty + 1) * TILE + radius).min(h));
            let first = &data[(y0 * w + x0) * 4..][..4];
            busy[ty * tw + tx] = (y0..y1).any(|y| {
                data[(y * w + x0) * 4..(y * w + x1) * 4].as_chunks::<4>().0.iter().any(|p| p != first)
            });
        }
    }
    busy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooths_noise_but_keeps_edges() {
        // Left half dark red, right half white, with ±6 noise in a checker pattern.
        let (w, h) = (16u32, 8u32);
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let n: i16 = if (x + y) % 2 == 0 { 6 } else { -6 };
                let base: [i16; 3] = if x < 8 { [150, 30, 30] } else { [245, 245, 245] };
                for v in base {
                    data.push((v + n).clamp(0, 255) as u8);
                }
                data.push(255);
            }
        }
        let img = RgbaImage::new(w, h, data).expect("image");
        let out = denoise(&img, 0.5).expect("filtered");
        let px = |x: u32, y: u32| {
            let i = ((y * w + x) * 4) as usize;
            [out.data()[i], out.data()[i + 1], out.data()[i + 2]]
        };
        // Noise mostly gone inside each half...
        let (a, b) = (px(3, 3), px(4, 3));
        assert!((i16::from(a[0]) - i16::from(b[0])).abs() <= 4, "{a:?} {b:?}");
        // ...and the edge is still sharp: no pink pixels next to it.
        assert!(px(7, 3)[1] < 60 && px(8, 3)[1] > 220, "{:?} {:?}", px(7, 3), px(8, 3));
    }

    #[test]
    fn rows_and_pixels_give_the_same_bits() {
        let (w, h) = (61u32, 47u32);
        let mut rng = crate::num::rng::Pcg32::new(7, 11);
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = rng.next_u32();
                let base: [u8; 3] = if (x / 13 + y / 9) % 2 == 0 { [40, 90, 200] } else { [230, 220, 30] };
                // Flat tiles, noisy tiles and the image borders.
                let n = if x < 24 && y < 16 { 0 } else { (v % 25) as u8 };
                data.extend_from_slice(&[base[0].saturating_add(n), base[1].saturating_sub(n), base[2], 255]);
            }
        }
        let img = RgbaImage::new(w, h, data).expect("image");
        for strength in [0.1, 0.3, 0.7, 1.0] {
            let rows = denoise_with(&img, strength, false).expect("filtered");
            let pixels = denoise_with(&img, strength, true).expect("filtered");
            assert_eq!(rows.data(), pixels.data(), "strength {strength}");
        }
    }
}
