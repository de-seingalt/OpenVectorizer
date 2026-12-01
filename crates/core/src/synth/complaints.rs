//! Scenes of the complaint suite (docs/ALGORITHME.md §13.2): gradients and seams (phase P3);
//! interrupted lines, circles cut by bands and small details (phase P5a). Shared by the tests
//! and by `openvectorizer seams` / `openvectorizer complaints`.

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

/// Slope and intercept of the line of [`interrupted_line`]: y = 62.3 + 0.1483 x.
pub const CUT_LINE: (f64, f64) = (35.6 / 240.0, 62.3);
/// Centres (on the line) and radius of the discs that cut it.
pub const CUT_DISCS: [f64; 3] = [60.4, 120.2, 180.7];
pub const CUT_DISC_R: f64 = 11.0;

/// « Lignes interrompues » (§13.2): a dark half-plane under a slanted line, cut by three red
/// discs sitting on it. The four pieces of the line must be one shared line.
pub fn interrupted_line() -> Scene {
    let (a, b) = CUT_LINE;
    let y = |x: f64| b + a * x;
    let mut scene = Scene::new(240, 160, [0.97, 0.96, 0.93]).with(Shape::solid(
        Geom::Polygon(vec![(0.0, y(0.0)), (240.0, y(240.0)), (240.0, 160.0), (0.0, 160.0)]),
        [0.10, 0.16, 0.38],
    ));
    for &x in &CUT_DISCS {
        scene =
            scene.with(Shape::solid(Geom::Circle { center: (x, y(x)), r: CUT_DISC_R }, [0.85, 0.15, 0.12]));
    }
    scene
}

/// Centre and radius of the disc of [`cut_circle`], and the x ranges of its bands.
pub const CUT_CIRCLE: ((f64, f64), f64) = ((120.3, 100.4), 70.2);
pub const CUT_BANDS: [(f64, f64); 3] = [(78.0, 87.0), (115.5, 124.5), (153.0, 162.0)];

/// « Ellipse non suivie » (§13.2): an orange disc cut by three vertical bands of the
/// background colour. All the arcs between the bands must follow one circle.
pub fn cut_circle() -> Scene {
    let ((cx, cy), r) = CUT_CIRCLE;
    let background = [0.97, 0.96, 0.93];
    let mut scene = Scene::new(240, 200, background)
        .with(Shape::solid(Geom::Circle { center: (cx, cy), r }, [0.95, 0.55, 0.10]));
    for &(x0, x1) in &CUT_BANDS {
        scene = scene.with(Shape::solid(
            Geom::Polygon(vec![(x0, 0.0), (x1, 0.0), (x1, 200.0), (x0, 200.0)]),
            background,
        ));
    }
    scene
}

/// The quadrilateral of [`notched`] (no symmetry: the symmetrization of the legacy fitter would
/// average the notch away), its top side from the first to the second vertex, and the notch's
/// centre and width on that side.
pub const NOTCH_QUAD: [(f64, f64); 4] = [(30.4, 40.3), (230.6, 40.3), (219.1, 180.2), (47.7, 166.4)];
pub const NOTCH_AT: f64 = 120.3;
pub const NOTCH_WIDTH: f64 = 10.0;

/// Perception scale of the notched shape for the Scale setting `scale` (§3.5; the background
/// around it has a larger one).
pub fn notch_tau(scale: f32) -> f64 {
    let q = NOTCH_QUAD;
    let mut area = 0.0;
    let mut perimeter = 0.0;
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        area += 0.5 * (a.0 * b.1 - b.0 * a.1);
        perimeter += (crate::num::sq(b.0 - a.0) + crate::num::sq(b.1 - a.1)).sqrt();
    }
    let (w, h): (f64, f64) = (230.6 - 30.4, 180.2 - 40.3);
    crate::trace::criterion::tau_perc(f64::from(scale), (w * w + h * h).sqrt(), 2.0 * area.abs() / perimeter)
}

