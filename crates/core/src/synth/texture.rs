//! Subject over texture, with an exact truth (research 13 §3.1): a background strewn with small
//! texture elements (discs and short strokes, sharp or blurred as by a depth of field) and a
//! subject of six solid shapes composited on top. The main lines are the subject's outlines;
//! every other edge is texture.

use super::{Geom, Rgb, Scene, Shape};
use crate::num::math::sin_cos;
use crate::num::rng::Pcg32;
use crate::raster::Plane;
use std::f64::consts::PI;

/// The conditions of one scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub seed: u64,
    /// Texture elements per 10,000 px.
    pub density: f64,
    /// Color offset of the texture elements from the background (sRGB).
    pub texture_offset: f64,
    /// Blur of the background and its texture (px; 0: sharp).
    pub background_blur: f64,
    /// Color offset of the subject's shapes from the background (sRGB).
    pub subject_offset: f64,
}

/// \[technique] Supersampling of the texture elements per pixel side.
const SUPER: u32 = 4;

fn offset_color(rng: &mut Pcg32, base: Rgb, offset: f64) -> Rgb {
    let mut c = base;
    for v in &mut c {
        let sign = if rng.next_f64() < 0.5 { -1.0 } else { 1.0 };
        *v = (*v + sign * offset).clamp(0.0, 1.0);
    }
    c
}

/// Paint `color` over `planes` where `inside` holds, with supersampled coverage, in the box
/// [x0, x1] × [y0, y1] (px).
fn paint(
    planes: &mut [Plane<f64>; 4],
    color: Rgb,
    bbox: (f64, f64, f64, f64),
    inside: impl Fn(f64, f64) -> bool,
) {
    let (w, h) = (planes[0].width(), planes[0].height());
    let (x0, y0) = (bbox.0.floor().max(0.0) as u32, bbox.2.floor().max(0.0) as u32);
    let (x1, y1) = ((bbox.1.ceil() as u32).min(w), (bbox.3.ceil() as u32).min(h));
    let n = f64::from(SUPER * SUPER);
    for y in y0..y1 {
        for x in x0..x1 {
            let mut hits = 0u32;
            for j in 0..SUPER {
                for i in 0..SUPER {
                    let px = f64::from(x) + (f64::from(i) + 0.5) / f64::from(SUPER);
                    let py = f64::from(y) + (f64::from(j) + 0.5) / f64::from(SUPER);
                    hits += u32::from(inside(px, py));
                }
            }
            if hits == 0 {
                continue;
            }
            let k = f64::from(hits) / n;
            for (c, &v) in color.iter().enumerate() {
                let old = planes[c].get(x, y);
                planes[c].set(x, y, old * (1.0 - k) + v * k);
            }
        }
    }
}

