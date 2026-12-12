//! Pixel art on fake pixel art with an exact ground truth (`synth::pixel`): a sprite upscaled by a
//! non-integer factor, with drift, blur, noise and JPEG; the grid must be recovered and the cells
//! must give back the sprite.

use super::*;
use crate::Preprocessing;
use crate::num::math::{atan2, sin_cos};
use crate::synth::pixel::{Upscale, render, sprite};

const COLS: u32 = 24;
const ROWS: u32 = 18;

fn jpeg(image: &RgbaImage, quality: u8) -> RgbaImage {
    use image::ImageEncoder;
    let (w, h) = (image.width(), image.height());
    let rgb: Vec<u8> = image.data().chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
        .write_image(&rgb, w, h, image::ExtendedColorType::Rgb8)
        .expect("encode");
    let decoded = image::load_from_memory(&bytes).expect("decode").to_rgba8();
    RgbaImage::new(w, h, decoded.into_raw()).expect("image")
}

/// A fake pixel-art image of the test sprite and its size.
fn fake(up: Upscale, seed: u64) -> (RgbaImage, Vec<u8>, Vec<[u8; 4]>) {
    let (cells, palette) = sprite(COLS, ROWS, 6, seed);
    let w = (f64::from(COLS) * up.cell.0 + up.offset.0).floor() as u32;
    let h = (f64::from(ROWS) * up.cell.1 + up.offset.1).floor() as u32;
    let image = render(&cells, COLS, &palette, w, h, up, seed);
    (image, cells, palette)
}

fn up(cell: f64, blur: f64, noise: f64, drift: f64) -> Upscale {
    Upscale { cell: (cell, cell * 1.0), offset: (0.0, 0.0), drift, blur, noise }
}

/// The cells of `found` against the sprite: share of the cells whose label groups match the
/// sprite's colors one to one.
fn agreement(found: &PixelArt, cells: &[u8]) -> f64 {
    assert_eq!((found.columns, found.rows), (COLS as usize, ROWS as usize), "{:?}", found.fit);
    let mut map = std::collections::BTreeMap::new();
    let mut ok = 0;
    for (k, &c) in cells.iter().enumerate() {
        let l = found.labels[k];
        if *map.entry(c).or_insert(l) == l {
            ok += 1;
        }
    }
    let one_to_one = map.values().collect::<std::collections::BTreeSet<_>>().len() == map.len();
    if one_to_one { f64::from(ok) / cells.len() as f64 } else { 0.0 }
}

fn check(name: &str, up: Upscale, seed: u64, jpeg_quality: Option<u8>) {
    let (mut image, cells, _) = fake(up, seed);
    if let Some(q) = jpeg_quality {
        image = jpeg(&image, q);
    }
    let found = detect(&image).unwrap_or_else(|| panic!("{name}: no grid found"));
    let fit = found.grid.fit();
    if up.drift == 0.0 {
        assert!((f64::from(fit.spec.cell_width) - up.cell.0).abs() < 0.05, "{name}: {fit:?}");
        assert!((f64::from(fit.spec.cell_height) - up.cell.1).abs() < 0.05, "{name}: {fit:?}");
    }
    // The boundaries, drift included, where the sprite's are.
    let (w, h) = (f64::from(image.width()), f64::from(image.height()));
    for (axis, lines, cell, offset, n) in [
        (0, &found.grid.x.lines, up.cell.0, up.offset.0, w),
        (1, &found.grid.y.lines, up.cell.1, up.offset.1, h),
    ] {
        for (i, &l) in lines.iter().enumerate().skip(1).take(lines.len() - 2) {
            let x = offset + i as f64 * cell;
            let truth = x + up.drift * crate::num::math::sin(2.0 * std::f64::consts::PI * x / n);
            assert!((l - truth).abs() < 0.75, "{name}: axis {axis} line {i} at {l:.2}, truth {truth:.2}");
        }
    }
    let art = merge(&found, None, 1.0, 0, None);
    let a = agreement(&art, &cells);
    assert!(
        a > 0.999_999,
        "{name}: {:.3} of the cells agree with the sprite, {} colors",
        a,
        art.colors.len()
    );
}

