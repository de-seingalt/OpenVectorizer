//! Phase P2 exit tests (docs/ALGORITHME.md §13.1, stage C): the edge detection against
//! synthetic scenes with an exact ground truth. Measurement seeds are small; the calibration
//! uses its own (`calib::generate::SEED`). The full report is `openvectorizer edges`.

use super::eval::{
    Accuracy, Content, Degradation, Truth, accuracy, corner_radius, measure, render, ridge_accuracy, run,
    scene,
};
use super::*;
use crate::RgbaImage;
use crate::num::rng::Pcg32;
use crate::synth::degrade::gaussian;
use crate::synth::{Blend, Fill, Geom, Scene, Shape};

const SIZE: u32 = 128;
const SCENES: u32 = 4;

fn shapes(blur: f64, snr_db: Option<f64>) -> Accuracy {
    measure(1, SCENES, SIZE, Content::Shapes, Degradation { blur, snr_db }, &EdgeConfig::default())
}

#[test]
fn sharp_edges_are_located_to_a_hundredth_of_a_pixel() {
    let a = shapes(0.0, None);
    // Target: 0.05 px.
    assert!(a.rms() < 0.015, "RMS {}", a.rms());
    assert!(a.recall() > 0.995, "recall {}", a.recall());
    assert_eq!(a.false_points, 0);
    // A sharp edge must not look blurred (target: under 0.1 px).
    assert!(a.blur_mean() < 0.1, "blur {}", a.blur_mean());
    // The predicted error is of the right order (the systematic term dominates here).
    assert!(a.predicted() < 0.03, "predicted {}", a.predicted());
}

#[test]
fn noise_degrades_the_position_as_predicted() {
    for (db, limit) in [(40.0, 0.02), (30.0, 0.04), (20.0, 0.09)] {
        let a = shapes(0.0, Some(db));
        assert!(a.rms() < limit, "{db} dB: RMS {}", a.rms());
        let ratio = a.rms() / a.predicted();
        assert!((0.6..1.5).contains(&ratio), "{db} dB: measured {} for predicted {}", a.rms(), a.predicted());
        assert!(a.recall() > 0.99, "{db} dB: recall {}", a.recall());
    }
}

#[test]
fn blur_is_measured_and_blurred_edges_stay_accurate() {
    for blur in [0.5, 1.0, 2.0] {
        let a = shapes(blur, None);
        assert!(a.rms() < 0.05, "blur {blur}: RMS {}", a.rms());
        // Target: 15 %.
        assert!(a.blur_rms(blur) < 0.1 * blur, "blur {blur}: {} ± {}", a.blur_mean(), a.blur_rms(blur));
        assert!(a.recall() > 0.99);
    }
    let a = shapes(1.0, Some(30.0));
    assert!(a.rms() < 0.06 && a.blur_rms(1.0) < 0.15, "RMS {}, blur ± {}", a.rms(), a.blur_rms(1.0));
}

#[test]
fn small_images_use_the_fine_scale() {
    let a = measure(1, SCENES, 96, Content::Shapes, Degradation::NONE, &EdgeConfig::default());
    assert!(a.rms() < 0.03, "RMS {}", a.rms());
    assert!(a.recall() > 0.99);
}

fn same_points(a: &Edges, b: &Edges) -> bool {
    a.points.x.iter().map(|v| v.to_bits()).eq(b.points.x.iter().map(|v| v.to_bits()))
        && a.points.y.iter().map(|v| v.to_bits()).eq(b.points.y.iter().map(|v| v.to_bits()))
        && a.points.var_n.iter().map(|v| v.to_bits()).eq(b.points.var_n.iter().map(|v| v.to_bits()))
        && a.chains == b.chains
}

#[test]
fn skipping_flat_tiles_does_not_change_a_bit() {
    let sc = scene(3, SIZE, Content::Shapes, Blend::Srgb);
    let image = sc.image();
    let on = run(&image, &EdgeConfig::default());
    let off = run(&image, &EdgeConfig { tile_skip: false, ..EdgeConfig::default() });
    assert!(on.stats.skipped > 0.05 && off.stats.skipped == 0.0, "skipped {}", on.stats.skipped);
    assert!(!on.points.is_empty() && same_points(&on, &off));
    assert!(same_points(&on, &run(&image, &EdgeConfig::default())), "two runs differ");
}