/// The scene, and the subject's coverage (1 inside its shapes): the truth of the main lines is
/// where the coverage steps.
pub fn subject_over_texture(t: &Texture) -> ([Plane<f64>; 4], Plane<f64>) {
    let (w, h) = (t.width, t.height);
    let mut rng = Pcg32::new(t.seed, 13);
    let background = [rng.range(0.3, 0.7), rng.range(0.3, 0.7), rng.range(0.3, 0.7)];
    let mut planes = [0, 1, 2, 3].map(|c| Plane::new(w, h, if c < 3 { background[c] } else { 1.0 }));
    // Texture elements: discs of radius 1–4 px and short strokes.
    let count = (t.density * f64::from(w) * f64::from(h) / 10_000.0).round() as u32;
    for _ in 0..count {
        let color = offset_color(&mut rng, background, t.texture_offset);
        let (cx, cy) = (rng.range(0.0, f64::from(w)), rng.range(0.0, f64::from(h)));
        if rng.next_f64() < 0.5 {
            let r = rng.range(1.0, 4.0);
            paint(&mut planes, color, (cx - r, cx + r, cy - r, cy + r), |x, y| {
                (x - cx) * (x - cx) + (y - cy) * (y - cy) <= r * r
            });
        } else {
            let (len, half) = (rng.range(3.0, 8.0), 0.5 * rng.range(1.0, 2.0));
            let (s, c) = sin_cos(rng.range(0.0, PI));
            let m = 0.5 * len + half;
            paint(&mut planes, color, (cx - m, cx + m, cy - m, cy + m), |x, y| {
                let (ux, uy) = (x - cx, y - cy);
                let along = (ux * c + uy * s) / (0.5 * len);
                let across = -ux * s + uy * c;
                along.abs() <= 1.0 && across.abs() <= half
            });
        }
    }
    if t.background_blur > 0.0 {
        planes = super::degrade::blur(&planes, t.background_blur);
    }
    // The subject: three large and three medium shapes, one per cell of a 3 × 2 grid.
    let mut subject = Scene::new(w, h, [0.0; 3]);
    subject.background_alpha = 0.0;
    let (cw, ch) = (f64::from(w) / 3.0, f64::from(h) / 2.0);
    for k in 0..6u32 {
        let center =
            (cw * (f64::from(k % 3) + rng.range(0.4, 0.6)), ch * (f64::from(k / 3) + rng.range(0.4, 0.6)));
        let large = k % 2 == 0;
        let r = cw.min(ch) * if large { rng.range(0.32, 0.42) } else { rng.range(0.15, 0.22) };
        let geom = match k % 3 {
            0 => {
                let n = 3 + rng.below(4);
                let start = rng.range(0.0, 2.0 * PI);
                Geom::Polygon(
                    (0..n)
                        .map(|i| {
                            let (s, c) = sin_cos(start + 2.0 * PI * f64::from(i) / f64::from(n));
                            (center.0 + r * c, center.1 + r * s)
                        })
                        .collect(),
                )
            }
            1 => Geom::Ellipse { center, a: r, b: r * rng.range(0.5, 0.8), angle: rng.range(0.0, PI) },
            _ => Geom::Circle { center, r },
        };
        subject.shapes.push(Shape::solid(geom, offset_color(&mut rng, background, t.subject_offset)));
    }
    let s = subject.render();
    let mut out = planes;
    for y in 0..h {
        for x in 0..w {
            let a = s[3].get(x, y);
            if a > 0.0 {
                for c in 0..3 {
                    let v = out[c].get(x, y) * (1.0 - a) + s[c].get(x, y) * a;
                    out[c].set(x, y, v);
                }
            }
        }
    }
    let [_, _, _, coverage] = s;
    (out, coverage)
}

/// The scenes of research 13 §3.1: densities 0, 15 and 60 per 10,000 px, texture offsets 0.06
/// and 0.18, a sharp or blurred (σ = 2.5 px) background, a faint (0.12) or strong (0.35)
/// subject; 512 × 384 with two seeds, and 1024 × 768 with one seed for the dense texture.
pub fn study_set() -> Vec<Texture> {
    let mut out = Vec::new();
    for density in [0.0, 15.0, 60.0] {
        for texture_offset in [0.06, 0.18] {
            if density == 0.0 && texture_offset > 0.1 {
                continue;
            }
            for background_blur in [0.0, 2.5] {
                if density == 0.0 && background_blur > 0.0 {
                    continue;
                }
                for subject_offset in [0.12, 0.35] {
                    let mut sizes = vec![(512, 384, 1), (512, 384, 2)];
                    if density >= 60.0 {
                        sizes.push((1024, 768, 3));
                    }
                    for (width, height, seed) in sizes {
                        out.push(Texture {
                            width,
                            height,
                            seed,
                            density,
                            texture_offset,
                            background_blur,
                            subject_offset,
                        });
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subject_covers_its_shapes_and_the_scene_is_deterministic() {
        let t = Texture {
            width: 256,
            height: 192,
            seed: 1,
            density: 60.0,
            texture_offset: 0.18,
            background_blur: 0.0,
            subject_offset: 0.35,
        };
        let (a, cov) = subject_over_texture(&t);
        let (b, _) = subject_over_texture(&t);
        assert_eq!(a[0].data(), b[0].data());
        let inside = cov.data().iter().filter(|&&v| v > 0.5).count();
        let share = inside as f64 / f64::from(256 * 192);
        assert!((0.1..0.6).contains(&share), "{share}");
        assert_eq!(study_set().len(), 44);
    }
}
