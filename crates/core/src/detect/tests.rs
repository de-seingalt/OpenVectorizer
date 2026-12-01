//! Exit tests of stage D (docs/ALGORITHME.md §13.1, phase P4): synthetic scenes of at most
//! 256 px with fixed seeds.

use super::arena::JunctionClass;
use super::eval::{counts, measure, run};
use super::*;
use crate::edges::eval::{Content, Degradation, render, scene};
use crate::guide::{GuideKey, GuideKind, GuideStatus};
use crate::synth::{Blend, Geom, Scene, Shape};

fn config() -> DetectConfig {
    DetectConfig::default()
}

fn dist(a: Pt, b: Pt) -> f64 {
    ((a.0 - b.0) * (a.0 - b.0) + (a.1 - b.1) * (a.1 - b.1)).sqrt()
}

#[test]
fn sharp_scenes_meet_the_stage_d_targets() {
    let mut total = eval::Accuracy::default();
    for seed in 1..=3 {
        let sc = scene(seed, 256, Content::Shapes, Blend::Srgb);
        total.merge(&measure(&run(&sc.image(), &config()), &sc));
    }
    let a = total;
    assert!(a.segment_recall() > 0.95, "{a:?}");
    assert!(a.end_rms() < 0.5, "{a:?}");
    assert!(a.corner_rate() > 0.95 && a.corner_rms() < 0.2, "{a:?}");
    assert!(a.kind_rate() > 0.95 && a.radius_error() < 0.1, "{a:?}");
    assert_eq!((a.circles_found, a.ellipses_found), (a.circles, a.ellipses), "{a:?}");
    assert!(a.circle_rms() < 0.1 && a.circle_radius_error() < 0.01, "{a:?}");
    assert!(a.ellipse_rms() < 0.1 && a.axes_error() < 0.01 && a.angle_error() < 1.0, "{a:?}");
    assert_eq!(a.extra_segments + a.extra_corners + a.extra_conics, 0, "{a:?}");
}

#[test]
fn blurred_corners_keep_their_kind() {
    // σ_b = 1: a sharp corner looks rounded by ≈ 1 px; the blur-aware model keeps it sharp,
    // and the fillets keep their radius.
    let sc = scene(4, 256, Content::Shapes, Blend::Srgb);
    let image = render(&sc, Degradation { blur: 1.0, snr_db: None }, 4);
    let a = measure(&run(&image, &config()), &sc);
    assert!(a.corner_rate() > 0.95 && a.kind_rate() > 0.95, "{a:?}");
    assert!(a.radius_error() < 0.1 && a.corner_rms() < 0.2, "{a:?}");
}

#[test]
fn noisy_fragments_are_fused() {
    let sc = scene(2, 256, Content::Shapes, Blend::Srgb);
    let image = render(&sc, Degradation { blur: 0.0, snr_db: Some(30.0) }, 2);
    let d = run(&image, &config());
    assert!(d.stats.fused > 0, "{:?}", d.stats);
    let a = measure(&d, &sc);
    assert!(a.segment_recall() > 0.95 && a.corner_rate() > 0.9, "{a:?}");
}

fn noise_image(sigma: f64, seed: u64) -> crate::RgbaImage {
    let mut rng = crate::num::rng::Pcg32::new(seed, 5);
    let mut planes = [0, 1, 2, 3].map(|_| crate::raster::Plane::new(256, 256, 1.0f64));
    for p in &mut planes[..3] {
        for v in p.data_mut() {
            *v = 0.5 + sigma / 255.0 * crate::synth::degrade::gaussian(&mut rng);
        }
    }
    crate::synth::quantize(&planes)
}

#[test]
fn no_guides_on_noise_or_gradients() {
    for seed in 0..2 {
        let d = run(&noise_image(10.0, seed), &config());
        assert_eq!(counts(&d), [0; 4], "noise {seed}: {:?}", d.arena.guides);
    }
    let mut sc = Scene::new(256, 256, [0.5; 3]);
    sc.shapes.push(Shape {
        geom: Geom::Polygon(vec![(0.0, 0.0), (256.0, 0.0), (256.0, 256.0), (0.0, 256.0)]),
        fill: crate::synth::Fill::Linear {
            from: (0.0, 0.0),
            to: (256.0, 180.0),
            c0: [0.1, 0.3, 0.6],
            c1: [0.9, 0.7, 0.4],
        },
        opacity: 1.0,
    });
    assert_eq!(counts(&run(&sc.image(), &config())), [0; 4]);
}

