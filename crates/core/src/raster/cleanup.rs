//! The strength of the Preparation clean-up (docs/research/14-linear-chain.md §3.4, §8): decided
//! once, before the clean-up, from signals measured on the image at the size analyzed (the
//! classification and the noise model), then modulated by Detail. Nothing measured after the
//! clean-up feeds it back.
//!
//! The base strength is 0 for sharp, blurred, reduced and textured images and for pixel art, and
//! [`CLEANED_STRENGTH`] for JPEG and noisy ones (under the experiment `graded_noise`, a noisy
//! image's grows with its noise, research 14 §9); Detail multiplies it by a factor of its own ([`detail_factor`]), so a 0 stays 0 at every Detail. With High quality off the factor moves
//! only by steps (three bands of the slider), so that a small move of Detail never runs the raster
//! stages again; with High quality on it is continuous.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::RgbaImage;
use crate::analysis::Analysis;
use crate::options::{DEFAULT_DETAIL, Options};
use crate::raster::oklab::{decode, decode_slope};
use crate::raster::two_level::TwoLevelNoise;

/// \[calibration] Noise at mid gray (8-bit codes, mean of R, G, B) from which an image is cleaned
/// (research 14 §3.4: the noisy families of the benchmark read 10–11 codes, the clean ones 0–2.3;
/// any threshold from 2.5 to 8 gives the same result; 3 is the lowest above the JPEG floor of 2).
pub const NOISY_CODES: f64 = 3.0;
/// \[calibration] Base strength of the clean-up of a JPEG or noisy image (research 14 §3.3: the
/// best fixed strength on every such family but the heaviest JPEG).
pub const CLEANED_STRENGTH: f32 = 0.7;
/// \[calibration] Under the experiment `graded_noise`, the noise at mid gray (codes) from which a
/// noisy image is cleaned at the full [`CLEANED_STRENGTH`]; below it the base strength is
/// proportional to the noise (research 14 §9: the best of 8, 10 and 12 on the training sources).
pub const FULL_NOISE_CODES: f64 = 8.0;

/// \[taste] The bands of the Detail slider with High quality off: light below the first
/// boundary, middle, detailed from the second.
pub const DETAIL_BANDS: [f32; 2] = [1.0 / 3.0, 2.0 / 3.0];
/// \[definition] Where the band values sit on the continuous curve of High quality on: the
/// middle one at the default, so that the default is the same with High quality on or off.
pub const BAND_POSITIONS: [f32; 3] = [1.0 / 6.0, DEFAULT_DETAIL, 5.0 / 6.0];
/// \[calibration] The factor of Detail on the base strength in each band (light, middle,
/// detailed): strengths 1.0, 0.7 and 0.5 on a base of 0.7, the minima of `J_k` of research 08 at the
/// slope of the front in each band (training sources, confirmed on the held-out ones; research 14
/// §8.1, item 8).
pub const BAND_FACTORS: [f32; 3] = [1.0 / 0.7, 1.0, 0.5 / 0.7];

/// Why the clean-up has its automatic strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CleanupReason {
    /// Pixel art: its cells are never cleaned (docs/ALGORITHM.md §4.1).
    PixelArt,
    /// Recognized as a decoded JPEG.
    Jpeg,
    /// Noise at mid gray of at least [`NOISY_CODES`].
    Noisy,
    /// None of the above: a sharp, blurred or textured image, left as it is.
    Clean,
}

/// The signals the strength is decided from, measured before the clean-up.
#[allow(clippy::struct_excessive_bools)] // independent findings about the image, and switches
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Signature {
    pub pixel_art: bool,
    /// The classification's JPEG flag (after the user's override).
    pub jpeg: bool,
    /// Noise at mid gray (8-bit codes, mean of R, G, B), from the noise model (after the user's
    /// factor on it).
    pub noise_mid: f64,
    /// The noise away from the strong steps and at the clipped levels (research 15 §4), measured
    /// on the luma of the analyzed image.
    pub two_level: TwoLevelNoise,
    /// The user's factor on the noise model, which scales the two-level noise as it scales the
    /// noise at mid gray.
    pub noise_factor: f64,
    /// Which noise the rule reads (experiments of research 15 §7 item 2).
    pub rule: NoiseRule,
    /// The base strength of a noisy image grows with its noise (experiment `graded_noise`,
    /// research 14 §9).
    pub graded: bool,
}

