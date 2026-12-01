//! Reduction of an image above the pixel cap of the quality mode (docs/ALGORITHME.md §12.5): area
//! resampling, each output pixel the mean of the source area it covers.

use crate::RgbaImage;

/// The size of `image` reduced to at most `cap` pixels, if it exceeds it: the same aspect ratio,
/// rounded to whole pixels (at least 1 × 1).
pub fn reduced_size(width: u32, height: u32, cap: u64) -> Option<(u32, u32)> {
    let pixels = u64::from(width) * u64::from(height);
    if cap == 0 || pixels <= cap {
        return None;
    }
    let f = (cap as f64 / pixels as f64).sqrt();
    let w = ((f64::from(width) * f).floor() as u32).max(1);
    let h = ((f64::from(height) * f).floor() as u32).max(1);
    Some((w, h))
}

/// Weights of the source pixels covered by each output pixel along one axis: output pixel `o`
/// covers [o·k, (o + 1)·k) of the source, `k = src / dst`; each source pixel counts for the length
/// of its overlap. Returned as (first source pixel, weights) per output pixel.
fn footprints(src: u32, dst: u32) -> Vec<(usize, Vec<f32>)> {
    let k = f64::from(src) / f64::from(dst);
    (0..dst)
        .map(|o| {
            let (a, b) = (f64::from(o) * k, (f64::from(o) + 1.0) * k);
            let first = a.floor() as usize;
            let last = (b.ceil() as usize).min(src as usize);
            let weights = (first..last)
                .map(|s| {
                    let (lo, hi) = (a.max(s as f64), b.min(s as f64 + 1.0));
                    ((hi - lo).max(0.0) / k) as f32
                })
                .collect();
            (first, weights)
        })
        .collect()
}

/// `image` resampled to `width × height` (smaller) by area averaging, colours premultiplied by
/// their opacity (a transparent pixel lends no colour to its neighbours).
///
/// # Panics
/// Never: the output buffer has the requested size.
pub fn reduce(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let (sw, sh) = (image.width() as usize, image.height() as usize);
    let px = image.data().as_chunks::<4>().0;
    let across = footprints(image.width(), width);
    let down = footprints(image.height(), height);
    // Horizontal pass on premultiplied values, then vertical.
    let mut rows = vec![[0.0f32; 4]; width as usize * sh];
    for y in 0..sh {
        let src = &px[y * sw..(y + 1) * sw];
        for (x, (first, weights)) in across.iter().enumerate() {
            let mut acc = [0.0f32; 4];
            for (k, &wt) in weights.iter().enumerate() {
                let p = src[first + k];
                let a = f32::from(p[3]) / 255.0;
                for c in 0..3 {
                    acc[c] += f32::from(p[c]) * a * wt;
                }
                acc[3] += a * wt;
            }
            rows[y * width as usize + x] = acc;
        }
    }
    let mut out = Vec::with_capacity(width as usize * height as usize * 4);
    for (first, weights) in &down {
        for x in 0..width as usize {
            let mut acc = [0.0f32; 4];
            for (k, &wt) in weights.iter().enumerate() {
                let r = rows[(first + k) * width as usize + x];
                for c in 0..4 {
                    acc[c] += r[c] * wt;
                }
            }
            let a = acc[3];
            let colour = |v: f32| if a > 0.0 { (v / a).round().clamp(0.0, 255.0) as u8 } else { 0 };
            out.extend_from_slice(&[
                colour(acc[0]),
                colour(acc[1]),
                colour(acc[2]),
                (a * 255.0).round().clamp(0.0, 255.0) as u8,
            ]);
        }
    }
    RgbaImage::new(width, height, out).expect("the buffer has the requested size")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reduced_size_keeps_the_cap_and_the_aspect() {
        assert_eq!(reduced_size(1000, 1000, 2_000_000), None);
        let (w, h) = reduced_size(4000, 3000, 4_000_000).expect("reduced");
        assert!(u64::from(w) * u64::from(h) <= 4_000_000);
        assert_eq!((w, h), (2309, 1732));
    }

    #[test]
    fn area_averaging_keeps_means_and_flat_colours() {
        // 6 × 2: left half red, right half blue; reduced to 2 × 1 then 3 × 1 (a mixed middle).
        let mut data = Vec::new();
        for _ in 0..2 {
            for x in 0..6 {
                data.extend_from_slice(if x < 3 { &[200, 10, 10, 255] } else { &[10, 10, 200, 255] });
            }
        }
        let img = RgbaImage::new(6, 2, data).expect("image");
        let two = reduce(&img, 2, 1);
        assert_eq!(two.data(), &[200, 10, 10, 255, 10, 10, 200, 255]);
        let three = reduce(&img, 3, 1);
        assert_eq!(&three.data()[4..8], &[105, 10, 105, 255]);
        // A transparent pixel lends no colour.
        let img = RgbaImage::new(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 0]).expect("image");
        assert_eq!(reduce(&img, 1, 1).data(), &[255, 0, 0, 128]);
    }
}
