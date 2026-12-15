//! The edges of the ¼-scale level, for the measured persistence of the relevance
//! (docs/ALGORITHM.md §7.4; research 13 §4.6). Texture elements of a few pixels vanish after two
//! halvings of the image, outlines stay (Witkin 1983; Lindeberg 1998): a chain whose points find
//! an edge of the same orientation at the same place on the ¼ level persists.
//!
//! No localizer and no chaining: the color structure tensor of the ¼ planes (Di Zenzo), its
//! largest eigenvalue's non-maximum suppression along the normal, and the perceptual floor of the
//! edges (the contrast a step of that gradient would have at the level's blur). Each coarse pixel
//! keeps its edge's unit normal (to the sign), quantized.

use crate::raster::Plane;
use crate::raster::pyramid::halving_variance;

use super::local::DIFF_VAR;

/// \[theory] The level of the persistence: two halvings (¼). Research 13 §4.4: at ½, texture
/// elements of 2–8 px survive.
pub const LEVELS: usize = 2;
/// \[taste] A fine point persists when a coarse point lies within one coarse pixel plus this
/// (px of the image), research 13 §4.6.
pub const REACH_PX: f64 = 1.0;
/// \[taste] … with normals within this angle (cosine of 20°).
pub const COS_ANGLE: f64 = 0.939_692_620_785_908_4;
/// \[taste] … and with at least this share of the fine point's contrast: an edge whose step
/// collapses under the blur (a speck turned into a smudge, the mean tone of a field of dots) has
/// dissolved; the outline of a shape keeps its step (Lindeberg 1993: a structure's lifetime).
pub const CONTRAST_KEPT: f32 = 0.5;
/// \[technique] Quantization of the stored normals.
const UNIT: f32 = 127.0;

/// The edge points of the ¼ level, one per coarse pixel at most.
#[derive(Debug, Clone, Default)]
pub struct Coarse {
    width: u32,
    height: u32,
    /// Factor from image px to coarse px (4 for two halvings).
    scale: f64,
    /// Unit normal of the edge at each coarse pixel, ×127 (0, 0: no edge).
    normal: Vec<[i8; 2]>,
    /// The step of the edge at each coarse pixel (its gradient times √(2π) s).
    step: Vec<f32>,
}