/// Which noise the clean-up's rule reads (research 15 §7 item 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseRule {
    /// The noise at mid gray of the noise model (research 14 §3.4).
    MidGray,
    /// The two-level noise (research 15 §4).
    TwoLevel,
    /// The noise at mid gray, unless the two-level noise reads none: an image without measurable
    /// noise in its flat areas or at its clipped levels is not noisy (its outlines' antialiasing,
    /// an engraving's hatching).
    Veto,
}

/// \[calibration] Under [`NoiseRule::Veto`], the two-level noise (codes) under which an image is
/// not noisy whatever its noise at mid gray: the second step of the estimator (2 codes of
/// Immerkær response, 0.49 codes).
const VETO_CODES: f64 = 0.45;

impl Signature {
    /// The signature of the analyzed `image` from its analysis (classification and noise model).
    pub fn of(analysis: &Analysis, image: &RgbaImage, pixel_art: bool, o: &Options) -> Signature {
        let lin = decode(0.5);
        let slope = decode_slope(0.5);
        let noise_mid =
            analysis.noise.channels.iter().map(|lf| lf.sigma(lin, 1.0) / slope * 255.0).sum::<f64>() / 3.0;
        Signature {
            pixel_art,
            jpeg: analysis.info.jpeg,
            noise_mid,
            two_level: TwoLevelNoise::measure(image),
            noise_factor: f64::from(o.preprocessing.noise_factor()),
            rule: if o.experimental.two_level_noise {
                NoiseRule::TwoLevel
            } else if o.experimental.two_level_veto {
                NoiseRule::Veto
            } else {
                NoiseRule::MidGray
            },
            graded: o.experimental.graded_noise,
        }
    }

    /// Whether the image is noisy: its noise at mid gray (or, under the two-level rule, the larger
    /// of its two-level noises, research 15 §4) of at least [`NOISY_CODES`].
    pub fn noisy(&self) -> bool {
        let level = self.two_level.level() * self.noise_factor;
        match self.rule {
            NoiseRule::MidGray => self.noise_mid >= NOISY_CODES,
            NoiseRule::TwoLevel => level >= NOISY_CODES,
            NoiseRule::Veto => self.noise_mid >= NOISY_CODES && level >= VETO_CODES,
        }
    }

    /// Whether the noise at mid gray is vetoed by the two-level noise (an antialiased flat drawing
    /// or an engraving read as grainy, research 15 §4.3).
    pub fn vetoed(&self) -> bool {
        self.rule == NoiseRule::Veto
            && !self.pixel_art
            && self.noise_mid >= NOISY_CODES
            && self.two_level.level() * self.noise_factor < VETO_CODES
    }

    /// The base strength of an image cleaned for its noise alone: [`CLEANED_STRENGTH`]; under the
    /// experiment `graded_noise`, proportional to its noise at mid gray up to
    /// [`FULL_NOISE_CODES`], [`CLEANED_STRENGTH`] from there (research 14 §9). The experiments of
    /// research 15 §7 keep the single strength they were measured with.
    fn noisy_strength(&self) -> f32 {
        if !self.graded || self.rule != NoiseRule::MidGray {
            return CLEANED_STRENGTH;
        }
        CLEANED_STRENGTH * (self.noise_mid / FULL_NOISE_CODES).min(1.0) as f32
    }

    /// The base strength of the rule (research 14 §3.4, §9), and why.
    pub fn base(&self) -> (f32, CleanupReason) {
        if self.pixel_art {
            (0.0, CleanupReason::PixelArt)
        } else if self.jpeg {
            (CLEANED_STRENGTH, CleanupReason::Jpeg)
        } else if self.noisy() {
            (self.noisy_strength(), CleanupReason::Noisy)
        } else {
            (0.0, CleanupReason::Clean)
        }
    }