#[test]
fn the_grid_of_exact_pixel_art_is_recovered() {
    check("×8", up(8.0, 0.0, 0.0, 0.0), 1, None);
    check("×5", up(5.0, 0.0, 0.0, 0.0), 2, None);
}

#[test]
fn the_grid_of_fake_pixel_art_is_recovered() {
    // Non-integer upscale, blur, noise, drift, JPEG: the defects of resampled or generated
    // pixel art.
    check("×7.3 blur", up(7.3, 0.8, 0.0, 0.0), 3, None);
    check("×9.6 blur noise", up(9.6, 1.0, 0.02, 0.0), 4, None);
    check("×11.4 drift", up(11.4, 0.6, 0.01, 1.5), 5, None);
    check("×8.5 JPEG", up(8.5, 0.5, 0.0, 0.0), 6, Some(80));
    check("×12.25 blur JPEG", up(12.25, 1.2, 0.01, 1.0), 7, Some(70));
}

#[test]
fn snapping_a_sloppy_square_recovers_the_grid() {
    let truth = up(9.4, 0.9, 0.01, 0.0);
    let (image, cells, _) = fake(truth, 8);
    let image = jpeg(&image, 80);
    // A square 15 % too large, a few px off.
    let guess = GridSpec { cell_width: 10.8, cell_height: 10.8, offset_x: 3.0, offset_y: 2.0 };
    let fit = snap(&image, guess);
    assert!((f64::from(fit.spec.cell_width) - 9.4).abs() < 0.05, "{fit:?}");
    assert!((f64::from(fit.spec.cell_height) - 9.4).abs() < 0.05, "{fit:?}");
    let phase = |o: f32| (f64::from(o) / 9.4).rem_euclid(1.0).min(1.0 - (f64::from(o) / 9.4).rem_euclid(1.0));
    assert!(phase(fit.spec.offset_x) < 0.05 && phase(fit.spec.offset_y) < 0.05, "{fit:?}");
    assert!(fit.quality > 0.85, "{fit:?}");
    // The snapped grid set by hand gives back the sprite.
    let art = merge(&manual(&image, fit.spec), None, 1.0, 0, None);
    assert!(agreement(&art, &cells) > 0.999_999);
}

#[test]
fn images_without_a_grid_are_not_pixel_art() {
    // A smooth gradient, noise, and the synthetic shapes of the edge tests.
    let (w, h) = (160u32, 120u32);
    let gradient: Vec<u8> =
        (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 128, 255]).collect();
    assert!(detect(&RgbaImage::new(w, h, gradient).expect("image")).is_none());
    let mut rng = crate::num::rng::Pcg32::new(3, 3);
    let noise: Vec<u8> =
        (0..w * h * 4).map(|i| if i % 4 == 3 { 255 } else { rng.below(256) as u8 }).collect();
    assert!(detect(&RgbaImage::new(w, h, noise).expect("image")).is_none());
    let sc =
        crate::edges::eval::scene(1, 256, crate::edges::eval::Content::Shapes, crate::synth::Blend::Srgb);
    assert!(detect(&sc.image()).is_none());
    // A JPEG of a photo-like scene: its 8 px block grid is not a pixel-art grid.
    assert!(detect(&jpeg(&sc.image(), 30)).is_none());
}

#[test]
fn near_identical_colors_merge_and_max_colors_is_honored() {
    let (image, cells, palette) = fake(up(8.0, 0.0, 0.0, 0.0), 9);
    let found = detect(&image).expect("grid");
    // Exact pixel art: one color per sprite color.
    let art = merge(&found, None, 1.0, 0, None);
    assert_eq!(
        art.colors.len(),
        palette.iter().filter(|c| cells.iter().any(|&k| palette[k as usize] == **c)).count()
    );
    let art = merge(&found, None, 1.0, 3, None);
    assert_eq!(art.colors.len(), 3);
    assert_eq!(art.palette.groups.len(), 3);
}

