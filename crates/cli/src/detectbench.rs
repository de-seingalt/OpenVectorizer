//! `openvectorizer detect`: measurement of the primitive detectors of stage D on synthetic
//! scenes with an exact ground truth (docs/ALGORITHM.md §13.1): segments, circles,
//! ellipses, false detections on images without structure, timings.

use std::time::Instant;

use anyhow::Result;
use openvectorizer_core::RgbaImage;
use openvectorizer_core::analysis::analyze;
use openvectorizer_core::detect::eval::{Accuracy, counts, measure, mismatches};
use openvectorizer_core::detect::{DetectConfig, Detections, detect};
use openvectorizer_core::edges::eval::{Content, scene};
use openvectorizer_core::edges::{EdgeConfig, detect as edges};
use openvectorizer_core::synth::Blend;
use openvectorizer_core::synth::random::{ALL_KINDS, scene as random_scene};
use openvectorizer_core::{Options, vectorize_traced};

use crate::edgebench::{
    CONDITIONS, Condition, EMPTY_KINDS, degrade, empty_image, megapixels, peak_rss_mb, through_jpeg,
};

/// Stage D on `image` as the engine runs it (the edges read the cleaned image under `--cleaned`).
fn run(image: &RgbaImage, config: &DetectConfig) -> Detections {
    let (cleaned, analysis) = crate::edgebench::reading(image);
    let edge_config = EdgeConfig::default();
    let (edge_config, config) = if cleaned.is_some() {
        let e = crate::edgebench::cleaned_config(&edge_config);
        let d = DetectConfig { tables: e.tables.clone(), ..config.clone() };
        (e, d)
    } else {
        (edge_config, config.clone())
    };
    let image = cleaned.as_ref().unwrap_or(image);
    let (e, _) = edges(image, &analysis, &edge_config, &mut || 0.0);
    detect(image, &analysis, &e, &config, &mut || 0.0).0
}

/// The default settings without the Preparation clean-up; under `--cleaned`, with it at
/// `--strength` (negative: the engine's own strength).
fn options() -> Options {
    let mut o = Options::default();
    let s = crate::edgebench::strength();
    if !crate::edgebench::CLEANED.load(std::sync::atomic::Ordering::Relaxed) {
        o.preprocessing.clean_strength = Some(0.0);
    } else if s >= 0.0 {
        o.preprocessing.clean_strength = Some(s);
    }
    o
}

/// The image and options the traced targets (G, I) read: with `--cleaned` and a negative
/// `--strength`, the input cleaned by the adaptive rule of docs/research/14-linear-chain.md and
/// the default options, as `eval --pre-clean auto` does; otherwise the input and `options()`.
fn traced_input(image: &RgbaImage) -> (Option<RgbaImage>, Options) {
    if crate::edgebench::CLEANED.load(std::sync::atomic::Ordering::Relaxed)
        && crate::edgebench::strength() < 0.0
    {
        let (prepared, options, _) = crate::bench::pre_clean(image, &Options::default(), -1.0, "detect");
        return (prepared, options);
    }
    (None, options())
}

fn conditions() -> Vec<Condition> {
    // sharp, 30 dB, 20 dB, blur 1, blur 2, JPEG q90, JPEG q50, JPEG q50 + blur 1, JPEG q30 + blur 1.
    [0, 2, 3, 5, 6, 8, 9, 10, 11].iter().map(|&k| CONDITIONS[k]).collect()
}

