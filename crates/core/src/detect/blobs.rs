//! Blobs (docs/ALGORITHM.md §6.5): extrema in (x, y, t) of the scale-normalized Laplacian
//! `t(L_xx` + `L_yy`) of Oklab lightness, two scales per octave, each scale computed on the
//! coarsest pyramid level where it spans at least √2 pixels; the determinant of the Hessian
//! rejects edges and saddles. A disc of radius r gives its extremum at σ = r/√2. Thresholds:
//! the noise of the normalized Laplacian (`σ_n/(√(2π)` σ) for white noise) at an NFA of 1 over all
//! the positions and scales, and the perceptual floor on the contrast the response implies.
//! Scales σ = 2^(k/2) are computed on level ⌊k/2⌋, at 1 or √2 level pixels.

use super::fit::Pt;
use crate::RgbaImage;
use crate::analysis::Analysis;
use crate::num::math::{exp, ln};
use crate::num::special::{erfc, normal_quantile};
use crate::raster::Plane;
use crate::raster::gauss::{Kernel, smooth};
use crate::raster::pyramid::{Pyramid, halve};

/// A blob.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blob {
    pub c: Pt,
    /// Radius √2·σ (px) and the scale σ of the extremum.
    pub r: f64,
    pub sigma: f64,
    /// Contrast of L inside against outside implied by the response.
    pub contrast: f64,
    /// Variance of the center (px², each axis).
    pub var: f64,
    pub log_nfa: f64,
}

/// \[theory] Response of the normalized Laplacian at the center of a disc of contrast h at σ = r/√2:
/// −2/e · h.
const DISC_RESPONSE: f64 = 0.735_758_882_342_884_7;

struct Scale {
    level: usize,
    /// σ in original pixels and in level pixels.
    sigma: f64,
    s: f64,
    /// Normalized Laplacian, and the smoothed plane (its Hessian is read at the extrema only).
    lap: Plane<f32>,
    plane: Plane<f32>,
}

/// Determinant of the Hessian of `p` at pixel (x, y), in level pixels⁻⁴.
fn hessian_det(p: &Plane<f32>, x: u32, y: u32) -> f64 {
    let g = |dx: i64, dy: i64| f64::from(p.get_mirrored(i64::from(x) + dx, i64::from(y) + dy));
    let c = g(0, 0);
    let lxx = g(-1, 0) + g(1, 0) - 2.0 * c;
    let lyy = g(0, -1) + g(0, 1) - 2.0 * c;
    let lxy = 0.25 * ((g(1, 1) - g(1, -1)) - (g(-1, 1) - g(-1, -1)));
    lxx * lyy - lxy * lxy
}

fn responses(p: &Plane<f32>, s: f64) -> Plane<f32> {
    let (w, h) = (p.width(), p.height());
    let mut lap = Plane::new(w, h, 0.0f32);
    let s2 = (s * s) as f32;
    let wu = w as usize;
    for y in 0..h {
        let (up, mid, dn) = (
            p.row(crate::raster::plane::mirror(i64::from(y) - 1, h)),
            p.row(y),
            p.row(crate::raster::plane::mirror(i64::from(y) + 1, h)),
        );
        let lrow = lap.row_mut(y);
        for x in 0..wu {
            // Half-sample symmetric borders: the neighbor beyond the edge is the edge pixel.
            let (l, r) = (x.saturating_sub(1), (x + 1).min(wu - 1));
            let c = mid[x];
            lrow[x] = s2 * ((mid[l] + mid[r] - 2.0 * c) + (up[x] + dn[x] - 2.0 * c));
        }
    }
    lap
}

