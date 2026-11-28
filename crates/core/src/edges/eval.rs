//! Measurement of the edge detection against synthetic ground truth (docs/ALGORITHME.md §13.1):
//! scenes of separate shapes, distance of each detected point to the exact outlines, blur
//! error, recall, false points. Used by the tests, the calibration and `openvectorizer edges`.

use super::{EdgeConfig, Edges, FLAG_STROKE, Localizer, detect};
use crate::RgbaImage;
use crate::analysis::analyze;
use crate::num::math::sin_cos;
use crate::num::rng::Pcg32;
use crate::synth::degrade::{blur, noise};
use crate::synth::{Blend, Feature, Geom, Pt, Rgb, Scene, Shape, quantize};
use std::f64::consts::PI;

/// Flattening tolerance of the reference outlines (px).
const TOLERANCE: f64 = 1e-3;
/// A detected point farther than this from every outline is a false point.
pub const FALSE_DISTANCE: f64 = 1.5;
/// Cell of the lookup grid (px).
const CELL: f64 = 8.0;

/// Exact outlines of a scene, for distance queries.
#[derive(Debug, Clone)]
pub struct Truth {
    segments: Vec<(Pt, Pt)>,
    /// Segments by grid cell.
    grid: Vec<Vec<u32>>,
    gw: usize,
    gh: usize,
    /// Sharp corners (and tight fillets), with the radius around them left out of the
    /// accuracy measure: a blurred corner is not on its outline.
    pub corners: Vec<Pt>,
    /// Centre lines of the thin strokes: (from, to, width).
    pub strokes: Vec<(Pt, Pt, f64)>,
}

fn segment_distance(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (ex, ey) = (p.0 - a.0 - t * dx, p.1 - a.1 - t * dy);
    (ex * ex + ey * ey).sqrt()
}

impl Truth {
    pub fn of(scene: &Scene) -> Self {
        let (gw, gh) = (
            (f64::from(scene.width) / CELL).ceil() as usize + 1,
            (f64::from(scene.height) / CELL).ceil() as usize + 1,
        );
        let mut t = Truth {
            segments: Vec::new(),
            grid: vec![Vec::new(); gw * gh],
            gw,
            gh,
            corners: Vec::new(),
            strokes: Vec::new(),
        };
        for shape in &scene.shapes {
            for contour in shape.geom.contours(TOLERANCE) {
                for k in 0..contour.len() {
                    t.segments.push((contour[k], contour[(k + 1) % contour.len()]));
                }
            }
            for f in shape.geom.features() {
                if let Feature::Corner { vertex, radius, .. } = f
                    && radius < 4.0
                {
                    t.corners.push(vertex);
                }
            }
            if let Geom::Stroke { from, to, width } = shape.geom {
                t.strokes.push((from, to, width));
            }
        }
        // A segment is listed in every cell its bounding box touches, grown by the query reach.
        for (k, (a, b)) in t.segments.iter().enumerate() {
            let cell = |v: f64, n: usize| ((v / CELL).floor().max(0.0) as usize).min(n - 1);
            let (x0, x1) = (cell(a.0.min(b.0) - CELL, gw), cell(a.0.max(b.0) + CELL, gw));
            let (y0, y1) = (cell(a.1.min(b.1) - CELL, gh), cell(a.1.max(b.1) + CELL, gh));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    t.grid[y * gw + x].push(k as u32);
                }
            }
        }
        t
    }

    /// The same outlines with the thin strokes measured like any other shape.
    #[must_use]
    pub fn without_strokes(mut self) -> Self {
        self.strokes.clear();
        self
    }

    /// Distance from `p` to the nearest outline, up to the grid cell size (beyond: infinite).
    pub fn distance(&self, p: Pt) -> f64 {
        self.nearest(p).map_or(f64::INFINITY, |(d, _)| d)
    }

    /// Distance from `p` to the nearest outline and the nearest point on it.
    pub fn nearest(&self, p: Pt) -> Option<(f64, Pt)> {
        let cell = |v: f64, n: usize| ((v / CELL).floor().max(0.0) as usize).min(n - 1);
        let ids = &self.grid[cell(p.1, self.gh) * self.gw + cell(p.0, self.gw)];
        let mut best: Option<(f64, Pt)> = None;
        for &k in ids {
            let (a, b) = self.segments[k as usize];
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len2 = dx * dx + dy * dy;
            let t =
                if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let q = (a.0 + t * dx, a.1 + t * dy);
            let d = ((p.0 - q.0) * (p.0 - q.0) + (p.1 - q.1) * (p.1 - q.1)).sqrt();
            if best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, q));
            }
        }
        best
    }

    pub fn near_corner(&self, p: Pt, radius: f64) -> bool {
        self.corners.iter().any(|c| (c.0 - p.0) * (c.0 - p.0) + (c.1 - p.1) * (c.1 - p.1) < radius * radius)
    }

    /// Whether `p` is within `radius` of a thin stroke's centre line.
    pub fn near_stroke(&self, p: Pt, radius: f64) -> bool {
        self.strokes.iter().any(|&(a, b, w)| segment_distance(p, a, b) < 0.5 * w + radius)
    }

    /// Points along the outlines, about one per pixel.
    pub fn samples(&self) -> Vec<Pt> {
        let mut out = Vec::new();
        let mut carry = 0.0;
        for &(a, b) in &self.segments {
            let len = ((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1)).sqrt();
            let mut s = 1.0 - carry;
            while s <= len {
                let t = s / len;
                out.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
                s += 1.0;
            }
            carry = (carry + len) % 1.0;
        }
        out
    }
}

