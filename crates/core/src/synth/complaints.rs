//! Scenes of the complaint suite (docs/ALGORITHME.md §13.2) that phase P3 answers: gradients
//! and seams. Shared by the tests and by `openvectorizer seams`.

use super::svg::{Document, Seams, parse, seams};
use super::{Fill, Geom, Pt, Scene, Shape};
use crate::{Options, RgbaImage, Stacking, vectorize};

/// A linear gradient background (bands after posterization) with a solid shape on it.
pub fn gradient_background() -> Scene {
    let (w, h) = (240.0, 160.0);
    let frame = Geom::Polygon(vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
    let ramp = Fill::Linear { from: (0.0, 0.0), to: (w, h), c0: [0.15, 0.35, 0.80], c1: [0.95, 0.75, 0.30] };
    Scene::new(240, 160, [1.0; 3])
        .with(Shape { geom: frame, fill: ramp, opacity: 1.0 })
        .with(Shape::solid(
            Geom::Rounded {
                vertices: vec![(60.3, 40.2), (150.6, 52.1), (138.4, 121.7), (48.8, 109.5)],
                radii: vec![0.0, 14.0, 0.0, 6.0],
            },
            [0.12, 0.10, 0.14],
        ))
        .with(Shape::solid(Geom::Circle { center: (190.4, 92.7), r: 26.3 }, [0.85, 0.12, 0.18]))
}

/// A rectangle and a circle filled with gradients on a flat background.
pub fn gradient_shapes() -> Scene {
    Scene::new(240, 160, [0.96, 0.96, 0.94])
        .with(Shape {
            geom: Geom::Polygon(vec![(20.4, 24.3), (122.6, 24.3), (122.6, 134.8), (20.4, 134.8)]),
            fill: Fill::Linear {
                from: (0.0, 24.3),
                to: (0.0, 134.8),
                c0: [0.90, 0.20, 0.10],
                c1: [0.25, 0.05, 0.45],
            },
            opacity: 1.0,
        })
        .with(Shape {
            geom: Geom::Circle { center: (178.3, 80.6), r: 45.2 },
            fill: Fill::Linear {
                from: (140.0, 40.0),
                to: (220.0, 120.0),
                c0: [0.10, 0.60, 0.30],
                c1: [0.05, 0.15, 0.55],
            },
            opacity: 1.0,
        })
}

/// Dark shapes sharing boundaries: each is painted over part of the previous one.
pub fn dark_adjacent() -> Scene {
    Scene::new(200, 140, [1.0; 3])
        .with(Shape::solid(
            Geom::Polygon(vec![(20.0, 20.0), (120.0, 20.0), (120.0, 120.0), (20.0, 120.0)]),
            [0.10, 0.12, 0.30],
        ))
        .with(Shape::solid(
            Geom::Polygon(vec![(80.3, 30.7), (181.2, 20.0), (181.2, 120.0), (80.3, 112.4)]),
            [0.30, 0.08, 0.10],
        ))
        .with(Shape::solid(Geom::Circle { center: (100.5, 70.2), r: 24.6 }, [0.08, 0.25, 0.12]))
}

/// A blue shape and a grey one sharing a slanted boundary from frame to frame, and a light
/// rim (liseré) between blue and grey on part of it.
pub fn blue_gray() -> Scene {
    Scene::new(200, 140, [0.55, 0.56, 0.58])
        .with(Shape::solid(
            Geom::Polygon(vec![(0.0, 0.0), (120.6, 0.0), (70.2, 140.0), (0.0, 140.0)]),
            [0.15, 0.30, 0.75],
        ))
        .with(Shape::solid(
            Geom::Stroke { from: (150.0, 10.0), to: (150.0, 130.0), width: 2.0 },
            [0.92, 0.93, 0.95],
        ))
        .with(Shape::solid(
            Geom::Polygon(vec![(151.0, 10.0), (200.0, 10.0), (200.0, 130.0), (151.0, 130.0)]),
            [0.15, 0.30, 0.75],
        ))
}

/// The seam scenes, by name.
pub fn seam_scenes() -> [(&'static str, Scene); 2] {
    [("dark adjacent shapes", dark_adjacent()), ("blue and grey with a rim", blue_gray())]
}

/// Seams of the vectorization of `image` with `options`, at `scale`: as drawn, and with the
/// gap filler off.
///
/// # Panics
/// If the vectorization fails or writes an SVG that [`parse`] does not read.
pub fn measure_seams(image: &RgbaImage, options: &Options, scale: u32) -> (Seams, Seams) {
    let svg = |o: Options| -> Document {
        parse(&vectorize(image, &o).expect("vectorize").svg).expect("the engine's own SVG")
    };
    let cutout = svg(Options { stacking: Stacking::Cutout, fill_gaps: false, ..options.clone() });
    let drawn = svg(options.clone());
    let bare = svg(Options { fill_gaps: false, ..options.clone() });
    (seams(&drawn, &cutout, scale), seams(&bare, &cutout, scale))
}

/// Distance from `p` to the outline of `geom`.
pub fn distance_to_outline(geom: &Geom, p: Pt) -> f64 {
    let mut best = f64::MAX;
    for c in geom.contours(1e-3) {
        for (i, &a) in c.iter().enumerate() {
            let b = c[(i + 1) % c.len()];
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len2 = dx * dx + dy * dy;
            let t =
                if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let (qx, qy) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
            best = best.min((qx * qx + qy * qy).sqrt());
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edges::{EdgeConfig, detect};
    use crate::guide::{GuideKind, GuideStatus};
    use crate::synth::{degrade, quantize};
    use crate::{analysis, vectorize_traced};

    /// Crack edges by distance to the outlines of `shapes`: (near and real, near, far and real,
    /// far). Near: within 1 px; far: beyond 3 px.
    fn status_by_distance(cracks: &[(f32, f32, bool)], shapes: &[&Geom]) -> [usize; 4] {
        let mut out = [0; 4];
        for &(x, y, real) in cracks {
            let d = shapes
                .iter()
                .map(|g| distance_to_outline(g, (f64::from(x), f64::from(y))))
                .fold(f64::MAX, f64::min);
            if d <= 1.0 {
                out[0] += usize::from(real);
                out[1] += 1;
            } else if d > 3.0 {
                out[2] += usize::from(real);
                out[3] += 1;
            }
        }
        out
    }

    /// The scene as rendered, and blurred (0.7 px) with noise (2 codes).
    fn images(scene: &Scene) -> [RgbaImage; 2] {
        let planes = scene.render();
        let degraded = degrade::noise(&degrade::blur(&planes, 0.7), 2.0 / 255.0, 7);
        [scene.image(), quantize(&degraded)]
    }

    /// Run the scene; check the status of the crack edges and that the followed guides lie on
    /// the outlines of `shapes`.
    fn check(scene: &Scene, shapes: &[&Geom], options: &Options) {
        for image in images(scene) {
            check_image(&image, shapes, options);
        }
    }

    fn check_image(image: &RgbaImage, shapes: &[&Geom], options: &Options) {
        let (out, trace) = vectorize_traced(image, options, true, &mut || 0.0).expect("vectorize");
        let cracks = trace.association.cracks.as_ref().expect("asked for");
        let [near_real, near, far_real, far] = status_by_distance(cracks, shapes);
        assert!(far > 200, "the gradient must give band boundaries: {far}");
        assert!(near > 100, "{near}");
        assert!(near_real as f64 >= 0.95 * near as f64, "outline: {near_real} real of {near}");
        assert!(far_real as f64 <= 0.02 * far as f64, "bands: {far_real} real of {far}");
        // No geometry of the fitter on the bands: every followed guide is on an outline (its
        // key point is on the boundary; a symmetry or a repeat would be a whole shape).
        for g in &out.guides {
            if !matches!(g.status, GuideStatus::Followed | GuideStatus::Forced) {
                continue;
            }
            let d = shapes
                .iter()
                .map(|s| distance_to_outline(s, (f64::from(g.x), f64::from(g.y))))
                .fold(f64::MAX, f64::min);
            let on_frame = g.kind == GuideKind::Align;
            assert!(
                d <= 2.5 || on_frame,
                "{:?} guide at ({}, {}) is {d:.1} px from any outline",
                g.kind,
                g.x,
                g.y
            );
        }
        assert!(
            out.guides.iter().any(|g| g.status == GuideStatus::Followed),
            "the outlines still get geometry"
        );
    }

    #[test]
    fn a_gradient_background_gets_no_geometry_but_the_shape_on_it_does() {
        let scene = gradient_background();
        let shapes: Vec<&Geom> = scene.shapes[1..].iter().map(|s| &s.geom).collect();
        check(&scene, &shapes, &Options::default());
    }

    #[test]
    fn the_outline_of_a_gradient_filled_shape_keeps_its_geometry() {
        let scene = gradient_shapes();
        let shapes: Vec<&Geom> = scene.shapes.iter().map(|s| &s.geom).collect();
        check(&scene, &shapes, &Options::default());
    }

    #[test]
    fn the_gap_filler_hides_the_seams_of_shared_boundaries() {
        for (name, scene) in seam_scenes() {
            let image = scene.image();
            for scale in [1, 4] {
                let (drawn, bare) = measure_seams(&image, &Options::default(), scale);
                assert!(drawn.pixels > 100, "{name}: {drawn:?}");
                // §13.2: the excess colour error on shared boundaries stays under ΔE_min.
                assert!(drawn.mean < 0.02, "{name} at {scale}×: {drawn:?} (without the filler {bare:?})");
                assert!(
                    bare.mean > drawn.mean,
                    "{name} at {scale}×: the filler must help: {bare:?} {drawn:?}"
                );
            }
        }
    }

    /// Edge points within `tol` px of the flank line x = `x` (a vertical stroke), counted once
    /// per pixel row over rows `rows`, and the RMS of their offsets.
    fn flank(
        points: &crate::edges::EdgePoints,
        x: f64,
        rows: std::ops::Range<u32>,
        tol: f64,
    ) -> (usize, f64) {
        let (mut found, mut sum2) = (0, 0.0);
        for row in rows {
            let best = (0..points.len())
                .filter(|&i| points.y[i] >= f64::from(row) && points.y[i] < f64::from(row) + 1.0)
                .map(|i| points.x[i] - x)
                .filter(|d| d.abs() <= tol)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()));
            if let Some(d) = best {
                found += 1;
                sum2 += d * d;
            }
        }
        (found, (sum2 / found.max(1) as f64).sqrt())
    }

    #[test]
    fn strokes_of_three_and_four_pixels_are_found_as_edge_pairs() {
        // P2 found the ridge detector's recall collapsing from 2.5 to 4 px: there, the two
        // flanks must be edges of their own.
        for width in [3.0, 3.5, 4.0] {
            let (x0, x1) = (40.3, 40.3 + width);
            let scene = Scene::new(96, 96, [0.95, 0.94, 0.90]).with(Shape::solid(
                Geom::Stroke { from: (40.3 + width / 2.0, 8.0), to: (40.3 + width / 2.0, 88.0), width },
                [0.10, 0.12, 0.30],
            ));
            for (k, image) in images(&scene).iter().enumerate() {
                let (a, _) = analysis::analyze(image, &mut || 0.0);
                let (edges, _) = detect(image, &a, &EdgeConfig::default(), &mut || 0.0);
                for x in [x0, x1] {
                    let (found, rms) = flank(&edges.points, x, 16..80, 0.5);
                    let limit = if k == 0 { 0.08 } else { 0.15 };
                    assert!(
                        found >= 62 && rms < limit,
                        "width {width}, image {k}, flank {x}: {found}/64 rows, RMS {rms:.3}"
                    );
                }
            }
        }
    }
}