#[test]
fn an_occluded_circle_is_grouped() {
    // A disc cut by a bar of another colour: two arcs of one circle, found as one.
    let bar = Geom::Polygon(vec![(0.0, 90.0), (200.0, 90.0), (200.0, 110.0), (0.0, 110.0)]);
    let sc = Scene::new(200, 200, [0.95, 0.93, 0.9])
        .with(Shape::solid(Geom::Circle { center: (100.3, 99.6), r: 60.0 }, [0.2, 0.35, 0.7]))
        .with(Shape::solid(bar, [0.8, 0.3, 0.2]));
    let d = run(&sc.image(), &config());
    let circles: Vec<_> = d
        .arena
        .guides
        .iter()
        .filter_map(|g| match g.geometry {
            Geometry::Circle { circle, .. } if (circle.r - 60.0).abs() < 1.0 => Some(circle),
            _ => None,
        })
        .collect();
    assert_eq!(circles.len(), 1, "{:?}", d.arena.guides);
    let c = circles[0];
    assert!(dist(c.c, (100.3, 99.6)) < 0.1 && (c.r - 60.0).abs() < 0.1, "{c:?}");
    assert!(d.stats.grouped >= 1, "{:?}", d.stats);
}

#[test]
fn small_dots_are_blobs_or_circles() {
    let mut sc = Scene::new(160, 160, [0.92, 0.92, 0.9]);
    let dots =
        [(30.3, 40.6, 2.0), (80.5, 40.2, 2.5), (125.7, 45.3, 3.5), (50.2, 110.8, 5.0), (115.4, 115.5, 7.0)];
    for &(x, y, r) in &dots {
        sc.shapes.push(Shape::solid(Geom::Circle { center: (x, y), r }, [0.15, 0.15, 0.2]));
    }
    let d = run(&sc.image(), &config());
    for &(x, y, r) in &dots {
        let found = d.arena.guides.iter().any(|g| match g.geometry {
            Geometry::Blob { c, r: rb } => dist(c, (x, y)) < 0.5 && (rb / r - 1.0).abs() < 0.25,
            Geometry::Circle { circle, .. } => {
                dist(circle.c, (x, y)) < 0.2 && (circle.r / r - 1.0).abs() < 0.05
            }
            _ => false,
        });
        assert!(found, "dot ({x}, {y}, r {r}): {:?}", d.arena.guides);
    }
}

#[test]
fn topological_junctions_are_typed() {
    // Top: colour A; bottom left: B; bottom right: C. A T at (100, 80).
    let left = Geom::Polygon(vec![(0.0, 80.0), (100.0, 80.0), (100.0, 160.0), (0.0, 160.0)]);
    let right = Geom::Polygon(vec![(100.0, 80.0), (200.0, 80.0), (200.0, 160.0), (100.0, 160.0)]);
    let sc = Scene::new(200, 160, [0.9, 0.85, 0.3])
        .with(Shape::solid(left, [0.2, 0.3, 0.7]))
        .with(Shape::solid(right, [0.7, 0.2, 0.2]));
    let image = sc.image();
    let mut d = run(&image, &config());
    let labels: Vec<u16> = image
        .data()
        .chunks(4)
        .map(|p| {
            if p[2] > 150 {
                1
            } else if p[0] > 150 && p[1] > 150 {
                0
            } else {
                2
            }
        })
        .collect();
    let mut clock = || 0.0;
    let (analysis, _) = crate::analysis::analyze(&image, &mut clock);
    let (edges, _) =
        crate::edges::detect(&image, &analysis, &crate::edges::EdgeConfig::default(), &mut clock);
    let added = d.arena.add_junctions(&labels, 200, 160, &edges);
    assert_eq!(added, 1, "{:?}", d.arena.guides);
    let j = d.arena.guides.iter().find(|g| g.kind == Kind::Junction).expect("junction");
    let Geometry::Junction { at, order, class, ref branches } = j.geometry else { unreachable!() };
    assert_eq!(order, 3);
    assert!(dist(at, (100.0, 80.0)) < 0.3, "{at:?}");
    assert_eq!(class, JunctionClass::T, "{branches:?}");
}