/// « Petit détail » (§13.2): a sharp dark quadrilateral with a notch of the given depth (px) in
/// the middle of its top side.
pub fn notched(depth: f64) -> Scene {
    let [p0, p1, p2, p3] = NOTCH_QUAD;
    let y0 = p0.1;
    let (a, b) = (NOTCH_AT - NOTCH_WIDTH / 2.0, NOTCH_AT + NOTCH_WIDTH / 2.0);
    Scene::new(260, 220, [0.97, 0.96, 0.93]).with(Shape::solid(
        Geom::Polygon(vec![p0, (a, y0), (a, y0 + depth), (b, y0 + depth), (b, y0), p1, p2, p3]),
        [0.12, 0.10, 0.14],
    ))
}

/// The symmetric trapezoid of [`notched_symmetric`] (about x = [`SYM_AXIS`]): top side from the
/// first to the second vertex; the notch is on the right half of that side.
pub const SYM_AXIS: f64 = 130.3;
pub const SYM_TRAPEZOID: [(f64, f64); 4] = [(60.3, 50.4), (200.3, 50.4), (230.3, 180.4), (30.3, 180.4)];
pub const SYM_NOTCH_AT: f64 = 165.3;

/// « Petit détail qui casse la symétrie » (§13.2): a sharp symmetric trapezoid with a notch of the
/// given depth (px) on the right half of its top side.
pub fn notched_symmetric(depth: f64) -> Scene {
    let [p0, p1, p2, p3] = SYM_TRAPEZOID;
    let y0 = p0.1;
    let (a, b) = (SYM_NOTCH_AT - NOTCH_WIDTH / 2.0, SYM_NOTCH_AT + NOTCH_WIDTH / 2.0);
    Scene::new(260, 230, [0.97, 0.96, 0.93]).with(Shape::solid(
        Geom::Polygon(vec![p0, (a, y0), (a, y0 + depth), (b, y0 + depth), (b, y0), p1, p2, p3]),
        [0.12, 0.10, 0.14],
    ))
}

/// Perception scale of the trapezoid of [`notched_symmetric`] for the Scale setting `scale`.
pub fn symmetric_tau(scale: f32) -> f64 {
    let q = SYM_TRAPEZOID;
    let (mut area, mut perimeter) = (0.0, 0.0);
    for i in 0..4 {
        let (a, b) = (q[i], q[(i + 1) % 4]);
        area += 0.5 * (a.0 * b.1 - b.0 * a.1);
        perimeter += (crate::num::sq(b.0 - a.0) + crate::num::sq(b.1 - a.1)).sqrt();
    }
    let (w, h): (f64, f64) = (230.3 - 30.3, 180.4 - 50.4);
    crate::trace::criterion::tau_perc(f64::from(scale), (w * w + h * h).sqrt(), 2.0 * area.abs() / perimeter)
}

/// « Symétrie »: the largest distance from the mirror image (about x = [`SYM_AXIS`]) of an output
/// outline point to the output outline, away from the notch and its mirror; and how far the
/// output goes into the notch (px below the top side).
pub fn symmetry_spread(svg: &str) -> (f64, f64) {
    let pts = outline_points(svg);
    let y0 = SYM_TRAPEZOID[0].1;
    let mirror_notch = 2.0 * SYM_AXIS - SYM_NOTCH_AT;
    let away = |x: f64| (x - SYM_NOTCH_AT).abs() > NOTCH_WIDTH && (x - mirror_notch).abs() > NOTCH_WIDTH;
    let mut worst: f64 = 0.0;
    let mut deepest: f64 = 0.0;
    for &(x, y) in &pts {
        if (y - y0).abs() <= 3.0 && (x - SYM_NOTCH_AT).abs() <= NOTCH_WIDTH / 2.0 - 1.5 {
            deepest = deepest.max(y - y0);
        }
        // The trapezoid only (the background's frame is not symmetric about the axis).
        let on_shape = |x: f64, y: f64| {
            (y0 - 4.0..=SYM_TRAPEZOID[2].1 - 4.0).contains(&y) && (20.0..=240.0).contains(&x)
        };
        if !away(x) || !on_shape(x, y) {
            continue;
        }
        let m = (2.0 * SYM_AXIS - x, y);
        let d = pts
            .iter()
            .filter(|q| (y0 - 4.0..=SYM_TRAPEZOID[2].1 + 4.0).contains(&q.1) && (20.0..=240.0).contains(&q.0))
            .map(|q| crate::num::sq(q.0 - m.0) + crate::num::sq(q.1 - m.1))
            .fold(f64::MAX, f64::min)
            .sqrt();
        worst = worst.max(d);
    }
    (worst, deepest)
}