/// Accuracy of the detected edge points of one or several images.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Accuracy {
    /// Points measured (near an outline, away from corners and thin strokes).
    pub points: usize,
    sum_sq: f64,
    pub max: f64,
    /// Points farther than [`FALSE_DISTANCE`] from every outline.
    pub false_points: usize,
    /// Sum of the estimated blur and of its square over the measured points.
    blur_sum: f64,
    blur_sq: f64,
    /// Outline samples, and those with a detected point within [`FALSE_DISTANCE`].
    pub samples: usize,
    pub found: usize,
    /// Sum of the predicted variances (noise + systematic) of the measured points.
    var_sum: f64,
    /// Points by localiser.
    pub by_localizer: [usize; 3],
}

impl Accuracy {
    /// RMS distance to the outline (px).
    pub fn rms(&self) -> f64 {
        (self.sum_sq / self.points.max(1) as f64).sqrt()
    }

    /// Mean estimated blur (px).
    pub fn blur_mean(&self) -> f64 {
        self.blur_sum / self.points.max(1) as f64
    }

    /// RMS error of the estimated blur against `truth` (px).
    pub fn blur_rms(&self, truth: f64) -> f64 {
        let n = self.points.max(1) as f64;
        (self.blur_sq / n - 2.0 * truth * self.blur_sum / n + truth * truth).max(0.0).sqrt()
    }

    pub fn recall(&self) -> f64 {
        self.found as f64 / self.samples.max(1) as f64
    }

    /// RMS of the predicted standard deviations.
    pub fn predicted(&self) -> f64 {
        (self.var_sum / self.points.max(1) as f64).sqrt()
    }

    pub fn merge(&mut self, o: &Accuracy) {
        self.points += o.points;
        self.sum_sq += o.sum_sq;
        self.max = self.max.max(o.max);
        self.false_points += o.false_points;
        self.blur_sum += o.blur_sum;
        self.blur_sq += o.blur_sq;
        self.samples += o.samples;
        self.found += o.found;
        self.var_sum += o.var_sum;
        for k in 0..3 {
            self.by_localizer[k] += o.by_localizer[k];
        }
    }
}