fn art(columns: usize, rows: usize, labels: &[u16]) -> PixelArt {
    let colors = vec![[255, 255, 255, 255], [0, 0, 0, 255], [255, 0, 0, 255]];
    PixelArt {
        fit: GridFit {
            spec: GridSpec { cell_width: 10.0, cell_height: 10.0, offset_x: 0.0, offset_y: 0.0 },
            columns: columns as u32,
            rows: rows as u32,
            first_column: 0,
            first_row: 0,
            quality: 1.0,
            drift: 0.0,
            manual: false,
        },
        columns,
        rows,
        labels: labels.to_vec(),
        colors,
        palette: crate::palette::Palette::default(),
        tolerance: 0.0,
        automatic: true,
    }
}

/// The fill and path data of each `<path>` of `svg`.
fn paths(svg: &str) -> Vec<(String, String)> {
    svg.lines()
        .filter_map(|l| {
            let fill = l.split("fill=\"").nth(1)?.split('"').next()?.to_string();
            let d = l.split(" d=\"").nth(1)?.split('"').next()?.to_string();
            Some((fill, d))
        })
        .collect()
}

#[test]
fn square_cells_at_zero_rounding() {
    #[rustfmt::skip]
    let a = art(3, 3, &[
        0, 0, 0,
        0, 1, 0,
        0, 0, 0,
    ]);
    let svg = shapes::svg(&a, 30, 30, 0.0, crate::Stacking::Cutout);
    assert!(svg.contains("crispEdges"));
    let p = paths(&svg);
    // The black cell: exactly a square.
    assert_eq!(p.iter().find(|x| x.0 == "#000000").expect("black").1, "M10 10H20V20H10Z");
    // The white ring: outer square and the hole, in the opposite direction.
    let white = &p.iter().find(|x| x.0 == "#ffffff").expect("white").1;
    assert_eq!(white.matches('M').count(), 2, "{white}");
    assert!(white.contains("M0 0H30V30H0Z") && white.contains("M10 10V20H20V10Z"), "{white}");
}

#[test]
fn an_isolated_cell_becomes_a_circle_at_full_rounding() {
    #[rustfmt::skip]
    let a = art(3, 3, &[
        0, 0, 0,
        0, 1, 0,
        0, 0, 0,
    ]);
    let svg = shapes::svg(&a, 30, 30, 1.0, crate::Stacking::Cutout);
    let p = paths(&svg);
    let black = &p.iter().find(|x| x.0 == "#000000").expect("black").1;
    // Four quarter arcs of radius 5 joined without straight parts: a circle of center (15, 15).
    assert_eq!(black.matches('A').count(), 4, "{black}");
    assert!(!black.contains('H') && !black.contains('V'), "{black}");
    for pt in ["15 10", "20 15", "15 20", "10 15"] {
        assert!(black.contains(pt), "{pt} in {black}");
    }
    // The white hole is the same circle (no gap, no overlap).
    let white = &p.iter().find(|x| x.0 == "#ffffff").expect("white").1;
    assert_eq!(white.matches('A').count(), 4, "{white}");
}

#[test]
fn a_two_cell_group_is_a_stadium_and_shared_edges_match() {
    #[rustfmt::skip]
    let a = art(4, 3, &[
        0, 0, 0, 0,
        0, 1, 1, 0,
        0, 0, 0, 0,
    ]);
    let svg = shapes::svg(&a, 40, 30, 1.0, crate::Stacking::Cutout);
    let p = paths(&svg);
    let black = &p.iter().find(|x| x.0 == "#000000").expect("black").1;
    // Two half circles joined by the long sides.
    assert_eq!(black.matches('A').count(), 4, "{black}");
    assert_eq!(black.matches('H').count(), 2, "{black}");
    // Every arc of the black shape is in the white one too, reversed: the shapes share their
    // boundary.
    let white = &p.iter().find(|x| x.0 == "#ffffff").expect("white").1;
    assert_eq!(white.matches('A').count(), 4, "{white}");
}