/// « Simplification progressive » (§13.2): a logo-like scene with details of every size: a
/// badge whose outline carries notches and bumps from 0.3 to 4 px, holes, small dots.
pub fn detailed_logo() -> Scene {
    detailed_logo_in(Scene::new(260, 250, [0.97, 0.96, 0.93]), 0.0)
}

/// « Artefacts JPEG » (§13.2): coloured petals around a disc, to be saved as JPEG q50.
pub fn petals() -> Scene {
    let colours = [
        [0.85, 0.20, 0.25],
        [0.95, 0.60, 0.10],
        [0.90, 0.80, 0.15],
        [0.30, 0.65, 0.30],
        [0.20, 0.45, 0.80],
        [0.55, 0.30, 0.70],
    ];
    let (cx, cy) = (160.3, 150.4);
    let mut scene = Scene::new(320, 300, [0.97, 0.96, 0.93]);
    for (k, &c) in colours.iter().enumerate() {
        let a = std::f64::consts::TAU * k as f64 / colours.len() as f64;
        let (s, co) = crate::num::math::sin_cos(a);
        let center = (cx + 70.0 * co, cy + 70.0 * s);
        scene = scene.with(Shape::solid(Geom::Ellipse { center, a: 62.0, b: 30.0, angle: a }, c));
    }
    scene.with(Shape::solid(Geom::Circle { center: (cx, cy), r: 38.0 }, [0.35, 0.20, 0.10]))
}

/// Width of each half of the « adaptation locale » scene.
pub const HALF: u32 = 260;

/// « Adaptation locale » (§13.2): foliage in the left half — the level sets of a smooth random
/// field in three greens, irregular shapes without straight lines nor circles — and the
/// [`detailed_logo`] in the right half (moved by [`HALF`] px).
pub fn texture_and_logo() -> RgbaImage {
    let scene = detailed_logo_in(Scene::new(2 * HALF, 250, [0.97, 0.96, 0.93]), f64::from(HALF));
    let mut planes = scene.render();
    let mut rng = crate::num::rng::Pcg32::new(41, 7);
    // Sum of random bumps of 3 to 9 px.
    let bumps: Vec<(f64, f64, f64, f64)> = (0..700)
        .map(|_| {
            let (x, y) = (rng.range(-10.0, f64::from(HALF) + 10.0), rng.range(-10.0, 260.0));
            let s = rng.range(3.0, 9.0);
            (x, y, s, rng.range(-1.0, 1.0))
        })
        .collect();
    let field = |x: f64, y: f64| {
        bumps
            .iter()
            .filter(|b| (x - b.0).abs() < 3.0 * b.2 && (y - b.1).abs() < 3.0 * b.2)
            .map(|&(bx, by, s, a)| {
                a * crate::num::math::exp(-((x - bx) * (x - bx) + (y - by) * (y - by)) / (2.0 * s * s))
            })
            .sum::<f64>()
    };
    let greens = [[0.97, 0.96, 0.93], [0.35, 0.55, 0.20], [0.20, 0.42, 0.15], [0.10, 0.25, 0.08]];
    let level = |v: f64| match v {
        v if v < -0.25 => 0,
        v if v < 0.1 => 1,
        v if v < 0.45 => 2,
        _ => 3,
    };
    // 4 × 4 samples per pixel: anti-aliased level sets.
    for y in 0..scene.height {
        for x in 0..HALF {
            let mut c = [0.0; 3];
            for k in 0..16 {
                let (sx, sy) = (
                    f64::from(x) + (f64::from(k % 4) + 0.5) / 4.0,
                    f64::from(y) + (f64::from(k / 4) + 0.5) / 4.0,
                );
                let g = greens[level(field(sx, sy))];
                for i in 0..3 {
                    c[i] += g[i] / 16.0;
                }
            }
            for i in 0..3 {
                planes[i].set(x, y, c[i]);
            }
        }
    }
    crate::synth::quantize(&planes)
}