/// Compare `edges` with the outlines of `truth`. Points within `corner_radius` of a sharp
/// corner, or on a thin stroke, are detected but not measured.
pub fn accuracy(edges: &Edges, truth: &Truth, corner_radius: f64) -> Accuracy {
    let mut acc = Accuracy::default();
    let p = &edges.points;
    for i in 0..p.len() {
        let pt = (p.x[i], p.y[i]);
        let d = truth.distance(pt);
        if d > FALSE_DISTANCE {
            acc.false_points += 1;
            continue;
        }
        if truth.near_corner(pt, corner_radius) || truth.near_stroke(pt, 2.0) || p.flags[i] & FLAG_STROKE != 0
        {
            continue;
        }
        acc.points += 1;
        acc.sum_sq += d * d;
        acc.max = acc.max.max(d);
        acc.blur_sum += f64::from(p.sigma_b[i]);
        acc.blur_sq += f64::from(p.sigma_b[i]) * f64::from(p.sigma_b[i]);
        acc.var_sum += p.variance(i);
        acc.by_localizer[p.localizer[i] as usize] += 1;
    }
    for s in truth.samples() {
        if truth.near_corner(s, corner_radius) || truth.near_stroke(s, 0.0) {
            continue;
        }
        acc.samples += 1;
        let near = (0..p.len())
            .any(|i| (p.x[i] - s.0).abs() <= FALSE_DISTANCE && (p.y[i] - s.1).abs() <= FALSE_DISTANCE);
        acc.found += usize::from(near);
    }
    acc
}

/// Accuracy of the detected ridges against the thin strokes of the scene: RMS distance of the
/// centres to the centre lines, RMS width error, and the share of the centre lines found.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RidgeAccuracy {
    pub points: usize,
    pub centre_rms: f64,
    pub width_rms: f64,
    pub recall: f64,
    /// Ridge points away from every stroke.
    pub false_points: usize,
}

pub fn ridge_accuracy(edges: &Edges, truth: &Truth) -> RidgeAccuracy {
    let r = &edges.ridges;
    let mut acc = RidgeAccuracy::default();
    let (mut c2, mut w2) = (0.0, 0.0);
    for i in 0..r.len() {
        let p = (r.x[i], r.y[i]);
        let best = truth
            .strokes
            .iter()
            .map(|&(a, b, w)| (segment_distance(p, a, b), a, b, w))
            .min_by(|x, y| x.0.total_cmp(&y.0));
        match best {
            Some((d, a, b, w)) if d <= FALSE_DISTANCE => {
                // Ends are rounded by the smoothing: leave out the last 3 px.
                let len = ((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1)).sqrt();
                let t = ((p.0 - a.0) * (b.0 - a.0) + (p.1 - a.1) * (b.1 - a.1)) / len;
                if t < 3.0 || t > len - 3.0 {
                    continue;
                }
                acc.points += 1;
                c2 += d * d;
                w2 += (f64::from(r.width[i]) - w) * (f64::from(r.width[i]) - w);
            }
            _ => acc.false_points += 1,
        }
    }
    let n = acc.points.max(1) as f64;
    acc.centre_rms = (c2 / n).sqrt();
    acc.width_rms = (w2 / n).sqrt();
    let (mut samples, mut found) = (0usize, 0usize);
    for &(a, b, _) in &truth.strokes {
        let len = ((b.0 - a.0) * (b.0 - a.0) + (b.1 - a.1) * (b.1 - a.1)).sqrt();
        let mut s = 3.0;
        while s <= len - 3.0 {
            let q = (a.0 + s / len * (b.0 - a.0), a.1 + s / len * (b.1 - a.1));
            samples += 1;
            found +=
                usize::from((0..r.len()).any(|i| (r.x[i] - q.0).abs() <= 1.0 && (r.y[i] - q.1).abs() <= 1.0));
            s += 1.0;
        }
    }
    acc.recall = found as f64 / samples.max(1) as f64;
    acc
}

/// What a measurement scene contains.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Content {
    /// A polygon, a circle, an ellipse and a polygon with rounded corners, apart.
    Shapes,
    /// One convex polygon filling most of the image: straight edges of every direction.
    Polygon,
    /// One circle of random radius.
    Circle,
    /// One circle of the given radius (px).
    Disc(f64),
    /// Straight strokes of the given width (px), apart.
    Strokes(f64),
}

/// Smallest and largest sRGB distance between a shape and the background.
pub const CONTRAST: (f64, f64) = (0.35, 0.9);