    /// The strength the clean-up runs at with the settings `o`: the override of the Expert
    /// setting, else the base modulated by Detail; 0 for pixel art in every case.
    pub fn strength(&self, o: &Options) -> f32 {
        if self.pixel_art {
            return 0.0;
        }
        if let Some(s) = o.preprocessing.clean_strength {
            return s;
        }
        let (base, _) = self.base();
        let factor = o.experimental.clean_factor.unwrap_or_else(|| detail_factor(o.detail, o.hq));
        (base * factor).clamp(0.0, 1.0)
    }
}

/// The band of the slider `detail` falls in (0: light, 1: middle, 2: detailed).
pub fn detail_band(detail: f32) -> usize {
    DETAIL_BANDS.iter().filter(|&&b| detail >= b).count()
}

/// The factor of Detail on the base strength: by bands with High quality off, continuous (piecewise
/// linear through the band values at [`BAND_POSITIONS`], flat beyond) with it on.
pub fn detail_factor(detail: f32, hq: bool) -> f32 {
    if !hq {
        return BAND_FACTORS[detail_band(detail)];
    }
    let d = detail.clamp(0.0, 1.0);
    let p = BAND_POSITIONS;
    if d <= p[0] {
        return BAND_FACTORS[0];
    }
    for k in 0..2 {
        if d <= p[k + 1] {
            let t = (d - p[k]) / (p[k + 1] - p[k]);
            return BAND_FACTORS[k] + (BAND_FACTORS[k + 1] - BAND_FACTORS[k]) * t;
        }
    }
    BAND_FACTORS[2]
}

/// What of the settings the strength depends on, besides the image: the override, and Detail by
/// its band (High quality off) or itself (on). Two settings with the same key give the same
/// strength on any image.
pub fn settings_key(o: &Options) -> (Option<u32>, u32) {
    let detail = if o.hq { o.detail.to_bits() } else { detail_band(o.detail) as u32 };
    (o.preprocessing.clean_strength.map(f32::to_bits), detail)
}

/// \[technique] Side of the flat patch of the residual noise simulation (px), and its seed.
const RESIDUAL_PATCH: u32 = 64;
const RESIDUAL_SEED: u64 = 14;
/// \[definition] The scale at which the attenuation is measured: that of the edge detection on
/// ordinary images (σ₀, §4.1).
const RESIDUAL_SIGMA: f64 = 1.0;

/// The attenuation of the noise of one channel by the clean-up at `strength`, in the gradient
/// domain the edge tensor reads: a flat gray patch at encoded level `level` with independent
/// Gaussian noise of `sigma` (encoded units) on R, G and B, quantized to 8 bits, cleaned; the RMS
/// of the σ₀ gradient of `channel` after over before (research 14 §3.5, §8 item 6). Deterministic.
pub fn attenuation(level: f64, sigma: f64, strength: f32, channel: usize) -> f64 {
    use crate::num::math::{ln, sin_cos};
    let n = RESIDUAL_PATCH;
    let mut rng = crate::num::rng::Pcg32::new(RESIDUAL_SEED, 0);
    let mut gaussian = || {
        let u1 = 1.0 - rng.next_f64();
        let (_, c) = sin_cos(2.0 * std::f64::consts::PI * rng.next_f64());
        (-2.0 * ln(u1)).sqrt() * c
    };
    let mut data = Vec::with_capacity((n * n * 4) as usize);
    for _ in 0..n * n {
        for _ in 0..3 {
            data.push(((level + sigma * gaussian()) * 255.0).round().clamp(0.0, 255.0) as u8);
        }
        data.push(255);
    }
    let Ok(raw) = crate::RgbaImage::new(n, n, data) else { return 1.0 };
    let Some(cleaned) = crate::denoise::denoise(&raw, strength) else { return 1.0 };
    let gradient = |image: &crate::RgbaImage| {
        let plane: Vec<f32> =
            image.data().as_chunks::<4>().0.iter().map(|p| f32::from(p[channel]) / 255.0).collect();
        let Some(plane) = crate::raster::Plane::from_vec(n, n, plane) else { return 0.0 };
        let kernel = crate::raster::gauss::Kernel::new(RESIDUAL_SIGMA);
        let (mut sum, mut count) = (0.0f64, 0.0f64);
        crate::raster::gauss::derivatives(&plane, &kernel, |_, _, dx, dy| {
            for (x, y) in dx.iter().zip(dy) {
                sum += f64::from(x * x + y * y);
                count += 1.0;
            }
        });
        (sum / count.max(1.0)).sqrt()
    };
    let before = gradient(&raw);
    if before <= 0.0 { 1.0 } else { (gradient(&cleaned) / before).min(1.0) }
}