/// The [`texture_and_logo`] scene without its texture.
pub fn logo_right() -> RgbaImage {
    detailed_logo_in(Scene::new(2 * HALF, 250, [0.97, 0.96, 0.93]), f64::from(HALF)).image()
}

/// The badge of [`detailed_logo`] painted over `scene`, moved by `dx` px.
fn detailed_logo_in(scene: Scene, dx: f64) -> Scene {
    let mut outline = Vec::new();
    let (cx, cy, r) = (128.3 + dx, 120.2, 90.0);
    // A dodecagon with a detail of growing size in the middle of each side.
    let n = 12;
    for k in 0..n {
        let a0 = std::f64::consts::TAU * f64::from(k) / f64::from(n);
        let a1 = std::f64::consts::TAU * f64::from(k + 1) / f64::from(n);
        let p = (cx + r * crate::num::math::cos(a0), cy + r * crate::num::math::sin(a0));
        let q = (cx + r * crate::num::math::cos(a1), cy + r * crate::num::math::sin(a1));
        outline.push(p);
        let depth = 0.3 + 3.7 * f64::from(k) / f64::from(n - 1) * if k % 2 == 0 { 1.0 } else { -1.0 };
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let len = (dx * dx + dy * dy).sqrt();
        let (ux, uy) = (dx / len, dy / len);
        // Inward normal (the polygon turns counter-clockwise in image coordinates' sense).
        let (nx, ny) = (-uy, ux);
        let mid = (p.0 + 0.5 * dx, p.1 + 0.5 * dy);
        let w = 3.0 + f64::from(k) * 0.5;
        let at = |t: f64, d: f64| (mid.0 + ux * t + nx * d, mid.1 + uy * t + ny * d);
        outline.extend([at(-w, 0.0), at(-w, depth), at(w, depth), at(w, 0.0)]);
    }
    let mut scene = scene.with(Shape::solid(Geom::Polygon(outline), [0.10, 0.25, 0.55]));
    // Inner marks: a ring, bars and dots of decreasing size.
    scene = scene.with(Shape::solid(Geom::Circle { center: (cx, cy), r: 40.0 }, [0.95, 0.80, 0.20]));
    scene = scene.with(Shape::solid(Geom::Circle { center: (cx, cy), r: 30.0 }, [0.10, 0.25, 0.55]));
    for (i, size) in [6.0, 4.0, 3.0, 2.0, 1.5].iter().enumerate() {
        let x = 70.3 + dx + 25.0 * i as f64;
        scene = scene.with(Shape::solid(Geom::Circle { center: (x, 190.4), r: *size }, [0.97, 0.96, 0.93]));
    }
    scene
}

/// « Petit élément voisin d'une grande forme » (§13.2): the dot of an « i » (radius
/// [`DOT_R`]) 2 px from a large disc of the same colour.
pub const DOT: Pt = (183.4, 120.3);
pub const DOT_R: f64 = 2.5;
pub fn dot_near_disc() -> Scene {
    let ink = [0.12, 0.10, 0.14];
    Scene::new(220, 240, [0.97, 0.96, 0.93])
        .with(Shape::solid(Geom::Circle { center: (100.2, 120.3), r: DOT.0 - DOT_R - 2.0 - 100.2 }, ink))
        .with(Shape::solid(Geom::Circle { center: DOT, r: DOT_R }, ink))
        // The stem of the « i », 4 px below the dot.
        .with(Shape::solid(
            Geom::Polygon(vec![(181.4, 126.8), (185.4, 126.8), (185.4, 150.8), (181.4, 150.8)]),
            ink,
        ))
}

/// The filled paths of an SVG all of whose outline lies within `reach` of `c`, and the area they
/// enclose.
///
/// # Panics
/// If the SVG is not of the engine's form.
pub fn paths_within(svg: &str, c: Pt, reach: f64) -> (usize, f64) {
    let doc = parse(svg).expect("the engine's own SVG");
    let (mut n, mut area) = (0, 0.0);
    for p in doc.paths.iter().filter(|p| p.stroke.is_none()) {
        let inside = p
            .contours
            .iter()
            .flatten()
            .all(|q| crate::num::sq(q.0 - c.0) + crate::num::sq(q.1 - c.1) <= reach * reach);
        if inside && !p.contours.is_empty() {
            n += 1;
            for k in &p.contours {
                let a: f64 = (0..k.len())
                    .map(|i| k[i].0 * k[(i + 1) % k.len()].1 - k[(i + 1) % k.len()].0 * k[i].1)
                    .sum();
                area += 0.5 * a.abs();
            }
        }
    }
    (n, area)
}