impl Coarse {
    /// Edges of the planes `channels` (each the level `levels` halvings down of an Oklab plane,
    /// or of the opacity), at the perceptual floor `delta_e_min`.
    pub fn detect(channels: &[&Plane<f32>], levels: usize, delta_e_min: f64) -> Self {
        let scale = f64::from(1u32 << levels);
        let Some(first) = channels.first() else { return Coarse::default() };
        let (w, h) = (first.width(), first.height());
        let mut normal = vec![[0i8; 2]; (w as usize) * (h as usize)];
        let mut step = vec![0.0f32; (w as usize) * (h as usize)];
        if w < 3 || h < 3 {
            return Coarse { width: w, height: h, scale, normal, step };
        }
        // Blur of the level in its own pixels: the halvings' (each one's variance in the pixels
        // of the level it halves, ¼ of it in the next), plus the central difference's.
        let var = halving_variance();
        let mut blur = 0.0;
        for o in 0..levels {
            blur += var * f64::from(1u32 << (2 * o));
        }
        let s = (blur / (scale * scale) + DIFF_VAR).sqrt();
        // A step of contrast Δ blurred at s has a gradient of Δ / (√(2π) s) at its center.
        let gain = ((2.0 * std::f64::consts::PI).sqrt() * s) as f32;
        let floor = delta_e_min as f32 / gain;
        let floor2 = floor * floor;
        // λ+ and its eigenvector at every pixel (borders: none).
        let n = (w as usize) * (h as usize);
        let mut lam = vec![0.0f32; n];
        let mut dir = vec![(0.0f32, 0.0f32); n];
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let (mut g11, mut g22, mut g12) = (0.0f32, 0.0f32, 0.0f32);
                for c in channels {
                    let gx = 0.5 * (c.get(x + 1, y) - c.get(x - 1, y));
                    let gy = 0.5 * (c.get(x, y + 1) - c.get(x, y - 1));
                    g11 += gx * gx;
                    g22 += gy * gy;
                    g12 += gx * gy;
                }
                let d = ((g11 - g22) * (g11 - g22) + 4.0 * g12 * g12).sqrt();
                let l = 0.5 * (g11 + g22 + d);
                if l < floor2 {
                    continue;
                }
                let (vx, vy) = if g11 >= g22 { (l - g22, g12) } else { (g12, l - g11) };
                let len = (vx * vx + vy * vy).sqrt();
                if len <= 0.0 || !len.is_finite() {
                    continue;
                }
                let k = (y * w + x) as usize;
                lam[k] = l;
                dir[k] = (vx / len, vy / len);
            }
        }
        // Non-maximum suppression along the normal, on the nearest of the 8 directions.
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let k = (y * w + x) as usize;
                let l = lam[k];
                if l <= 0.0 {
                    continue;
                }
                let (nx, ny) = dir[k];
                let unit = |v: f32| -> i64 {
                    if v > 0.382_683_43 {
                        1
                    } else if v < -0.382_683_43 {
                        -1
                    } else {
                        0
                    }
                };
                let (dx, dy) = (unit(nx), unit(ny));
                let at = |sx: i64, sy: i64| {
                    let (xx, yy) = (i64::from(x) + sx, i64::from(y) + sy);
                    lam[(yy as usize) * (w as usize) + xx as usize]
                };
                // Ties go to the pixel on the side of the normal.
                if l >= at(dx, dy) && l > at(-dx, -dy) {
                    normal[k] = [(nx * UNIT).round() as i8, (ny * UNIT).round() as i8];
                    step[k] = l.sqrt() * gain;
                }
            }
        }
        Coarse { width: w, height: h, scale, normal, step }
    }

    /// Whether a point of the image at (`x`, `y`) with unit normal (`nx`, `ny`) and step
    /// `contrast` finds an edge of the same orientation on this level within one coarse pixel plus
    /// [`REACH_PX`], with at least [`CONTRAST_KEPT`] of its step.
    pub fn persists(&self, x: f64, y: f64, nx: f32, ny: f32, contrast: f32) -> bool {
        if self.normal.is_empty() {
            return false;
        }
        // Coarse pixel i covers [s·i, s·(i + 1)].
        let (u, v) = (x / self.scale - 0.5, y / self.scale - 0.5);
        let r = 1.0 + REACH_PX / self.scale;
        let (x0, x1) = ((u - r).ceil().max(0.0), (u + r).floor().min(f64::from(self.width) - 1.0));
        let (y0, y1) = ((v - r).ceil().max(0.0), (v + r).floor().min(f64::from(self.height) - 1.0));
        if x0 > x1 || y0 > y1 {
            return false;
        }
        let cos = COS_ANGLE * f64::from(UNIT) * f64::from(UNIT);
        for j in y0 as u32..=y1 as u32 {
            for i in x0 as u32..=x1 as u32 {
                let k = (j * self.width + i) as usize;
                let [a, b] = self.normal[k];
                if (a == 0 && b == 0) || self.step[k] < CONTRAST_KEPT * contrast {
                    continue;
                }
                let (du, dv) = (f64::from(i) - u, f64::from(j) - v);
                if du * du + dv * dv > r * r {
                    continue;
                }
                let dot = f64::from(a) * f64::from(nx) * f64::from(UNIT)
                    + f64::from(b) * f64::from(ny) * f64::from(UNIT);
                if dot.abs() >= cos {
                    return true;
                }
            }
        }
        false
    }

    /// Edge points on the level (tests, reports).
    pub fn count(&self) -> usize {
        self.normal.iter().filter(|n| n[0] != 0 || n[1] != 0).count()
    }

    /// Bytes held.
    pub fn bytes(&self) -> usize {
        self.normal.len() * 6
    }
}

