//! Local complexity of the image (docs/ALGORITHM.md §12.2 point 3, M10): how busy each part of
//! the image is, from the density of its edge points. In a texture (foliage, grain, hatching),
//! edges are a few pixels apart and the boundaries they bound are not drawn shapes: the tracing
//! looks for less geometry there.

use super::EdgePoints;

/// \[technique] Side of the tiles (px).
pub const TILE: u32 = 32;
/// \[calibration] Density of edge points (per px²) at which a part of the image starts to count as busy: an
/// edge every 21 px (calibration on the "local adaptation" scene of §13.2: the badge of a logo,
/// dots included, stays under it; foliage is 1.5 to 3 times over).
pub const DENSITY_REF: f64 = 0.047;

/// The busyness `κ_loc` of each tile: `max(0, d / max(DENSITY_REF, median) − 1)`, where d is the
/// density of edge points over the tile and its eight neighbors and the median is over the tiles
/// of the image.
#[derive(Debug, Clone, Default)]
pub struct Busy {
    tiles_w: u32,
    tiles_h: u32,
    kappa: Vec<f32>,
}

impl Busy {
    pub fn new(points: &EdgePoints, width: u32, height: u32) -> Self {
        let (tw, th) = (width.div_ceil(TILE), height.div_ceil(TILE));
        let mut count = vec![0u32; (tw * th) as usize];
        for (&x, &y) in points.x.iter().zip(&points.y) {
            let (tx, ty) =
                (((x.max(0.0) as u32) / TILE).min(tw - 1), ((y.max(0.0) as u32) / TILE).min(th - 1));
            count[(ty * tw + tx) as usize] += 1;
        }
        let mut density = vec![0.0f64; count.len()];
        for ty in 0..th {
            for tx in 0..tw {
                let (mut n, mut area) = (0u32, 0u32);
                for y in ty.saturating_sub(1)..=(ty + 1).min(th - 1) {
                    for x in tx.saturating_sub(1)..=(tx + 1).min(tw - 1) {
                        n += count[(y * tw + x) as usize];
                        let w = (width - x * TILE).min(TILE);
                        let h = (height - y * TILE).min(TILE);
                        area += w * h;
                    }
                }
                density[(ty * tw + tx) as usize] = f64::from(n) / f64::from(area);
            }
        }
        // Busy compared with the image itself (§12.2: normalized by the median of the image), and
        // never below the reference: a small icon, all of whose tiles are crowded, is not a texture.
        let mut sorted = density.clone();
        let k = sorted.len() / 2;
        let median = *sorted.select_nth_unstable_by(k, f64::total_cmp).1;
        let reference = median.max(DENSITY_REF);
        let kappa = density.iter().map(|&d| (d / reference - 1.0).max(0.0) as f32).collect();
        Busy { tiles_w: tw, tiles_h: th, kappa }
    }

    /// `κ_loc` at (x, y) (image px; 0 outside the map).
    pub fn at(&self, x: f64, y: f64) -> f64 {
        if self.kappa.is_empty() || !(x >= 0.0 && y >= 0.0) {
            return 0.0;
        }
        let (tx, ty) = (((x as u32) / TILE).min(self.tiles_w - 1), ((y as u32) / TILE).min(self.tiles_h - 1));
        f64::from(self.kappa[(ty * self.tiles_w + tx) as usize])
    }

    /// Columns, rows and `κ_loc` of each tile of [`TILE`] px (row-major).
    pub fn tiles(&self) -> (u32, u32, &[f32]) {
        (self.tiles_w, self.tiles_h, &self.kappa)
    }

    /// Whether some tile is busy.
    pub fn any(&self) -> bool {
        self.kappa.iter().any(|&k| k > 0.0)
    }
}