fn accuracy_table(scenes: u32, size: u32, config: &DetectConfig) -> Result<()> {
    println!(
        "\n{:<20} {:>12} {:>8} | {:>9} {:>8} {:>8} | {:>9} {:>8} {:>8} {:>7} | {:>12}",
        "condition",
        "segments",
        "ends px",
        "circles",
        "center",
        "radius",
        "ellipses",
        "center",
        "axes",
        "angle°",
        "extra s/a/t"
    );
    for c in conditions() {
        let mut total = Accuracy::default();
        for k in 0..u64::from(scenes) {
            let sc = scene(1 + k, size, Content::Shapes, Blend::Srgb);
            let image = degrade(&sc, c, 1 + k)?;
            total.merge(&measure(&run(&image, config), &sc));
        }
        let a = total;
        println!(
            "{:<20} {:>4}/{:<3} {:>3.0}% {:>8.3} | {:>3}/{:<3}  {:>8.3} {:>7.2}% | {:>3}/{:<3}  {:>8.3} {:>7.2}% {:>7.2} | {:>4}/{:>3}/{:>3}",
            c.name,
            a.segments_found,
            a.segments,
            100.0 * a.segment_recall(),
            a.end_rms(),
            a.circles_found,
            a.circles,
            a.circle_rms(),
            100.0 * a.circle_radius_error(),
            a.ellipses_found,
            a.ellipses,
            a.ellipse_rms(),
            100.0 * a.axes_error(),
            a.angle_error(),
            a.extra_segments,
            a.extra_conics,
            a.blobs,
        );
    }
    Ok(())
}