/// The ¼ planes for the coarse edges: the halvings of L (shared with the blobs, all levels up to
/// `LEVELS`), and the ¼ level of a, b and of the opacity when given.
pub fn quarter_planes(
    oklab: &[Plane<f32>; 3],
    alpha: Option<&Plane<f32>>,
) -> (Vec<Plane<f32>>, Vec<Plane<f32>>) {
    let l = crate::raster::pyramid::halvings(&oklab[0], LEVELS);
    let mut others = Vec::new();
    if l.len() == LEVELS {
        for p in [Some(&oklab[1]), Some(&oklab[2]), alpha].into_iter().flatten() {
            if let Some(q) = crate::raster::pyramid::halvings(p, LEVELS).pop() {
                others.push(q);
            }
        }
    }
    (l, others)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disc(w: u32, h: u32, cx: f64, cy: f64, r: f64) -> Plane<f32> {
        let mut p = Plane::new(w, h, 0.2f32);
        for y in 0..h {
            for x in 0..w {
                let d = (crate::num::sq(f64::from(x) + 0.5 - cx) + crate::num::sq(f64::from(y) + 0.5 - cy))
                    .sqrt();
                p.data_mut()[(y * w + x) as usize] = (0.2 + 0.5 * (r - d + 0.5).clamp(0.0, 1.0)) as f32;
            }
        }
        p
    }

    #[test]
    fn a_disc_persists_and_the_level_is_deterministic() {
        let p = disc(256, 192, 128.0, 96.0, 60.0);
        let zero = Plane::new(256, 192, 0.0f32);
        let (l, others) = quarter_planes(&[p, zero.clone(), zero], None);
        let mut ch: Vec<&Plane<f32>> = vec![&l[LEVELS - 1]];
        ch.extend(others.iter());
        let c = Coarse::detect(&ch, LEVELS, 0.02);
        assert!(c.count() > 0);
        // Points of the outline, normal radial.
        let mut found = 0;
        for k in 0..64 {
            let t = f64::from(k) / 64.0 * std::f64::consts::TAU;
            let (cs, sn) = (crate::num::math::cos(t), crate::num::math::sin(t));
            if c.persists(128.0 + 60.0 * cs, 96.0 + 60.0 * sn, cs as f32, sn as f32, 0.5) {
                found += 1;
            }
        }
        assert!(found >= 60, "{found} of 64");
        // A tangent normal does not match, nor a point far from the outline.
        assert!(!c.persists(188.0, 96.0, 0.0, 1.0, 0.5));
        assert!(!c.persists(128.0, 96.0, 1.0, 0.0, 0.5));
        // A step far stronger than the level's is not the same edge.
        assert!(!c.persists(188.0, 96.0, 1.0, 0.0, 1.5));
        let again = Coarse::detect(&ch, LEVELS, 0.02);
        assert_eq!(c.normal, again.normal);
    }

    #[test]
    fn small_dots_do_not_persist() {
        let (w, h) = (256u32, 192u32);
        let mut p = Plane::new(w, h, 0.2f32);
        for j in 0..24 {
            for i in 0..32 {
                let (x, y) = (4 + 8 * i, 4 + 8 * j);
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    p.data_mut()[((y + dy) * w + x + dx) as usize] = 0.7;
                }
            }
        }
        let zero = Plane::new(w, h, 0.0f32);
        let (l, others) = quarter_planes(&[p, zero.clone(), zero], None);
        let mut ch: Vec<&Plane<f32>> = vec![&l[LEVELS - 1]];
        ch.extend(others.iter());
        let c = Coarse::detect(&ch, LEVELS, 0.02);
        assert_eq!(c.count(), 0);
    }
}