#[test]
fn diagonal_contacts_and_three_color_vertices_stay_square() {
    // Two black cells touching at a corner, and a red cell where three colors meet.
    #[rustfmt::skip]
    let a = art(3, 3, &[
        1, 0, 2,
        0, 1, 0,
        0, 0, 0,
    ]);
    let svg = shapes::svg(&a, 30, 30, 1.0, crate::Stacking::Cutout);
    let p = paths(&svg);
    let black = &p.iter().find(|x| x.0 == "#000000").expect("black").1;
    // Two separate shapes (4-connectivity), the shared corner (10, 10) kept square on both: no
    // arc ends near it.
    assert_eq!(black.matches('M').count(), 2, "{black}");
    for (_, d) in &p {
        for c in contours(d) {
            assert!(
                !c.iter().any(|q| (q.0 - 10.0).abs() + (q.1 - 10.0).abs() > 0.0
                    && (q.0 - 10.0).abs() < 4.9
                    && (q.1 - 10.0).abs() < 4.9),
                "{d}"
            );
        }
    }
}

/// The contours of path data made of M, H, V, A (rotation 0) and Z, arcs flattened.
fn contours(d: &str) -> Vec<Vec<(f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
    let spaced: String =
        d.chars().flat_map(|c| if c.is_ascii_alphabetic() { vec![' ', c, ' '] } else { vec![c] }).collect();
    let tokens: Vec<String> = spaced.split_whitespace().map(str::to_string).collect();
    let mut i = 0;
    let num = |i: &mut usize| -> f64 {
        *i += 1;
        tokens[*i - 1].parse().expect("number")
    };
    let mut at = (0.0, 0.0);
    while i < tokens.len() {
        let cmd = tokens[i].clone();
        i += 1;
        match cmd.as_str() {
            "M" => {
                at = (num(&mut i), num(&mut i));
                out.push(vec![at]);
            }
            "H" => at.0 = num(&mut i),
            "V" => at.1 = num(&mut i),
            "A" => {
                let (rx, ry) = (num(&mut i), num(&mut i));
                let (_, _, sweep) = (num(&mut i), num(&mut i), num(&mut i));
                let end = (num(&mut i), num(&mut i));
                // A quarter of an axis-aligned ellipse: its center is one of the two corners of
                // the box of the ends; the sweep (1: clockwise on screen) picks it.
                let cands = [(at.0, end.1), (end.0, at.1)];
                let cross = |c: (f64, f64)| (at.0 - c.0) * (end.1 - c.1) - (at.1 - c.1) * (end.0 - c.0);
                let c = *cands.iter().find(|&&c| (cross(c) > 0.0) == (sweep > 0.5)).expect("center");
                let a0 = atan2((at.1 - c.1) / ry, (at.0 - c.0) / rx);
                let mut a1 = atan2((end.1 - c.1) / ry, (end.0 - c.0) / rx);
                if sweep > 0.5 && a1 < a0 {
                    a1 += std::f64::consts::TAU;
                }
                if sweep < 0.5 && a1 > a0 {
                    a1 -= std::f64::consts::TAU;
                }
                let last = out.last_mut().expect("contour");
                for k in 1..32 {
                    let t = a0 + (a1 - a0) * f64::from(k) / 32.0;
                    let (s, co) = sin_cos(t);
                    last.push((c.0 + rx * co, c.1 + ry * s));
                }
                at = end;
            }
            "Z" => continue,
            _ => panic!("unexpected {cmd}"),
        }
        if cmd != "M" {
            out.last_mut().expect("contour").push(at);
        }
    }
    out
}

/// Nonzero winding number of `p` around the contours.
fn winding(contours: &[Vec<(f64, f64)>], p: (f64, f64)) -> i32 {
    let mut w = 0;
    for c in contours {
        for k in 0..c.len() {
            let (a, b) = (c[k], c[(k + 1) % c.len()]);
            let side = (b.0 - a.0) * (p.1 - a.1) - (p.0 - a.0) * (b.1 - a.1);
            if a.1 <= p.1 && b.1 > p.1 && side > 0.0 {
                w += 1;
            } else if a.1 > p.1 && b.1 <= p.1 && side < 0.0 {
                w -= 1;
            }
        }
    }
    w
}