/// The primitives of a scene with their kind (0 line, 1 circular arc, 2 ellipse) and points along
/// them, away from their ends (§13.1 targets G).
fn primitives(sc: &openvectorizer_core::synth::Scene) -> Vec<(u8, Vec<(f64, f64)>)> {
    use openvectorizer_core::synth::geom::Geom;
    let along = |a: (f64, f64), b: (f64, f64), margin: f64| -> Vec<(f64, f64)> {
        let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
        let n = (len - 2.0 * margin).floor().max(0.0) as usize;
        (0..=n)
            .filter(|_| len > 2.0 * margin)
            .map(|k| {
                let t = (margin + k as f64) / len;
                (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
            })
            .collect()
    };
    let arc = |c: (f64, f64), r: f64, a0: f64, sweep: f64, rx: f64, angle: f64| -> Vec<(f64, f64)> {
        // Points every px of an arc of an ellipse (radii r, rx) from parameter a0 over sweep.
        let n = ((sweep.abs() * r.max(rx)).ceil() as usize).max(2);
        (0..=n)
            .map(|k| {
                let t = a0 + sweep * k as f64 / n as f64;
                let (u, v) = (rx * t.cos(), r * t.sin());
                (c.0 + u * angle.cos() - v * angle.sin(), c.1 + u * angle.sin() + v * angle.cos())
            })
            .collect()
    };
    let mut out = Vec::new();
    for shape in &sc.shapes {
        match &shape.geom {
            Geom::Polygon(v) => {
                for i in 0..v.len() {
                    out.push((0, along(v[i], v[(i + 1) % v.len()], 4.0)));
                }
            }
            Geom::Circle { center, r } => {
                out.push((1, arc(*center, *r, 0.0, std::f64::consts::TAU, *r, 0.0)));
            }
            Geom::Ellipse { center, a, b, angle } => {
                out.push((2, arc(*center, *b, 0.0, std::f64::consts::TAU, *a, *angle)));
            }
            Geom::Rounded { vertices: v, radii } => {
                let n = v.len();
                // Tangent points of each rounding: (on the incoming edge, on the outgoing one).
                let mut tangents = Vec::new();
                for i in 0..n {
                    let (p, q, r) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
                    let unit = |a: (f64, f64), b: (f64, f64)| {
                        let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
                        ((b.0 - a.0) / l, (b.1 - a.1) / l, l)
                    };
                    let (u1x, u1y, l1) = unit(q, p);
                    let (u2x, u2y, l2) = unit(q, r);
                    let theta = (u1x * u2x + u1y * u2y).clamp(-1.0, 1.0).acos();
                    let t = (radii[i] / (theta / 2.0).tan()).min(0.5 * l1.min(l2));
                    let rr = t * (theta / 2.0).tan();
                    let (a, b) = ((q.0 + u1x * t, q.1 + u1y * t), (q.0 + u2x * t, q.1 + u2y * t));
                    // Center on the bisector.
                    let (bx, by) = (u1x + u2x, u1y + u2y);
                    let bl = (bx * bx + by * by).sqrt();
                    let d = rr / (theta / 2.0).sin();
                    let c = (q.0 + bx / bl * d, q.1 + by / bl * d);
                    let (s0, s1) = ((a.1 - c.1).atan2(a.0 - c.0), (b.1 - c.1).atan2(b.0 - c.0));
                    let mut sweep = s1 - s0;
                    while sweep > std::f64::consts::PI {
                        sweep -= std::f64::consts::TAU;
                    }
                    while sweep < -std::f64::consts::PI {
                        sweep += std::f64::consts::TAU;
                    }
                    // Away from the tangent points by 1 px.
                    let m = (1.0 / rr).min(0.25 * sweep.abs()) * sweep.signum();
                    if rr >= 2.0 {
                        out.push((1, arc(c, rr, s0 + m, sweep - 2.0 * m, rr, 0.0)));
                    }
                    tangents.push((a, b));
                }
                for i in 0..n {
                    out.push((0, along(tangents[i].1, tangents[(i + 1) % n].0, 3.0)));
                }
            }
            _ => {}
        }
    }
    out.retain(|(_, p)| !p.is_empty());
    out
}

/// Targets G of §13.1: the primitives of the scenes drawn by a piece of the right kind (a line, a
/// circular arc, an elliptic arc; a whole circle or ellipse (`shape::fit_round`) counts for both) on
/// at least 80 % of their length.
fn g_table(scenes: u32, size: u32) -> Result<()> {
    println!("\nG targets (§13.1): primitives traced with the right type over at least 80% of their length");
    println!(
        "{:<20} {:>12} {:>12} {:>12} {:>12} {:>8}",
        "condition", "lines", "arcs", "ellipses", "total", "rate"
    );
    for c in conditions() {
        let mut found = [0u32; 3];
        let mut total = [0u32; 3];
        for k in 0..u64::from(scenes) {
            let sc = scene(1 + k, size, Content::Shapes, Blend::Srgb);
            let image = degrade(&sc, c, 1 + k)?;
            let (prepared, o) = traced_input(&image);
            let (_, trace) = vectorize_traced(prepared.as_ref().unwrap_or(&image), &o, true, &mut || 0.0)?;
            let log = trace.association.pieces_log.unwrap_or_default();
            for (kind, pts) in primitives(&sc) {
                let right = pts
                    .iter()
                    .filter(|p| {
                        let mut best = (f64::INFINITY, 255u8);
                        for (k, q, _) in &log {
                            for r in q {
                                let d = (r.0 - p.0).powi(2) + (r.1 - p.1).powi(2);
                                if d < best.0 {
                                    best = (d, *k);
                                }
                            }
                        }
                        best.0 <= 4.0 && (best.1 == kind || (best.1 == 4 && kind > 0))
                    })
                    .count();
                total[kind as usize] += 1;
                if right as f64 >= 0.8 * pts.len() as f64 {
                    found[kind as usize] += 1;
                }
            }
        }
        let rate = |i: usize| format!("{}/{}", found[i], total[i]);
        let all: (u32, u32) = (found.iter().sum(), total.iter().sum());
        println!(
            "{:<20} {:>12} {:>12} {:>12} {:>12} {:>7.1}%",
            c.name,
            rate(0),
            rate(1),
            rate(2),
            format!("{}/{}", all.0, all.1),
            100.0 * f64::from(all.0) / f64::from(all.1.max(1))
        );
    }
    Ok(())
}

/// A thin-structure scene (§13.1 targets F′, 256 px): six straight strokes of widths 0.75 to 4 px
/// in a 2 × 3 grid, at random angles, and a row of dots of diameters 2 to 8 px, dark on light.
fn thin_scene(seed: u64) -> (openvectorizer_core::synth::Scene, Vec<openvectorizer_core::synth::Geom>) {
    use openvectorizer_core::num::rng::Pcg32;
    use openvectorizer_core::synth::{Geom, Scene, Shape};
    let mut rng = Pcg32::new(seed, 41);
    let ink = [rng.range(0.05, 0.3), rng.range(0.05, 0.3), rng.range(0.05, 0.35)];
    let paper = [rng.range(0.85, 1.0), rng.range(0.85, 1.0), rng.range(0.8, 0.95)];
    let mut sc = Scene::new(256, 256, paper);
    let mut objects = Vec::new();
    for (k, width) in [0.75, 1.0, 1.5, 2.0, 3.0, 4.0].into_iter().enumerate() {
        let (cx, cy) = (
            64.0 + 128.0 * (k % 2) as f64 + rng.range(-3.0, 3.0),
            36.0 + 64.0 * (k / 2) as f64 + rng.range(-3.0, 3.0),
        );
        let a = rng.range(-0.5, 0.5);
        let (dx, dy) = (45.0 * a.cos(), 45.0 * a.sin());
        objects.push(Geom::Stroke { from: (cx - dx, cy - dy), to: (cx + dx, cy + dy), width });
    }
    for (k, d) in [2.0, 3.0, 4.0, 6.0, 8.0].into_iter().enumerate() {
        let c = (28.0 + 50.0 * k as f64 + rng.range(-2.0, 2.0), 226.0 + rng.range(-2.0, 2.0));
        objects.push(Geom::Circle { center: c, r: d / 2.0 });
    }
    for g in &objects {
        sc = sc.with(Shape::solid(g.clone(), ink));
    }
    (sc, objects)
}

/// Targets F′: each thin stroke and dot is one region of its own over its whole length, and the
/// width of the strokes (between their two flanks, in the middle 60 %) and the diameter of the dots
/// (from their area) as drawn.
#[allow(clippy::too_many_lines)] // one table: scenes, matching and the two measures
fn f_table(scenes: u32) -> Result<()> {
    use openvectorizer_core::synth::Geom;
    use openvectorizer_core::synth::complaints::distance_to_outline;
    use openvectorizer_core::synth::svg::parse;
    println!("\nF′ targets (§13.1): strokes of 0.75 to 4 px and dots of 2 to 8 px, one object = one region");
    println!(
        "{:<20} {:<10} {:>10} {:>10} {:>12} {:>12} {:>14}",
        "condition", "F′", "strokes", "dots", "rate", "width RMS", "diameter RMS"
    );
    for c in [CONDITIONS[0], CONDITIONS[10]] {
        for repair in [false, true] {
            let mut options = options();
            options.experimental.repair = repair;
            let (mut ok, mut total) = ([0u32; 2], [0u32; 2]);
            let mut found = [0u32; 11];
            let (mut wsum, mut wn, mut dsum, mut dn) = (0.0, 0u32, 0.0, 0u32);
            for k in 0..u64::from(scenes) {
                let (sc, objects) = thin_scene(1 + k);
                let image = degrade(&sc, c, 1 + k)?;
                let (out, _) = vectorize_traced(&image, &options, false, &mut || 0.0)?;
                let doc = parse(&out.svg).ok_or_else(|| anyhow::anyhow!("unreadable SVG"))?;
                // Paths of the strokes' color: nearer to it than to the background.
                let ink = if let openvectorizer_core::synth::Fill::Solid(c) = sc.shapes[0].fill {
                    c.map(|v| (v * 255.0).round() as i32)
                } else {
                    [0; 3]
                };
                let paper = sc.background.map(|v| (v * 255.0).round() as i32);
                let dense = |contours: &Vec<Vec<(f64, f64)>>| -> Vec<Vec<(f64, f64)>> {
                    contours
                        .iter()
                        .map(|c| {
                            let mut out = Vec::new();
                            for i in 0..c.len() {
                                let (a, b) = (c[i], c[(i + 1) % c.len()]);
                                let n = (2.0 * ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt())
                                    .ceil()
                                    .max(1.0) as usize;
                                for j in 0..n {
                                    let t = j as f64 / n as f64;
                                    out.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
                                }
                            }
                            out
                        })
                        .collect()
                };
                let paths: Vec<Vec<Vec<(f64, f64)>>> = doc
                    .paths
                    .iter()
                    .filter(|p| p.stroke.is_none())
                    .filter(|p| {
                        let d = |c: [i32; 3]| -> i32 {
                            (0..3).map(|i| (i32::from(p.color[i]) - c[i]).pow(2)).sum()
                        };
                        // Every region but the background (a faint stroke is drawn in a light
                        // tint of the ink, its rings in others).
                        d(paper) > d(ink) / 16 && d(paper) > 3 * 3 * 3
                    })
                    .map(|p| dense(&p.contours))
                    .collect();
                let touches = |g: &Geom, contours: &Vec<Vec<(f64, f64)>>| {
                    contours.iter().flatten().any(|&q| distance_to_outline(g, q) <= 1.0)
                };
                for (o, g) in objects.iter().enumerate() {
                    let dot = matches!(g, Geom::Circle { .. });
                    total[usize::from(dot)] += 1;
                    let mine: Vec<usize> = (0..paths.len()).filter(|&p| touches(g, &paths[p])).collect();
                    if mine.len() != 1 {
                        continue;
                    }
                    let p = &paths[mine[0]];
                    if objects.iter().enumerate().any(|(q, h)| q != o && touches(h, p)) {
                        continue;
                    }
                    match *g {
                        Geom::Stroke { from, to, width } => {
                            let len = ((to.0 - from.0).powi(2) + (to.1 - from.1).powi(2)).sqrt();
                            let (ux, uy) = ((to.0 - from.0) / len, (to.1 - from.1) / len);
                            // Whole length: the projections of the outline leave no gap over 2 px.
                            let mut along: Vec<f64> = p
                                .iter()
                                .flatten()
                                .map(|q| (q.0 - from.0) * ux + (q.1 - from.1) * uy)
                                .collect();
                            along.sort_by(f64::total_cmp);
                            let whole = along.first().is_some_and(|&a| a < 1.5)
                                && along.last().is_some_and(|&a| a > len - 1.5)
                                && along.windows(2).all(|w| w[1] - w[0] <= 2.0);
                            if !whole {
                                continue;
                            }
                            let (mut pos, mut np, mut neg, mut nn) = (0.0, 0u32, 0.0, 0u32);
                            for q in p.iter().flatten() {
                                let t = (q.0 - from.0) * ux + (q.1 - from.1) * uy;
                                if t < 0.2 * len || t > 0.8 * len {
                                    continue;
                                }
                                let d = -(q.0 - from.0) * uy + (q.1 - from.1) * ux;
                                if d >= 0.0 {
                                    pos += d;
                                    np += 1;
                                } else {
                                    neg += d;
                                    nn += 1;
                                }
                            }
                            if np > 0 && nn > 0 {
                                let drawn = pos / f64::from(np) - neg / f64::from(nn);
                                wsum += (drawn - width).powi(2);
                                wn += 1;
                            }
                        }
                        Geom::Circle { r, .. } => {
                            let area: f64 = p
                                .iter()
                                .map(|c| {
                                    (0..c.len())
                                        .map(|i| {
                                            let (a, b) = (c[i], c[(i + 1) % c.len()]);
                                            a.0 * b.1 - b.0 * a.1
                                        })
                                        .sum::<f64>()
                                        .abs()
                                        / 2.0
                                })
                                .sum();
                            let drawn = 2.0 * (area / std::f64::consts::PI).sqrt();
                            dsum += (drawn - 2.0 * r).powi(2);
                            dn += 1;
                        }
                        _ => {}
                    }
                    ok[usize::from(dot)] += 1;
                    found[o] += 1;
                }
            }
            let all = ok[0] + ok[1];
            println!(
                "{:<20} {:<10} {:>10} {:>10} {:>11.1}% {:>9.3} px {:>11.3} px",
                c.name,
                if repair { "with" } else { "without" },
                format!("{}/{}", ok[0], total[0]),
                format!("{}/{}", ok[1], total[1]),
                100.0 * f64::from(all) / f64::from((total[0] + total[1]).max(1)),
                (wsum / f64::from(wn.max(1))).sqrt(),
                (dsum / f64::from(dn.max(1))).sqrt()
            );
            println!(
                "{:<31} by size: strokes 0.75 / 1 / 1.5 / 2 / 3 / 4 px {:?}, dots 2 / 3 / 4 / 6 / 8 px {:?}",
                "",
                &found[..6],
                &found[6..]
            );
        }
    }
    Ok(())
}

/// An element of a relation scene: a polygon side (kind 0) or a circle (kind 1), its exact
/// parameters (line: angle; circle: center and radius) and points along it.
struct Element {
    kind: u8,
    exact: [f64; 3],
    pts: Vec<(f64, f64)>,
}

fn elements(sc: &openvectorizer_core::synth::Scene) -> Vec<Element> {
    use openvectorizer_core::synth::geom::Geom;
    let mut out = Vec::new();
    for shape in &sc.shapes {
        match &shape.geom {
            Geom::Polygon(v) => {
                for i in 0..v.len() {
                    let (a, b) = (v[i], v[(i + 1) % v.len()]);
                    let len = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
                    let n = (len - 8.0).floor().max(0.0) as usize;
                    let pts = (0..=n)
                        .map(|k| {
                            let t = (4.0 + k as f64) / len;
                            (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
                        })
                        .collect();
                    out.push(Element { kind: 0, exact: [0.0, 0.0, (b.1 - a.1).atan2(b.0 - a.0)], pts });
                }
            }
            Geom::Circle { center, r } => {
                let n = (std::f64::consts::TAU * r).ceil() as usize;
                let pts = (0..n)
                    .map(|k| {
                        let t = std::f64::consts::TAU * k as f64 / n as f64;
                        (center.0 + r * t.cos(), center.1 + r * t.sin())
                    })
                    .collect();
                out.push(Element { kind: 1, exact: [center.0, center.1, *r], pts });
            }
            _ => {}
        }
    }
    out
}

/// Targets I of §13.1 (stage I): on scenes with known relations (parallel and orthogonal sides,
/// sides on the axes, equal radii, concentric circles), the share of the true relations that the
/// output holds exactly, and the relations it holds between elements that have none.
fn i_table(scenes: u32, size: u32) -> Result<()> {
    let quarter = std::f64::consts::FRAC_PI_2;
    let modq = |a: f64| {
        let m = a.rem_euclid(quarter);
        m.min(quarter - m)
    };
    println!("\nI targets (§13.1): relations held exactly by the trace (true / false)");
    println!(
        "{:<20} {:>12} {:>12} {:>12} {:>12} {:>9} {:>12} {:>12}",
        "condition", "parallels", "axes", "radii", "centers", "rate", "false", "found"
    );
    for c in conditions() {
        // (true relations held, true relations), per type; false relations held, pairs without.
        let mut held = [0u32; 4];
        let mut total = [0u32; 4];
        let (mut false_held, mut false_total) = (0u32, 0u32);
        let (mut found, mut all) = (0u32, 0u32);
        for k in 0..u64::from(scenes) {
            let sc = openvectorizer_core::synth::random::relation_scene(100 + k, size);
            let image = degrade(&sc, c, 100 + k)?;
            let (prepared, o) = traced_input(&image);
            let (_, trace) = vectorize_traced(prepared.as_ref().unwrap_or(&image), &o, true, &mut || 0.0)?;
            let log = trace.association.pieces_log.unwrap_or_default();
            // Each element: the parameters of the piece of the right kind that draws most of it.
            let mut drawn: Vec<(u8, [f64; 3], [f64; 3])> = Vec::new();
            for e in elements(&sc) {
                all += 1;
                let mut votes = vec![0usize; log.len()];
                for p in &e.pts {
                    let mut best = (f64::INFINITY, usize::MAX);
                    for (i, (_, q, _)) in log.iter().enumerate() {
                        for r in q {
                            let d = (r.0 - p.0).powi(2) + (r.1 - p.1).powi(2);
                            if d < best.0 {
                                best = (d, i);
                            }
                        }
                    }
                    let kind = log[best.1].0;
                    if best.0 <= 4.0 && (kind == e.kind || (e.kind == 1 && kind == 4)) {
                        votes[best.1] += 1;
                    }
                }
                let Some((i, &v)) = votes.iter().enumerate().max_by_key(|x| (*x.1, std::cmp::Reverse(x.0)))
                else {
                    continue;
                };
                if v as f64 >= 0.5 * e.pts.len() as f64 {
                    found += 1;
                    drawn.push((e.kind, e.exact, log[i].2));
                }
            }
            for (a, x) in drawn.iter().enumerate() {
                if x.0 == 0 {
                    // On an axis (horizontal, vertical).
                    if modq(x.1[2]) < 1e-9 {
                        total[1] += 1;
                        held[1] += u32::from(modq(x.2[2]) < 1e-7);
                    }
                }
                for y in &drawn[a + 1..] {
                    if x.0 != y.0 {
                        continue;
                    }
                    let (truth, out, kind) = if x.0 == 0 {
                        (modq(x.1[2] - y.1[2]) < 1e-9, modq(x.2[2] - y.2[2]) < 1e-7, 0)
                    } else {
                        let same_r = (x.1[2] - y.1[2]).abs() < 1e-9;
                        let same_c = (x.1[0] - y.1[0]).abs() < 1e-9 && (x.1[1] - y.1[1]).abs() < 1e-9;
                        let out_r = (x.2[2] - y.2[2]).abs() < 1e-6;
                        let out_c = (x.2[0] - y.2[0]).abs() < 1e-6 && (x.2[1] - y.2[1]).abs() < 1e-6;
                        if same_c { (true, out_c, 3) } else { (same_r, out_r, 2) }
                    };
                    if truth {
                        total[kind] += 1;
                        held[kind] += u32::from(out);
                    } else {
                        false_total += 1;
                        false_held += u32::from(out);
                    }
                }
            }
        }
        let rate = |i: usize| format!("{}/{}", held[i], total[i]);
        let (h, t): (u32, u32) = (held.iter().sum(), total.iter().sum());
        println!(
            "{:<20} {:>12} {:>12} {:>12} {:>12} {:>8.1}% {:>12} {:>12}",
            c.name,
            rate(0),
            rate(1),
            rate(2),
            rate(3),
            100.0 * f64::from(h) / f64::from(t.max(1)),
            format!("{false_held}/{false_total}"),
            format!("{found}/{all}")
        );
    }
    Ok(())
}

fn false_table(config: &DetectConfig) -> Result<()> {
    const SIZE: u32 = 512;
    const IMAGES: u32 = 4;
    println!(
        "\n{:<38} {:>10} {:>10} {:>10} {:>10}",
        "image without structure (guides per MP)", "segments", "arcs", "blobs", "total"
    );
    let mut grand = 0usize;
    for kind in 0..EMPTY_KINDS {
        let mut c = [0usize; 3];
        let mut name = "";
        for k in 0..u64::from(IMAGES) {
            let (n, image) = empty_image(kind, SIZE, 7 + k)?;
            name = n;
            let found = counts(&run(&image, config));
            for (t, f) in c.iter_mut().zip(found) {
                *t += f;
            }
        }
        let mp = megapixels(IMAGES, SIZE);
        let total: usize = c.iter().sum();
        grand += total;
        println!(
            "{:<38} {:>10.1} {:>10.1} {:>10.1} {:>10.1}",
            name,
            c[0] as f64 / mp,
            c[1] as f64 / mp,
            c[2] as f64 / mp,
            total as f64 / mp
        );
    }
    println!("all images: {:.2} guides per MP", grand as f64 / megapixels(IMAGES * EMPTY_KINDS as u32, SIZE));
    Ok(())
}

fn timing_table(config: &DetectConfig) -> Result<()> {
    println!("\n1920 × 1080 image (2.07 MP), 60 shapes; times in ms, best of 3");
    let sc = random_scene(5, 1920, 1080, 60, &ALL_KINDS);
    let clean = sc.image();
    let compressed = through_jpeg(&clean, 60)?;
    for (name, image) in [("sharp", &clean), ("JPEG q60", &compressed)] {
        let mut clock = || 0.0;
        let (analysis, _) = analyze(image, &mut clock);
        let (e, _) = edges(image, &analysis, &EdgeConfig::default(), &mut clock);
        let mut best: Option<Vec<(&'static str, f64)>> = None;
        let mut summary = String::new();
        for _ in 0..3 {
            let start = Instant::now();
            let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
            let (d, t) = detect(image, &analysis, &e, config, &mut clock);
            if best.as_ref().is_none_or(|b| t.iter().map(|x| x.1).sum::<f64>() < b.iter().map(|x| x.1).sum())
            {
                best = Some(t);
            }
            let s = d.stats;
            summary = format!(
                "{} edge points; {} segments ({} grown, {} merges), {} arcs/circles/ellipses ({} groupings), {} blobs; {} pairwise tests{}",
                e.points.len(),
                s.segments,
                s.grown,
                s.fused,
                s.arcs,
                s.grouped,
                s.blobs,
                s.pair_tests,
                if s.capped { " (cap reached)" } else { "" }
            );
        }
        let t = best.unwrap_or_default();
        let stages: Vec<String> = t.iter().map(|(k, ms)| format!("{k} {ms:.1}")).collect();
        println!(
            "  {name}: stage D {} — total {:.1} ms\n    {summary}",
            stages.join(", "),
            t.iter().map(|x| x.1).sum::<f64>()
        );
    }
    // The whole vectorization, with the stage-D and tracing laps (best of 3).
    let before = peak_rss_mb();
    {
        let options = options();
        let mut best = f64::INFINITY;
        let (mut lap, mut tracing) = (0.0, 0.0);
        for _ in 0..3 {
            let start = Instant::now();
            let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
            let (out, trace) = vectorize_traced(&clean, &options, false, &mut clock)?;
            let total: f64 = trace.timings.iter().map(|t| t.1).sum();
            if total < best {
                best = total;
                lap =
                    trace.timings.iter().filter(|t| t.0 == "detect" || t.0 == "junctions").map(|t| t.1).sum();
                tracing = trace.timings.iter().filter(|t| t.0 == "tracing").map(|t| t.1).sum();
            }
            let _ = out;
        }
        println!(
            "  whole vectorization (sharp): {best:.0} ms, of which stage D {lap:.0} ms and tracing {tracing:.0} ms"
        );
    }
    if let (Some(a), Some(b)) = (before, peak_rss_mb()) {
        println!("  process peak resident memory: {b:.0} MB (before: {a:.0} MB)");
    }
    Ok(())
}

/// What the detectors miss on the scenes of condition `k` (debugging aid).
fn dump(k: usize, scenes: u32, size: u32, config: &DetectConfig) -> Result<()> {
    let c = conditions()[k];
    println!("{}", c.name);
    for s in 0..u64::from(scenes) {
        let sc = scene(1 + s, size, Content::Shapes, Blend::Srgb);
        let image = degrade(&sc, c, 1 + s)?;
        for line in mismatches(&run(&image, config), &sc) {
            println!("  scene {}: {line}", 1 + s);
        }
    }
    Ok(())
}

/// Stage D on image files: counts and timings (best of 3).
fn on_images(paths: &[std::path::PathBuf], config: &DetectConfig) -> Result<()> {
    for path in paths {
        let image = crate::bench::load_raster(path)?;
        let mut clock = || 0.0;
        let (analysis, _) = analyze(&image, &mut clock);
        let (e, _) = edges(&image, &analysis, &EdgeConfig::default(), &mut clock);
        let mut best: Option<(f64, String)> = None;
        for _ in 0..3 {
            let start = Instant::now();
            let mut clock = || start.elapsed().as_secs_f64() * 1000.0;
            let (d, t) = detect(&image, &analysis, &e, config, &mut clock);
            let total: f64 = t.iter().map(|x| x.1).sum();
            if best.as_ref().is_none_or(|b| total < b.0) {
                let stages: Vec<String> = t.iter().map(|(k, ms)| format!("{k} {ms:.1}")).collect();
                best = Some((total, format!("{}; {:?}", stages.join(", "), d.stats)));
            }
        }
        let (total, line) = best.unwrap_or_default();
        println!(
            "{} ({}×{}, {} points): {total:.0} ms — {line}",
            path.display(),
            image.width(),
            image.height(),
            e.points.len()
        );
    }
    Ok(())
}

/// `openvectorizer detect`.
pub fn detect_report(
    scenes: u32,
    size: u32,
    timings: bool,
    dump_condition: Option<usize>,
    images: &[std::path::PathBuf],
) -> Result<()> {
    let config = DetectConfig::default();
    if !images.is_empty() {
        return on_images(images, &config);
    }
    if let Some(k) = dump_condition {
        return dump(k, scenes, size, &config);
    }
    println!("Primitive detectors on synthetic scenes ({scenes} scenes of {size} px per condition)");
    accuracy_table(scenes, size, &config)?;
    g_table(scenes, size)?;
    i_table(scenes, size)?;
    f_table(scenes)?;
    false_table(&config)?;
    if timings {
        timing_table(&config)?;
    }
    Ok(())
}