fn colours(rng: &mut Pcg32) -> (Rgb, Rgb) {
    loop {
        let a: Rgb = [rng.next_f64(), rng.next_f64(), rng.next_f64()];
        let b: Rgb = [rng.next_f64(), rng.next_f64(), rng.next_f64()];
        let d = (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f64>().sqrt();
        if (CONTRAST.0..=CONTRAST.1).contains(&d) {
            return (a, b);
        }
    }
}

/// A measurement scene of side `size`, fully determined by `seed`.
pub fn scene(seed: u64, size: u32, content: Content, blend: Blend) -> Scene {
    let mut rng = Pcg32::new(seed, 0x0065_6467_6573);
    let (bg, fg) = colours(&mut rng);
    let mut scene = Scene::new(size, size, bg);
    scene.blend = blend;
    let s = f64::from(size);
    let fill = |rng: &mut Pcg32| {
        // Same background for all: each shape takes a colour of its own at a valid distance.
        loop {
            let c: Rgb = [rng.next_f64(), rng.next_f64(), rng.next_f64()];
            let d = (0..3).map(|i| (c[i] - bg[i]) * (c[i] - bg[i])).sum::<f64>().sqrt();
            if (CONTRAST.0..=CONTRAST.1).contains(&d) {
                return c;
            }
        }
    };
    match content {
        Content::Polygon => {
            let n = 5 + rng.below(3);
            let start = rng.range(0.0, 2.0 * PI);
            let c = (0.5 * s + rng.range(-1.0, 1.0), 0.5 * s + rng.range(-1.0, 1.0));
            let vertices = (0..n)
                .map(|k| {
                    let a = start + 2.0 * PI * (f64::from(k) + rng.range(-0.15, 0.15)) / f64::from(n);
                    let (sn, cs) = sin_cos(a);
                    let r = rng.range(0.36, 0.44) * s;
                    (c.0 + r * cs, c.1 + r * sn)
                })
                .collect();
            scene.shapes.push(Shape::solid(Geom::Polygon(vertices), fg));
        }
        Content::Disc(r) => {
            let center = (0.5 * s + rng.range(-1.0, 1.0), 0.5 * s + rng.range(-1.0, 1.0));
            scene.shapes.push(Shape::solid(Geom::Circle { center, r }, fg));
        }
        Content::Circle => {
            let r = rng.range(0.12, 0.38) * s;
            let center = (0.5 * s + rng.range(-1.0, 1.0), 0.5 * s + rng.range(-1.0, 1.0));
            scene.shapes.push(Shape::solid(Geom::Circle { center, r }, fg));
        }
        Content::Shapes => {
            let cell = 0.5 * s;
            let r = 0.36 * cell;
            let centre = |k: u32, rng: &mut Pcg32| {
                (
                    (f64::from(k % 2) + 0.5) * cell + rng.range(-0.04, 0.04) * cell,
                    (f64::from(k / 2) + 0.5) * cell + rng.range(-0.04, 0.04) * cell,
                )
            };
            let polygon = |rng: &mut Pcg32, c: Pt| -> Vec<Pt> {
                let n = 3 + rng.below(4);
                let start = rng.range(0.0, 2.0 * PI);
                (0..n)
                    .map(|k| {
                        let a = start + 2.0 * PI * (f64::from(k) + rng.range(-0.2, 0.2)) / f64::from(n);
                        let rr = rng.range(0.75 * r, r);
                        let (sn, cs) = sin_cos(a);
                        (c.0 + rr * cs, c.1 + rr * sn)
                    })
                    .collect()
            };
            let c0 = centre(0, &mut rng);
            let p0 = polygon(&mut rng, c0);
            scene.shapes.push(Shape::solid(Geom::Polygon(p0), fill(&mut rng)));
            let c1 = centre(1, &mut rng);
            scene
                .shapes
                .push(Shape::solid(Geom::Circle { center: c1, r: rng.range(0.5 * r, r) }, fill(&mut rng)));
            let c2 = centre(2, &mut rng);
            let (a, b, angle) = (r, r * rng.range(0.45, 0.9), rng.range(0.0, PI));
            scene.shapes.push(Shape::solid(Geom::Ellipse { center: c2, a, b, angle }, fill(&mut rng)));
            let c3 = centre(3, &mut rng);
            let vertices = polygon(&mut rng, c3);
            let radii = vertices.iter().map(|_| rng.range(0.15 * r, 0.3 * r)).collect();
            scene.shapes.push(Shape::solid(Geom::Rounded { vertices, radii }, fill(&mut rng)));
        }
        Content::Strokes(width) => {
            let cell = 0.5 * s;
            for k in 0..4u32 {
                let c = ((f64::from(k % 2) + 0.5) * cell, (f64::from(k / 2) + 0.5) * cell);
                let (sn, cs) = sin_cos(rng.range(0.0, PI));
                let half = rng.range(0.25, 0.36) * cell;
                let off = (rng.range(-0.5, 0.5), rng.range(-0.5, 0.5));
                scene.shapes.push(Shape::solid(
                    Geom::Stroke {
                        from: (c.0 + off.0 - half * cs, c.1 + off.1 - half * sn),
                        to: (c.0 + off.0 + half * cs, c.1 + off.1 + half * sn),
                        width,
                    },
                    fill(&mut rng),
                ));
            }
        }
    }
    scene
}

/// Degradations of a rendered scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Degradation {
    /// Gaussian blur `σ_b` (px).
    pub blur: f64,
    /// Signal-to-noise ratio in dB of the weakest edge (20·log₁₀(contrast/σ)), or `None`.
    pub snr_db: Option<f64>,
}