#[test]
fn a_disc_is_one_closed_chain_with_the_light_side_on_its_normals() {
    // A light disc on a dark background, then the reverse.
    for (bg, fg, outward) in
        [([0.1, 0.1, 0.2], [0.9, 0.8, 0.5], -1.0), ([0.9, 0.8, 0.5], [0.1, 0.1, 0.2], 1.0)]
    {
        let center = (64.3, 63.6);
        let sc = Scene::new(SIZE, SIZE, bg).with(Shape::solid(Geom::Circle { center, r: 40.0 }, fg));
        let e = run(&sc.image(), &EdgeConfig::default());
        assert_eq!(e.chains.len(), 1, "{} chains", e.chains.len());
        let c = e.chains[0];
        assert!(c.closed && c.len as usize == e.points.len() && c.len > 200);
        assert!(c.spacing > 0.9 && c.spacing < 1.3 && c.kappa_c >= 1.0);
        for i in 0..e.points.len() {
            let (dx, dy) = (e.points.x[i] - center.0, e.points.y[i] - center.1);
            let r = (dx * dx + dy * dy).sqrt();
            assert!((r - 40.0).abs() < 0.05, "radius {r}");
            let radial = (dx * f64::from(e.points.nx[i]) + dy * f64::from(e.points.ny[i])) / r;
            assert!(radial * outward > 0.99, "normal {radial}");
            // Lightness contrast is positive: the normal points to the lighter side.
            assert!(e.points.contrast[i][0] > 0.3);
            assert!(e.points.rho[i] < 0.05);
        }
    }
}

#[test]
fn the_contrast_and_the_perceptual_floor() {
    // An edge of 3 codes of grey (Oklab contrast ≈ 0.01) is statistically there but invisible;
    // one of 12 codes is kept, with its contrast.
    let disc = |step: f64| {
        let bg = [0.5, 0.5, 0.5];
        let sc = Scene::new(SIZE, SIZE, bg)
            .with(Shape::solid(Geom::Circle { center: (64.0, 64.0), r: 30.0 }, bg.map(|v| v + step)));
        run(&sc.image(), &EdgeConfig::default())
    };
    assert!(disc(3.0 / 255.0).points.is_empty());
    let visible = disc(12.0 / 255.0);
    assert!(visible.points.len() > 150);
    let mean =
        visible.points.contrast.iter().map(|c| f64::from(c[0])).sum::<f64>() / visible.points.len() as f64;
    assert!((0.03..0.05).contains(&mean), "contrast {mean}");
    // A grey image is read as one channel.
    assert_eq!(visible.stats.channels, 1);
}

#[test]
fn images_without_edges_give_almost_nothing() {
    let cfg = EdgeConfig::default();
    // A gradient: every channel varies along one direction, nothing is an edge.
    let s = f64::from(SIZE);
    let mut sc = Scene::new(SIZE, SIZE, [0.5; 3]);
    sc.shapes.push(Shape {
        geom: Geom::Polygon(vec![(0.0, 0.0), (s, 0.0), (s, s), (0.0, s)]),
        fill: Fill::Linear { from: (0.0, 0.0), to: (s, 0.6 * s), c0: [0.2, 0.3, 0.6], c1: [0.9, 0.7, 0.4] },
        opacity: 1.0,
    });
    let e = run(&sc.image(), &cfg);
    assert!(e.points.is_empty(), "{} points on a gradient", e.points.len());
    // White noise of 6 codes on mid-grey, 256² pixels: the thresholds allow a few points per
    // megapixel (p_H = 10⁻⁵ per pixel), not hundreds.
    let mut rng = Pcg32::new(5, 5);
    let data: Vec<u8> = (0..256 * 256 * 4)
        .map(|i| {
            if i % 4 == 3 { 255 } else { (128.0 + 6.0 * gaussian(&mut rng)).round().clamp(0.0, 255.0) as u8 }
        })
        .collect();
    let noise = RgbaImage::new(256, 256, data).expect("valid image");
    let e = run(&noise, &cfg);
    assert!(e.points.len() <= 12, "{} points on noise", e.points.len());
    assert!((0.9..1.2).contains(&e.stats.threshold_scale), "scale {}", e.stats.threshold_scale);
}