#[test]
fn same_object_guides_are_fused_with_the_shared_covariance() {
    let corner = |x: f64, support: Vec<(u32, u32)>| RasterGuide {
        kind: Kind::Corner,
        geometry: Geometry::Corner {
            vertex: (x, 10.0),
            u1: (1.0, 0.0),
            u2: (0.0, 1.0),
            angle: 1.57,
            radius: 0.0,
        },
        params: vec![x, 10.0],
        cov: vec![0.01, 0.0, 0.0, 0.01],
        scale: 1.0,
        significance: 5.0,
        support,
        weight: 1.0,
        key: (x, 10.0),
        key_sigma: 0.1,
    };
    // Independent supports: 0.2 px apart is within the test, 2 px is not.
    let mut a = Arena {
        guides: vec![corner(10.0, vec![(0, 10)]), corner(10.2, vec![(20, 30)]), corner(12.2, vec![(40, 50)])],
        fusions: 0,
    };
    a.fuse(16);
    assert_eq!(a.guides.len(), 2);
    // The same support: the covariance of the difference vanishes, a real difference is refused.
    let mut b = Arena { guides: vec![corner(10.0, vec![(0, 10)]), corner(10.2, vec![(0, 10)])], fusions: 0 };
    b.fuse(16);
    assert_eq!(b.guides.len(), 2);
}

#[test]
fn exported_guides_follow_the_edits_within_their_uncertainty() {
    let sc = scene(1, 256, Content::Shapes, Blend::Srgb);
    let d = run(&sc.image(), &config());
    let seg = d.arena.guides.iter().find(|g| g.kind == Kind::Segment).expect("segment");
    let corner = d.arena.guides.iter().find(|g| g.kind == Kind::Corner).expect("corner");
    let edits = crate::guide::Guides::new(
        &[GuideKey { kind: GuideKind::Segment, x: seg.key.0 as f32 + 1.0, y: seg.key.1 as f32 }],
        &[GuideKey { kind: GuideKind::Corner, x: corner.key.0 as f32, y: corner.key.1 as f32 - 1.5 }],
    );
    let out = d.arena.export(&edits, &[], &[], 1000);
    assert_eq!(out.len(), d.arena.guides.len());
    let status = |k: GuideKind, x: f64, y: f64| {
        out.iter()
            .find(|g| g.kind == k && (f64::from(g.x) - x).abs() < 1e-3 && (f64::from(g.y) - y).abs() < 1e-3)
            .map(|g| g.status)
    };
    assert_eq!(status(GuideKind::Segment, seg.key.0, seg.key.1), Some(GuideStatus::Off));
    assert_eq!(status(GuideKind::Corner, corner.key.0, corner.key.1), Some(GuideStatus::Forced));
    assert!(out.iter().filter(|g| g.status == GuideStatus::Candidate).count() >= out.len() - 2);
    assert!(out.iter().all(|g| g.d.starts_with('M')));
}

#[test]
fn detection_is_deterministic() {
    let sc = scene(3, 200, Content::Shapes, Blend::Srgb);
    let image = render(&sc, Degradation { blur: 0.5, snr_db: Some(30.0) }, 3);
    let (a, b) = (run(&image, &config()), run(&image, &config()));
    assert_eq!(a.arena.guides, b.arena.guides);
}

#[test]
fn sidak_table_matches_the_quantile() {
    for n in [1.0, 7.0, 100.0, 1000.0, 1024.0] {
        let want = crate::num::special::normal_quantile(1.0 - 1e-2 / (2.0 * n));
        assert!((z_sidak(n, 1e-2) - want).abs() < 1e-12, "{n}");
    }
    // Beyond the exact part: the next power of two (conservative).
    assert!(z_sidak(1500.0, 1e-2) >= z_sidak(1024.0, 1e-2));
    assert!((z_sidak(100.0, 1e-2) - 3.891).abs() < 1e-3);
}