/// Value of a level plane at an SVG position (bilinear between pixel centers).
fn sample(p: &Plane<f32>, level: usize, at: Pt) -> f64 {
    let f = f64::from(1u32 << level);
    let (x, y) = (at.0 / f - 0.5, at.1 / f - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let g = |dx: i64, dy: i64| f64::from(p.get_mirrored(x0 as i64 + dx, y0 as i64 + dy));
    (g(0, 0) * (1.0 - tx) + g(1, 0) * tx) * (1.0 - ty) + (g(0, 1) * (1.0 - tx) + g(1, 1) * tx) * ty
}

/// Blobs of radius up to `config.max_blob_radius`.
#[allow(clippy::too_many_lines)] // scales, then extrema with their tests and refinement
pub(crate) fn blobs(image: &RgbaImage, analysis: &Analysis, ctx: &super::Ctx) -> Vec<Blob> {
    let (edges, config) = (ctx.edges, ctx.config);
    let base = &analysis.oklab[0];
    let (w, h) = (base.width(), base.height());
    if w < 16 || h < 16 {
        return Vec::new();
    }
    // Scales σ_k = 2^(k/2), k = 0..=K+1, with √2 σ_K ≤ the largest radius.
    let mut count = 0usize;
    while std::f64::consts::SQRT_2 * crate::num::math::pow(2.0, f64::from(count as u32) / 2.0)
        <= config.max_blob_radius
    {
        count += 1;
    }
    if count == 0 {
        return Vec::new();
    }
    // Blur variance of one halving, in level pixels (the pyramid's own kernel).
    let halving_var = Pyramid::new(Plane::new(64, 64, 0.0f32)).variance[1];
    // The halvings of L the session already made (the same bits), then its own.
    let mut levels: Vec<std::borrow::Cow<'_, Plane<f32>>> = Vec::new();
    let mut scales: Vec<Scale> = Vec::new();
    for k in 0..=count {
        let sigma = crate::num::math::pow(2.0, k as f64 / 2.0);
        let level = k / 2;
        while levels.len() < level {
            let next = match ctx.halved_l.get(levels.len()) {
                Some(shared) => std::borrow::Cow::Borrowed(shared),
                None => std::borrow::Cow::Owned(halve(levels.last().map_or(base, |l| &**l))),
            };
            levels.push(next);
        }
        if levels.last().is_some_and(|l| l.width().min(l.height()) < 8) {
            break;
        }
        let f = f64::from(1u32 << level);
        let s = sigma / f;
        // Blur already in the level: Σ_{o<level} halving_var·4^o, in level pixels.
        let intrinsic = (0..level).map(|o| halving_var * f64::from(1u32 << (2 * o))).sum::<f64>() / (f * f);
        let reuse = level == 0
            && k == 0
            && (analysis.sigma0 - 1.0).abs() < 1e-12
            && analysis.smoothed[0].width() == w;
        let plane = if reuse {
            analysis.smoothed[0].clone()
        } else {
            let (from, prev_s): (&Plane<f32>, f64) = match scales.last() {
                Some(sc) if sc.level == level => (&sc.plane, sc.s),
                _ => (if level == 0 { base } else { &*levels[level - 1] }, intrinsic.sqrt()),
            };
            let add = (s * s - prev_s * prev_s).max(0.0).sqrt();
            if add > 0.05 { smooth(from, &Kernel::new(add)) } else { from.clone() }
        };
        let lap = responses(&plane, s);
        scales.push(Scale { level, sigma, s, lap, plane });
    }
    let positions = f64::from(w) * f64::from(h) * scales.len() as f64;
    // Noise of Λ measured on the image itself at each scale (1.4826 × median |Λ| over a sample
    // of the pixels): white noise is the floor, correlated noise and texture raise it, as the
    // threshold scale of the edges does (§5.4, M2).
    let measured: Vec<f64> = scales
        .iter()
        .map(|sc| {
            let mut v: Vec<f32> = sc.lap.data().iter().step_by(17).map(|x| x.abs()).collect();
            if v.is_empty() {
                return 0.0;
            }
            let mid = v.len() / 2;
            let (_, m, _) = v.select_nth_unstable_by(mid, f32::total_cmp);
            1.482_6 * f64::from(*m)
        })
        .collect();
    let z_min = normal_quantile(1.0 - 0.5 / positions);
    let noise_scale = edges.stats.threshold_scale.max(1.0).sqrt();
    let mut out = Vec::new();
    for k in 1..scales.len().saturating_sub(1).min(count) {
        let sc = &scales[k];
        let (lw, lh) = (sc.lap.width(), sc.lap.height());
        let f = f64::from(1u32 << sc.level);
        let floor = DISC_RESPONSE * config.delta_e_min;
        for y in 2..lh.saturating_sub(2) {
            for x in 2..lw.saturating_sub(2) {
                let v = f64::from(sc.lap.get(x, y));
                if v.abs() < floor {
                    continue;
                }
                // Strict maximum of |Λ| over the 3×3 neighbourhood (ties to the first).
                let mut is_max = true;
                'n: for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let o = f64::from(sc.lap.get_mirrored(i64::from(x) + dx, i64::from(y) + dy));
                        let before = dy < 0 || (dy == 0 && dx < 0);
                        if o * v.signum() > v.abs() || (before && o * v.signum() >= v.abs()) {
                            is_max = false;
                            break 'n;
                        }
                    }
                }
                let det_px = hessian_det(&sc.plane, x, y);
                if !is_max || det_px <= 0.0 {
                    continue;
                }
                let at = ((f64::from(x) + 0.5) * f, (f64::from(y) + 0.5) * f);
                let below = if k > 0 { sample(&scales[k - 1].lap, scales[k - 1].level, at) } else { 0.0 };
                let above = sample(&scales[k + 1].lap, scales[k + 1].level, at);
                if below * v.signum() > v.abs() || above * v.signum() >= v.abs() {
                    continue;
                }
                // Edge rejection on the Hessian of the smoothed plane: tr²/det < (ρ + 1)²/ρ, ρ = 4 (round spots only).
                let lap_px = v / (sc.s * sc.s);
                if lap_px * lap_px / det_px >= 6.25 {
                    continue;
                }
                // Noise of L at the local color.
                let px = image.data();
                let (ix, iy) = ((at.0 as u32).min(w - 1), (at.1 as u32).min(h - 1));
                let o = (iy as usize * w as usize + ix as usize) * 4;
                let rgb = [0, 1, 2].map(|c| crate::raster::oklab::decode(f64::from(px[o + c]) / 255.0));
                let var_l = analysis.noise.oklab_covariance(rgb, at.0, at.1)[0][0];
                let model = (var_l.max(1e-12)).sqrt() * noise_scale
                    / ((2.0 * std::f64::consts::PI).sqrt() * sc.sigma);
                let std = model.max(measured[k]);
                let z = v.abs() / std;
                if z < z_min {
                    continue;
                }
                // An isolated spot: lightness at 2r all around differs from the center by at least
                // half the contrast, with its sign (a corner or the side of a shape does not).
                let h_est = -v / DISC_RESPONSE;
                let center = sample(base, 0, at);
                let ring = 2.0 * std::f64::consts::SQRT_2 * sc.sigma;
                let isolated = (0..8).all(|q| {
                    let (sn, cs) = crate::num::math::sin_cos(f64::from(q) * std::f64::consts::FRAC_PI_4);
                    let d = center - sample(base, 0, (at.0 + ring * cs, at.1 + ring * sn));
                    d * h_est.signum() >= 0.5 * h_est.abs()
                });
                // Not beside an edge nor on a stroke: a dot's own edge points surround it, while
                // the ridges of the Laplacian along an edge (σ on either side) or a thin stroke,
                // made blob-like by noise or sampling, have their edge points on one side
                // (resultant of the unit directions near 1) or along one axis (their axial
                // tensor has an eigenvalue near 1).
                let near = ctx.points_near(at, 1.3 * std::f64::consts::SQRT_2 * sc.sigma);
                let (mut ux, mut uy) = (0.0, 0.0);
                let (mut txx, mut txy, mut tyy) = (0.0, 0.0, 0.0);
                for &i in &near {
                    let q = ctx.pos(i as usize);
                    let l = ((q.0 - at.0) * (q.0 - at.0) + (q.1 - at.1) * (q.1 - at.1)).sqrt().max(1e-9);
                    let (dx, dy) = ((q.0 - at.0) / l, (q.1 - at.1) / l);
                    ux += dx;
                    uy += dy;
                    txx += dx * dx;
                    txy += dx * dy;
                    tyy += dy * dy;
                }
                let m = near.len() as f64;
                let axial = f64::midpoint(txx, tyy) + (0.25 * (txx - tyy) * (txx - tyy) + txy * txy).sqrt();
                let one_sided = near.len() >= 3 && ((ux * ux + uy * uy).sqrt() > 0.5 * m || axial > 0.8 * m);
                if !isolated || one_sided {
                    continue;
                }
                // JPEG: a spot under a quarter of the contrast of a strong edge of its macroblock is
                // a ringing echo of that edge (the rule of the edges, §5.4).
                if analysis.info.jpeg {
                    let strongest = ctx
                        .points_near(at, 16.0)
                        .iter()
                        .map(|&i| {
                            let c = ctx.edges.points.contrast[i as usize];
                            (f64::from(c[0]) * f64::from(c[0])
                                + f64::from(c[1]) * f64::from(c[1])
                                + f64::from(c[2]) * f64::from(c[2]))
                            .sqrt()
                        })
                        .fold(0.0, f64::max);
                    if h_est.abs() < 0.25 * strongest {
                        continue;
                    }
                }
                // Sub-pixel position (quadratic on Λ) and scale (parabola in log σ).
                let g =
                    |dx: i64, dy: i64| f64::from(sc.lap.get_mirrored(i64::from(x) + dx, i64::from(y) + dy));
                let (gx, gy) = (0.5 * (g(1, 0) - g(-1, 0)), 0.5 * (g(0, 1) - g(0, -1)));
                let (hxx, hyy) = (g(1, 0) + g(-1, 0) - 2.0 * v, g(0, 1) + g(0, -1) - 2.0 * v);
                let hxy = 0.25 * (g(1, 1) - g(1, -1) - g(-1, 1) + g(-1, -1));
                let dh = hxx * hyy - hxy * hxy;
                let (mut ox, mut oy) = if dh > 0.0 {
                    (-(hyy * gx - hxy * gy) / dh, -(hxx * gy - hxy * gx) / dh)
                } else {
                    (0.0, 0.0)
                };
                if ox.abs() > 0.6 || oy.abs() > 0.6 {
                    ox = 0.0;
                    oy = 0.0;
                }
                let den = below.abs() - 2.0 * v.abs() + above.abs();
                let ds = if k > 0 && den < 0.0 {
                    (0.5 * (below.abs() - above.abs()) / den).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                let sigma = sc.sigma * exp(0.5 * ds * ln(2.0));
                let log_p = crate::detect::log10(erfc(z * std::f64::consts::FRAC_1_SQRT_2).max(1e-300));
                out.push(Blob {
                    c: (at.0 + ox * f, at.1 + oy * f),
                    r: std::f64::consts::SQRT_2 * sigma,
                    sigma,
                    contrast: -v / DISC_RESPONSE,
                    var: 2.0 * sigma * sigma / (z * z),
                    log_nfa: crate::detect::log10(positions) + log_p,
                });
            }
        }
    }
    out.retain(|b| b.r <= config.max_blob_radius && b.log_nfa <= config.log_epsilon);
    // One blob per spot: the extrema of neighboring scales computed on two levels may both
    // pass; keep the most significant (then the first).
    let mut order: Vec<usize> = (0..out.len()).collect();
    order.sort_by(|&a, &b| out[a].log_nfa.total_cmp(&out[b].log_nfa).then(a.cmp(&b)));
    let mut kept: Vec<Blob> = Vec::new();
    for k in order {
        let b = out[k];
        let dup = kept.iter().any(|o| {
            let d2 = (o.c.0 - b.c.0) * (o.c.0 - b.c.0) + (o.c.1 - b.c.1) * (o.c.1 - b.c.1);
            d2 <= 0.25 * o.r.max(b.r) * o.r.max(b.r) && (o.r / b.r - 1.0).abs() < 0.5
        });
        if !dup {
            kept.push(b);
        }
    }
    kept
}