/// The noise model of the image left by the clean-up at `strength`: each measured class of each
/// color channel attenuated by [`attenuation`] at its level and noise (research 14 §3.5, §8 item
/// 6). The floors and the local factors are kept.
pub fn residual_noise(
    model: &crate::raster::noise::NoiseModel,
    strength: f32,
) -> crate::raster::noise::NoiseModel {
    let mut channels = model.channels;
    for (c, f) in channels.iter_mut().enumerate() {
        for k in 0..f.centers.len() {
            let (level, sigma) = (f.centers[k], f.sigmas[k]);
            if level.is_finite() && sigma.is_finite() && sigma > 0.0 {
                f.sigmas[k] = sigma * attenuation(level, sigma, strength, c);
            }
        }
    }
    model.with_channels(channels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sig(jpeg: bool, noise_mid: f64) -> Signature {
        Signature {
            pixel_art: false,
            jpeg,
            noise_mid,
            two_level: TwoLevelNoise::default(),
            noise_factor: 1.0,
            rule: NoiseRule::MidGray,
            graded: false,
        }
    }

    #[test]
    fn the_rule_cleans_only_jpeg_and_noisy_images() {
        assert_eq!(sig(false, 0.5).base(), (0.0, CleanupReason::Clean));
        assert_eq!(sig(true, 2.0).base(), (CLEANED_STRENGTH, CleanupReason::Jpeg));
        assert_eq!(sig(false, 10.0).base(), (CLEANED_STRENGTH, CleanupReason::Noisy));
        let pixel = Signature { pixel_art: true, ..sig(true, 10.0) };
        assert_eq!(pixel.base(), (0.0, CleanupReason::PixelArt));
        let forced = Options {
            preprocessing: crate::Preprocessing { clean_strength: Some(0.4), ..Default::default() },
            ..Options::default()
        };
        assert_eq!(pixel.strength(&forced), 0.0, "pixel art is never cleaned");
        assert_eq!(sig(false, 0.5).strength(&forced), 0.4, "the override wins");
    }

    #[test]
    fn under_the_experiment_a_noisy_image_is_cleaned_in_proportion_to_its_noise() {
        // research 14 §9: from the threshold up to FULL_NOISE_CODES the base grows with the noise;
        // a JPEG is cleaned at the full strength whatever its noise.
        let graded = |mid: f64| Signature { graded: true, ..sig(false, mid) };
        let at = |mid: f64| graded(mid).base().0;
        assert!((at(NOISY_CODES) - CLEANED_STRENGTH * (NOISY_CODES / FULL_NOISE_CODES) as f32).abs() < 1e-6);
        assert!(at(4.0) < at(6.0) && at(6.0) < CLEANED_STRENGTH);
        assert_eq!(at(FULL_NOISE_CODES), CLEANED_STRENGTH);
        assert_eq!(at(30.0), CLEANED_STRENGTH);
        assert_eq!(graded(3.0).base().1, CleanupReason::Noisy);
        assert_eq!(Signature { jpeg: true, ..graded(3.0) }.base().0, CLEANED_STRENGTH);
        assert_eq!(sig(false, 4.0).base().0, CLEANED_STRENGTH, "off by default");
        // Detail still modulates it; the override still wins.
        let light = Options { detail: 0.0, ..Options::default() };
        assert!((graded(4.0).strength(&light) - at(4.0) * BAND_FACTORS[0]).abs() < 1e-6);
        // The experiments of research 15 keep the single strength.
        let veto = Signature {
            rule: NoiseRule::Veto,
            two_level: TwoLevelNoise { far: 1.0, clip: 0.0 },
            ..graded(4.0)
        };
        assert_eq!(veto.base().0, CLEANED_STRENGTH);
    }

    #[test]
    fn the_two_level_rule_reads_the_noise_where_it_is() {
        // An antialiased flat logo read as noisy at mid gray (its outlines), a black-and-white
        // drawing with uniform noise read at the floor, and a noisy gray image (research 15 §4).
        let two = |mid: f64, far: f64, clip: f64| Signature {
            two_level: TwoLevelNoise { far, clip },
            rule: NoiseRule::TwoLevel,
            ..sig(false, mid)
        };
        assert_eq!(two(4.5, 0.0, 0.0).base(), (0.0, CleanupReason::Clean));
        assert_eq!(two(0.5, 1.2, 3.4).base(), (CLEANED_STRENGTH, CleanupReason::Noisy));
        assert_eq!(two(10.0, 9.8, 0.0).base(), (CLEANED_STRENGTH, CleanupReason::Noisy));
        // The rule off: the noise at mid gray.
        assert_eq!(sig(false, 4.5).base(), (CLEANED_STRENGTH, CleanupReason::Noisy));
        // The user's factor on the noise scales the two levels too.
        assert_eq!(Signature { noise_factor: 0.5, ..two(0.5, 1.2, 3.4) }.base().0, 0.0);
        // The veto: the noise at mid gray, unless the two levels read none.
        let veto = |mid: f64, far: f64| Signature { rule: NoiseRule::Veto, ..two(mid, far, 0.0) };
        assert_eq!(veto(4.5, 0.0).base().1, CleanupReason::Clean);
        assert!(veto(4.5, 0.0).vetoed());
        assert_eq!(veto(4.5, 1.2).base().1, CleanupReason::Noisy);
        assert_eq!(veto(0.5, 3.4).base().1, CleanupReason::Clean, "the veto adds nothing");
    }

    #[test]
    fn the_clean_up_attenuates_the_noise_it_removes() {
        // Noise of 10 codes at mid gray: the clean-up at 0.7 leaves a fraction of it; strong noise
        // (far above the color scale) passes almost untouched; deterministic.
        let g = attenuation(0.5, 10.0 / 255.0, CLEANED_STRENGTH, 0);
        assert!(g > 0.05 && g < 0.8, "{g}");
        assert_eq!(g.to_bits(), attenuation(0.5, 10.0 / 255.0, CLEANED_STRENGTH, 0).to_bits());
        assert!(attenuation(0.5, 60.0 / 255.0, CLEANED_STRENGTH, 1) > g);
        assert!(attenuation(0.5, 10.0 / 255.0, 1.0, 0) <= g + 1e-9);
    }

    #[test]
    fn detail_never_turns_a_zero_into_a_clean_up() {
        for hq in [false, true] {
            for i in 0..=20 {
                let o = Options { detail: i as f32 / 20.0, hq, ..Options::default() };
                assert_eq!(sig(false, 1.0).strength(&o), 0.0);
                assert!(sig(true, 1.0).strength(&o) > 0.0);
            }
        }
    }

    #[test]
    fn with_hq_off_detail_moves_the_strength_only_across_a_band() {
        let at =
            |detail: f32, hq: bool| sig(true, 0.0).strength(&Options { detail, hq, ..Options::default() });
        assert_eq!(at(DEFAULT_DETAIL, false), CLEANED_STRENGTH);
        assert_eq!(at(DEFAULT_DETAIL, true), CLEANED_STRENGTH, "the default is the same with HQ on");
        assert_eq!(at(0.4, false), at(0.65, false));
        assert_eq!(at(0.0, false), at(0.3, false));
        assert_eq!(at(0.7, false), at(1.0, false));
        assert!(at(0.3, false) > at(0.4, false) && at(0.65, false) > at(0.7, false));
        // HQ on: continuous, monotone, equal to the bands at their positions.
        let mut last = at(0.0, true);
        for i in 1..=100 {
            let s = at(i as f32 / 100.0, true);
            assert!(s <= last + 1e-6, "{i}");
            last = s;
        }
        for (k, p) in BAND_POSITIONS.into_iter().enumerate() {
            let band = [0.0, 0.5, 1.0][k];
            assert!((at(p, true) - at(band, false)).abs() < 1e-6);
        }
        // The key follows the strength: the same band, the same key.
        let key = |detail: f32, hq: bool| settings_key(&Options { detail, hq, ..Options::default() });
        assert_eq!(key(0.4, false), key(0.65, false));
        assert_ne!(key(0.3, false), key(0.4, false));
        assert_ne!(key(0.4, true), key(0.41, true));
    }
}