/// « Formes fines »: a grey rule of 1 px between white and black, and a white–black edge whose
/// anti-aliasing passes through the same grey (a blend band, not a rule).
pub fn rule_and_blend() -> Scene {
    let grey = [0.5, 0.5, 0.5];
    Scene::new(160, 120, [1.0; 3])
        .with(Shape::solid(
            Geom::Polygon(vec![(80.0, 0.0), (160.0, 0.0), (160.0, 60.0), (80.0, 60.0)]),
            [0.0; 3],
        ))
        .with(Shape::solid(Geom::Polygon(vec![(79.0, 0.0), (80.0, 0.0), (80.0, 60.0), (79.0, 60.0)]), grey))
        // Below: a black slanted shape on white, and a grey patch that puts grey in the palette.
        .with(Shape::solid(
            Geom::Polygon(vec![(70.0, 70.0), (160.0, 70.0), (160.0, 120.0), (85.0, 120.0)]),
            [0.0; 3],
        ))
        .with(Shape::solid(
            Geom::Polygon(vec![(10.0, 80.0), (40.0, 80.0), (40.0, 110.0), (10.0, 110.0)]),
            grey,
        ))
}

/// Points along the outlines of the filled paths of an SVG written by the engine (Béziers
/// flattened), every half pixel at most.
///
/// # Panics
/// If the SVG is not of the engine's form.
pub fn outline_points(svg: &str) -> Vec<Pt> {
    let doc = parse(svg).expect("the engine's own SVG");
    let mut out = Vec::new();
    for c in doc.paths.iter().filter(|p| p.stroke.is_none()).flat_map(|p| &p.contours) {
        for (i, &a) in c.iter().enumerate() {
            let b = c[(i + 1) % c.len()];
            let len = (crate::num::sq(b.0 - a.0) + crate::num::sq(b.1 - a.1)).sqrt();
            let k = (2.0 * len).ceil().max(1.0) as usize;
            for j in 0..k {
                let t = j as f64 / k as f64;
                out.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
            }
        }
    }
    out
}

/// « Lignes interrompues »: of the output outlines within 0.6 px of the line, away from the
/// discs and the frame, the largest distance to their common least-squares line, and how many
/// points there are.
pub fn interrupted_line_spread(svg: &str) -> (f64, usize) {
    let (a, b) = CUT_LINE;
    let n = (1.0 + a * a).sqrt();
    let near: Vec<crate::fit::P> = outline_points(svg)
        .into_iter()
        .filter(|&(x, y)| ((y - b - a * x) / n).abs() <= 0.6 && (4.0..=236.0).contains(&x))
        .filter(|&(x, _)| CUT_DISCS.iter().all(|&c| (x - c).abs() > CUT_DISC_R + 3.0))
        .map(|(x, y)| crate::fit::P::new(x, y))
        .collect();
    let Some((c, t)) = crate::fit::fit_line(&near) else { return (f64::INFINITY, 0) };
    let normal = crate::fit::P::new(-t.y, t.x);
    (near.iter().map(|&p| (p - c).dot(normal).abs()).fold(0.0, f64::max), near.len())
}

/// Distance (px) from the band edges within which the arcs meet the bands (the corners there).
const CORNER_ZONE: f64 = 7.0;

