//! Automatic choice of the image type (docs/UI.md, step 1): logo, illustration or photo, from
//! what the analysis measured. The engine traces every preset alike since P8 (§16), so the
//! choice changes no output: it is reported, saved with the settings and used by the interface.
//! The rules are calibrated on the benchmark, where each folder has an intended type
//! (`openvectorizer presets`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Preset;

/// What the choice reads.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PresetFeatures {
    /// Source colors of the posterization that cover at least [`COLOR_SHARE`] of the pixels
    /// each.
    pub colors: u32,
    /// Share of the region boundaries that no edge explains (posterization edges: gradients,
    /// shading, texture).
    pub soft: f64,
    /// Share of the tiles busier than the image's median (§12.2).
    pub busy: f64,
    /// Thin strokes per megapixel (§5.7): line work.
    pub strokes: f64,
    pub jpeg: bool,
    pub pixel_art: bool,
}

/// The type chosen, with its confidence (0.5: a coin toss, 1: far from every threshold).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PresetChoice {
    pub preset: Preset,
    pub confidence: f64,
    pub features: PresetFeatures,
}

/// \[taste] Share of the pixels a counted color must cover (under it: anti-aliasing, specks).
pub const COLOR_SHARE: f64 = 0.003;
/// \[calibration] Photo: many colors, soft boundaries (shading, gradients) and much fine line
/// work (texture), all three (`openvectorizer presets`).
pub const PHOTO_COLORS: u32 = 10;
pub const PHOTO_SOFT: f64 = 0.14;
pub const PHOTO_STROKES: f64 = 2000.0;
/// \[calibration] Illustration: more colors than a logo, or shading with several colors, or the
/// dense hatching of an engraving (of two colors at least: the grain of a noisy one-color
/// image passes for strokes).
pub const ILLUSTRATION_COLORS: u32 = 7;
pub const ILLUSTRATION_SOFT: f64 = 0.12;
pub const ILLUSTRATION_SOFT_COLORS: u32 = 5;
pub const ILLUSTRATION_STROKES: f64 = 5000.0;
/// \[taste] Width of the margins around the thresholds that map to the confidence (relative).
const MARGIN: f64 = 0.5;

/// Confidence from how far `v` is from `threshold`, relative to it (0.5 at the threshold).
fn sureness(v: f64, threshold: f64) -> f64 {
    let d = ((v - threshold) / (threshold * MARGIN)).abs();
    0.5 + 0.5 * d.min(1.0)
}

/// The image type for the features `f`.
pub fn choose(f: PresetFeatures) -> PresetChoice {
    let colors = f64::from(f.colors);
    let photo = [
        sureness(colors, f64::from(PHOTO_COLORS)),
        sureness(f.soft, PHOTO_SOFT),
        sureness(f.strokes, PHOTO_STROKES),
    ];
    let (preset, confidence) = if f.pixel_art {
        (Preset::Logo, 1.0)
    } else if f.colors >= PHOTO_COLORS && f.soft >= PHOTO_SOFT && f.strokes >= PHOTO_STROKES {
        (Preset::Photo, photo.into_iter().fold(1.0, f64::min))
    } else {
        let shaded = f.soft >= ILLUSTRATION_SOFT && f.colors >= ILLUSTRATION_SOFT_COLORS;
        let reasons = [
            (f.colors >= ILLUSTRATION_COLORS, sureness(colors, f64::from(ILLUSTRATION_COLORS))),
            (shaded, sureness(f.soft, ILLUSTRATION_SOFT)),
            (f.strokes >= ILLUSTRATION_STROKES && f.colors >= 2, sureness(f.strokes, ILLUSTRATION_STROKES)),
        ];
        if reasons.iter().any(|r| r.0) {
            // As sure as its clearest reason.
            let c = reasons.iter().filter(|r| r.0).map(|r| r.1).fold(0.5, f64::max);
            (Preset::Illustration, c)
        } else {
            // As sure as the closest call.
            (Preset::Logo, reasons.iter().map(|r| r.1).fold(1.0, f64::min))
        }
    };
    PresetChoice { preset, confidence, features: f }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn features(colors: u32, soft: f64, strokes: f64) -> PresetFeatures {
        PresetFeatures { colors, soft, busy: 0.0, strokes, jpeg: false, pixel_art: false }
    }

    #[test]
    fn few_flat_colors_are_a_logo_shading_an_illustration_a_soft_rich_image_a_photo() {
        assert_eq!(choose(features(3, 0.05, 0.0)).preset, Preset::Logo);
        assert_eq!(choose(features(30, 0.1, 100.0)).preset, Preset::Illustration);
        assert_eq!(choose(features(6, 0.4, 0.0)).preset, Preset::Illustration);
        assert_eq!(choose(features(2, 0.0, 9000.0)).preset, Preset::Illustration);
        assert_eq!(choose(features(16, 0.5, 3000.0)).preset, Preset::Photo);
        let c = choose(features(3, 0.05, 0.0)).confidence;
        assert!((0.5..=1.0).contains(&c), "{c}");
    }
}