impl Degradation {
    pub const NONE: Degradation = Degradation { blur: 0.0, snr_db: None };
}

/// Standard deviation of white noise giving `snr_db` on an edge of sRGB contrast `contrast`.
pub fn noise_sigma(contrast: f64, snr_db: f64) -> f64 {
    contrast / crate::num::math::pow(10.0, snr_db / 20.0)
}

/// Smallest sRGB distance between a shape of `scene` and its background.
pub fn weakest_contrast(scene: &Scene) -> f64 {
    scene
        .shapes
        .iter()
        .map(|s| match &s.fill {
            crate::synth::Fill::Solid(c) => (0..3)
                .map(|i| (c[i] - scene.background[i]) * (c[i] - scene.background[i]))
                .sum::<f64>()
                .sqrt(),
            crate::synth::Fill::Linear { .. } => f64::INFINITY,
        })
        .fold(f64::INFINITY, f64::min)
}

/// Render `scene` with the degradation, to 8 bits.
pub fn render(scene: &Scene, degradation: Degradation, seed: u64) -> RgbaImage {
    let mut planes = blur(&scene.render(), degradation.blur);
    if let Some(db) = degradation.snr_db {
        planes = noise(&planes, noise_sigma(weakest_contrast(scene), db), seed);
    }
    quantize(&planes)
}

/// Stages A to C on `image`.
pub fn run(image: &RgbaImage, config: &EdgeConfig) -> Edges {
    let mut clock = || 0.0;
    let (analysis, _) = analyze(image, &mut clock);
    detect(image, &analysis, config, &mut clock).0
}

/// Radius around sharp corners left out of the accuracy measure for blur `sigma_b`.
pub fn corner_radius(sigma_b: f64) -> f64 {
    4.0 + 2.5 * sigma_b
}

/// Accuracy over `count` scenes of `content` starting at `seed`.
pub fn measure(
    seed: u64,
    count: u32,
    size: u32,
    content: Content,
    degradation: Degradation,
    config: &EdgeConfig,
) -> Accuracy {
    let mut total = Accuracy::default();
    for k in 0..u64::from(count) {
        let sc = scene(seed + k, size, content, Blend::Srgb);
        let image = render(&sc, degradation, seed + k);
        let edges = run(&image, config);
        total.merge(&accuracy(&edges, &Truth::of(&sc), corner_radius(degradation.blur)));
    }
    total
}

/// Number of points located by `l` in `edges`.
pub fn count_localizer(edges: &Edges, l: Localizer) -> usize {
    edges.points.localizer.iter().filter(|&&x| x == l).count()
}