#[test]
fn transparent_backgrounds_are_edges_of_alpha() {
    let mut sc = Scene::new(SIZE, SIZE, [0.0; 3]);
    sc.background_alpha = 0.0;
    sc.shapes.push(Shape::solid(Geom::Circle { center: (64.2, 63.7), r: 35.0 }, [0.2, 0.6, 0.3]));
    let e = run(&sc.image(), &EdgeConfig::default());
    assert_eq!(e.stats.channels, 4);
    assert_eq!(e.chains.len(), 1);
    let a = accuracy(&e, &Truth::of(&sc), corner_radius(0.0));
    assert!(a.rms() < 0.05 && a.recall() > 0.99, "RMS {}, recall {}", a.rms(), a.recall());
}

#[test]
fn thin_strokes_are_ridges_and_wide_ones_are_two_edges() {
    let cfg = EdgeConfig::default();
    // Dark strokes on a light background (the ridge detector reads lightness).
    let strokes = |width: f64| {
        let mut sc = Scene::new(SIZE, SIZE, [0.9, 0.85, 0.7]);
        for (from, to) in
            [((12.3, 20.6), (110.4, 40.2)), ((20.7, 110.1), (60.2, 55.4)), ((80.5, 60.3), (115.2, 118.8))]
        {
            sc.shapes.push(Shape::solid(Geom::Stroke { from, to, width }, [0.15, 0.2, 0.4]));
        }
        sc
    };
    for width in [1.0, 2.0] {
        let sc = strokes(width);
        let e = run(&sc.image(), &cfg);
        let a = ridge_accuracy(&e, &Truth::of(&sc));
        assert!(a.recall > 0.95, "width {width}: recall {}", a.recall);
        assert!(a.centre_rms < 0.1, "width {width}: centre {}", a.centre_rms);
        assert!(a.width_rms < 0.4, "width {width}: width {}", a.width_rms);
        assert_eq!(a.false_points, 0);
    }
    let sc = strokes(6.0);
    let e = run(&sc.image(), &cfg);
    assert!(e.ridges.is_empty(), "{} ridge points on a 6 px stroke", e.ridges.len());
    let a = accuracy(&e, &Truth::of(&sc).without_strokes(), corner_radius(0.0));
    assert!(a.rms() < 0.05 && a.recall() > 0.95, "RMS {}, recall {}", a.rms(), a.recall());
}

#[test]
fn the_localisation_space_matches_the_blending_of_the_edges() {
    // §5.5, point 4: edges blended in gamma-encoded sRGB (the anti-aliasing of an SVG renderer)
    // are found where they were drawn when the position is computed on the encoded channels;
    // in Oklab the cube root moves strong edges.
    let run_in = |space: LocSpace| {
        let cfg = EdgeConfig { loc_space: space, ..EdgeConfig::default() };
        measure(1, SCENES, SIZE, Content::Shapes, Degradation { blur: 1.0, snr_db: None }, &cfg).rms()
    };
    let (srgb, oklab) = (run_in(LocSpace::Srgb), run_in(LocSpace::Oklab));
    assert!(srgb < 0.02 && oklab > 2.0 * srgb, "sRGB {srgb}, Oklab {oklab}");
}

#[test]
fn the_committed_tables_are_sane() {
    let t = Tables::calibrated();
    for s in &t.scales {
        assert!(s.blur_map.iter().all(|m| m.windows(2).all(|w| w[1] > w[0])));
        assert!(s.sigma_sys.iter().flatten().all(|&v| (0.001..0.25).contains(&v)));
        assert!(s.devernay_bias.iter().flatten().flatten().all(|&v| v.abs() < 0.1));
        assert!(s.corr_length.iter().all(|&v| (1.0..=14.0).contains(&v)));
        assert!(s.variance_ratio.iter().all(|&v| (0.25..=4.0).contains(&v)));
        assert!((1.5..=6.0).contains(&s.ridge_max_width));
    }
    // Rendering a degraded scene is deterministic: the reports can be reproduced.
    let sc = scene(9, 64, Content::Circle, Blend::Srgb);
    let d = Degradation { blur: 0.5, snr_db: Some(30.0) };
    assert_eq!(render(&sc, d, 9), render(&sc, d, 9));
}