#[test]
fn no_gaps_between_adjacent_shapes() {
    // Sample the cut-out shapes on a fine grid of points and count how many cover each one, for
    // a random sprite at every rounding: exactly one everywhere.
    let (cells, _) = sprite(10, 8, 4, 11);
    let labels: Vec<u16> = cells.iter().map(|&c| u16::from(c % 3)).collect();
    let a = art(10, 8, &labels);
    for rounding in [0.0, 0.5, 1.0] {
        let svg = shapes::svg(&a, 100, 80, rounding, crate::Stacking::Cutout);
        let shapes: Vec<Vec<Vec<(f64, f64)>>> = paths(&svg).iter().map(|(_, d)| contours(d)).collect();
        let mut bad = Vec::new();
        for j in 0..160 {
            for i in 0..200 {
                let p = (0.5 * f64::from(i) + 0.137, 0.5 * f64::from(j) + 0.291);
                let n = shapes.iter().filter(|c| winding(c, p) != 0).count();
                if n != 1 {
                    bad.push((p, n));
                }
            }
        }
        assert!(
            bad.is_empty(),
            "rounding {rounding}: {} points, e.g. {:?}",
            bad.len(),
            &bad[..bad.len().min(5)]
        );
    }
}

/// A smooth image of `w` × `h` (no grid to find).
fn smooth(w: u32, h: u32) -> RgbaImage {
    let data = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, 255]).collect();
    RgbaImage::new(w, h, data).expect("image")
}

fn with_mode(mode: PixelArtMode) -> Options {
    Options {
        preprocessing: Preprocessing { pixel_art: mode, ..Preprocessing::default() },
        ..Options::default()
    }
}

#[test]
fn small_images_are_pixel_art_on_automatic() {
    for side in [16, 32] {
        let c = cells(&sprite_of(side), &Options::default()).expect("pixel art on automatic");
        assert_eq!((c.grid.x.cells(), c.grid.y.cells()), (side as usize, side as usize));
        let out = crate::vectorize(&sprite_of(side), &Options::default()).expect("vectorize");
        assert!(out.stats.pixel_art);
    }
    // Small with many colors (an antialiased icon), or larger than the automatic side, no grid:
    // not pixel art, unless forced; off wins.
    assert!(cells(&smooth(32, 32), &Options::default()).is_none());
    assert!(cells(&smooth(32, 32), &with_mode(PixelArtMode::On)).is_some());
    assert!(cells(&smooth(160, 120), &Options::default()).is_none());
    assert!(cells(&sprite_of(16), &with_mode(PixelArtMode::Off)).is_none());
}

/// A small sprite of `side` × `side` with a few colors, no grid larger than one pixel.
fn sprite_of(side: u32) -> RgbaImage {
    let colors = [[20, 20, 30, 255], [230, 60, 40, 255], [250, 210, 60, 255], [60, 140, 220, 255]];
    let data = (0..side * side)
        .flat_map(|i| {
            let (x, y) = (i % side, i / side);
            colors[((x * 7 + y * 3 + x * y) % 4) as usize]
        })
        .collect();
    RgbaImage::new(side, side, data).expect("image")
}

#[test]
fn a_large_image_forced_to_pixel_art_is_reduced_to_the_cap() {
    let c = cells(&smooth(1000, 500), &with_mode(PixelArtMode::On)).expect("forced");
    assert_eq!((c.grid.x.cells(), c.grid.y.cells()), (256, 128));
    let mut o = with_mode(PixelArtMode::On);
    o.preprocessing.max_cells = 100;
    let c = cells(&smooth(1000, 500), &o).expect("forced");
    assert_eq!((c.grid.x.cells(), c.grid.y.cells()), (100, 50));
    let out = crate::vectorize(&smooth(1000, 500), &o).expect("vectorize");
    assert!(out.stats.pixel_art && (out.stats.width, out.stats.height) == (1000, 500));
}