/// « Ellipse non suivie »: of the output outlines within 0.8 px of the circle, at least
/// [`CORNER_ZONE`] from the bands, the largest distance to their common least-squares circle, and how many
/// points there are.
pub fn cut_circle_spread(svg: &str) -> (f64, usize) {
    let ((cx, cy), r) = CUT_CIRCLE;
    let near: Vec<crate::fit::P> = outline_points(svg)
        .into_iter()
        .filter(|&(x, y)| ((crate::num::sq(x - cx) + crate::num::sq(y - cy)).sqrt() - r).abs() <= 0.8)
        .filter(|&(x, _)| CUT_BANDS.iter().all(|&(x0, x1)| x < x0 - CORNER_ZONE || x > x1 + CORNER_ZONE))
        .map(|(x, y)| crate::fit::P::new(x, y))
        .collect();
    let Some((c, rr)) = crate::shape::fit_circle(&near) else { return (f64::INFINITY, 0) };
    (near.iter().map(|&p| ((p - c).len() - rr).abs()).fold(0.0, f64::max), near.len())
}

/// « Petit détail »: how far the output goes into the notch (px below the top side, at the
/// notch's middle), and the largest distance of the output vertices along the top side to that
/// side, away from the notch and the corners.
pub fn notch_depth(svg: &str) -> (f64, f64) {
    let [(x0, y0), (x1, _), _, _] = NOTCH_QUAD;
    let verts = outline_points(svg);
    let mut deepest: f64 = 0.0;
    let mut side: f64 = 0.0;
    for &(x, y) in &verts {
        if (y - y0).abs() > 3.0 || x < x0 + 3.0 || x > x1 - 3.0 {
            continue;
        }
        if (x - NOTCH_AT).abs() <= NOTCH_WIDTH / 2.0 - 1.5 {
            deepest = deepest.max(y - y0);
        } else if (x - NOTCH_AT).abs() > NOTCH_WIDTH / 2.0 + 3.0 {
            side = side.max((y - y0).abs());
        }
    }
    (deepest, side)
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

    /// The vectorization of `image` with the segmented tracer (phase P5a) or the legacy one.
    fn traced(image: &RgbaImage, segmented: bool, scale: f32) -> String {
        let mut options = Options { scale, ..Options::default() };
        options.experimental.tracer =
            if segmented { crate::Tracer::Segmented } else { crate::Tracer::Legacy };
        vectorize(image, &options).expect("vectorize").svg
    }

    #[test]
    fn the_pieces_of_an_interrupted_line_share_one_line() {
        // §13.2 « lignes interrompues »: one shared line (spread < 0.1 px).
        for (k, image) in images(&interrupted_line()).iter().enumerate() {
            let legacy = interrupted_line_spread(&traced(image, false, 0.3));
            let (spread, count) = interrupted_line_spread(&traced(image, true, 0.3));
            eprintln!("interrupted line, image {k}: {spread:.3} px ({count}), legacy {legacy:?}");
            assert!(
                count >= 8 && spread < 0.1,
                "image {k}: spread {spread:.3} px over {count} vertices (legacy {legacy:?})"
            );
        }
    }

    #[test]
    fn the_arcs_of_a_cut_circle_follow_one_circle() {
        // §13.2 « ellipse non suivie »: one circle shared by all the pieces (0.1 px).
        for (k, image) in images(&cut_circle()).iter().enumerate() {
            let legacy = cut_circle_spread(&traced(image, false, 0.3));
            let (spread, count) = cut_circle_spread(&traced(image, true, 0.3));
            eprintln!("cut circle, image {k}: {spread:.3} px ({count}), legacy {legacy:?}");
            assert!(
                count >= 16 && spread < 0.1,
                "image {k}: spread {spread:.3} px over {count} vertices (legacy {legacy:?})"
            );
        }
    }

    #[test]
    fn a_notch_under_the_perception_scale_is_bridged_and_a_deeper_one_kept() {
        // §13.2 « petit détail », on a sharp shape: 0.5 τ_perc is not drawn, 2 τ_perc is kept, and
        // so is a notch of 3 px, without tilting the side next to it. In P5a the 2 τ_perc notch was
        // bridged (a line that ended at the notch tilted to take it within the dead zone, at its
        // least-squares parameters); the robust refit of P5b keeps it.
        let scale = 1.0;
        let tau = notch_tau(scale);
        assert!(tau > 0.5, "τ = {tau}");
        for (depth, kept) in [(0.5 * tau, false), (2.0 * tau, true), (3.0, true)] {
            let image = notched(depth).image();
            let legacy = notch_depth(&traced(&image, false, scale));
            let (drawn, side) = notch_depth(&traced(&image, true, scale));
            eprintln!(
                "notch {depth:.2} px (τ {tau:.2}): drawn {drawn:.3}, side {side:.3}, legacy {legacy:?}"
            );
            let ok = side < 0.15 && if kept { drawn > 0.75 * depth } else { drawn < 0.15 };
            assert!(ok, "notch {depth:.2} px: drawn {drawn:.3}, side {side:.3} (legacy {legacy:?})");
        }
    }

    #[test]
    fn a_notch_under_the_perception_scale_does_not_break_a_symmetry() {
        // §13.2 « petit détail qui casse la symétrie », on a sharp symmetric shape at Scale = 1:
        // a notch of 0.5 τ_perc leaves the shape symmetric (a followed symmetry guide, the outline
        // its own mirror image within 0.15 px) and is not drawn; one of 2 τ_perc is kept. (The
        // symmetric outline is the precision-weighted mean of the points and their images: half
        // the small notch goes to the other side, where the dead zone of stage G hides it; the
        // side through both stays a few hundredths of a pixel off its mirror image.)
        let scale = 1.0;
        let tau = symmetric_tau(scale);
        assert!(tau > 0.5, "τ = {tau}");
        for (depth, kept) in [(0.5 * tau, false), (2.0 * tau, true)] {
            let image = notched_symmetric(depth).image();
            let options = Options { scale, ..Options::default() };
            let out = vectorize(&image, &options).expect("vectorize");
            let followed = out
                .guides
                .iter()
                .any(|g| g.kind == GuideKind::Symmetry && matches!(g.status, GuideStatus::Followed));
            let (spread, drawn) = symmetry_spread(&out.svg);
            eprintln!(
                "symmetric shape, notch {depth:.2} px (τ {tau:.2}): symmetry {followed}, spread {spread:.3}, notch drawn {drawn:.3}"
            );
            if kept {
                assert!(drawn > 0.75 * depth, "notch {depth:.2} px drawn {drawn:.3}");
            } else {
                assert!(
                    followed && spread < 0.15 && drawn < 0.15,
                    "symmetry {followed}, spread {spread:.3}, notch {drawn:.3}"
                );
            }
        }
    }

    #[test]
    fn the_dot_of_an_i_next_to_a_large_disc_is_kept_at_every_scale() {
        // §13.2 « petit élément voisin »: the dot is one region of its own, of about its area, at
        // every Scale value, on the clean image and on a blurred noisy one.
        let truth = std::f64::consts::PI * DOT_R * DOT_R;
        for (k, image) in images(&dot_near_disc()).iter().enumerate() {
            for scale in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                let svg = vectorize(image, &Options { scale, ..Options::default() }).expect("vectorize").svg;
                let (n, area) = paths_within(&svg, DOT, DOT_R + 1.0);
                eprintln!("dot, image {k}, Scale {scale}: {n} path(s), area {area:.1} (exact {truth:.1})");
                assert!(
                    n == 1 && (area - truth).abs() < 0.35 * truth,
                    "image {k}, Scale {scale}: {n}, {area:.1}"
                );
            }
        }
    }

    #[test]
    fn a_grey_rule_is_kept_and_a_grey_blend_band_is_merged() {
        // §8.2 and §13.2 « formes fines »: the 1 px grey rule between white and black stays; the
        // grey that the blur of the slanted edge takes on goes to its two neighbours.
        let sharp = rule_and_blend().image();
        let blurred = quantize(&degrade::blur(&rule_and_blend().render(), 1.0));
        let grey_paths = |image: &RgbaImage, repair: bool| {
            let mut options = Options::default();
            options.experimental.repair = repair;
            let svg = vectorize(image, &options).expect("vectorize").svg;
            let doc = parse(&svg).expect("svg");
            let near =
                |q: &Pt, x0: f64, x1: f64, y0: f64, y1: f64| q.0 >= x0 && q.0 <= x1 && q.1 >= y0 && q.1 <= y1;
            let grey: Vec<&super::super::svg::Path> = doc
                .paths
                .iter()
                .filter(|p| p.stroke.is_none() && p.color.iter().all(|&c| (100..=160).contains(&c)))
                .collect();
            let rule =
                grey.iter().any(|p| p.contours.iter().flatten().all(|q| near(q, 77.0, 82.0, -1.0, 61.0)));
            let band = grey
                .iter()
                .filter(|p| p.contours.iter().flatten().all(|q| near(q, 65.0, 95.0, 68.0, 121.0)))
                .count();
            (rule, band)
        };
        let (rule, _) = grey_paths(&sharp, true);
        let (_, band) = grey_paths(&blurred, true);
        let (_, before) = grey_paths(&blurred, false);
        eprintln!("grey rule kept {rule}, blend bands {band} (without F′: {before})");
        assert!(rule && band == 0 && before > 0, "rule {rule}, bands {band} (without F′: {before})");
    }

    /// Followed guides left and right of [`HALF`].
    fn followed_by_half(out: &crate::Output) -> (usize, usize) {
        let followed = out.guides.iter().filter(|g| {
            matches!(g.status, crate::guide::GuideStatus::Followed | crate::guide::GuideStatus::Forced)
        });
        let left = followed.clone().filter(|g| g.x < HALF as f32).count();
        (left, followed.count() - left)
    }

    #[test]
    fn busy_parts_of_the_image_get_less_geometry() {
        // « Adaptation locale » (§13.2), with the local complexity of §12.2 (M10, off by default):
        // the followed guides per unit area on the foliage side are at most half those on the
        // logo side, whose result stays that of the logo alone (within 10 %).
        let mut options = Options::default();
        options.experimental.busy = true;
        let both = crate::vectorize(&texture_and_logo(), &options).expect("vectorize");
        let alone = crate::vectorize(&logo_right(), &options).expect("vectorize");
        let (left, right) = followed_by_half(&both);
        let (_, right_alone) = followed_by_half(&alone);
        assert!(2 * left <= right, "foliage {left}, logo {right}");
        assert!(right.abs_diff(right_alone) * 10 <= right_alone, "logo {right}, alone {right_alone}");
        // Without it, the foliage is drawn with lines, arcs and ellipses.
        let plain = crate::vectorize(&texture_and_logo(), &Options::default()).expect("vectorize");
        let (left_plain, _) = followed_by_half(&plain);
        assert!(left_plain > 10 * left.max(1), "{left_plain} against {left}");
    }

    #[test]
    fn nodes_decrease_as_the_scale_grows() {
        // §13.2 « simplification progressive »: the number of nodes falls with Scale (Spearman
        // rank correlation ≤ −0.9 over 0, 0.25, 0.5, 0.75, 1).
        let image = detailed_logo().image();
        let nodes: Vec<f64> = [0.0f32, 0.25, 0.5, 0.75, 1.0]
            .iter()
            .map(|&scale| {
                let svg = vectorize(&image, &Options { scale, ..Options::default() }).expect("vectorize").svg;
                // Path commands, as the benchmark counts them.
                svg.chars().filter(|c| matches!(c, 'M' | 'L' | 'C' | 'Z')).count() as f64
            })
            .collect();
        // Spearman: ranks of the nodes (ties averaged) against 0..5.
        let rank = |v: &[f64]| -> Vec<f64> {
            v.iter()
                .map(|x| {
                    let below = v.iter().filter(|y| *y < x).count() as f64;
                    let equal = v.iter().filter(|y| y.total_cmp(x).is_eq()).count() as f64;
                    below + (equal - 1.0) / 2.0
                })
                .collect()
        };
        let r = rank(&nodes);
        let mean = 2.0;
        let (mut cov, mut var_r, mut var_s) = (0.0, 0.0, 0.0);
        for (i, ri) in r.iter().enumerate() {
            let s = i as f64 - mean;
            cov += (ri - mean) * s;
            var_r += (ri - mean) * (ri - mean);
            var_s += s * s;
        }
        let rho = if var_r > 0.0 { cov / (var_r * var_s).sqrt() } else { 0.0 };
        eprintln!("nodes by Scale: {nodes:?}, Spearman {rho:.2}");
        assert!(rho <= -0.9, "nodes {nodes:?}, Spearman {rho:.2}");
    }
}
