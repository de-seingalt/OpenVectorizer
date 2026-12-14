//! A correctly rounded `hypot` for moderate arguments: the "corrected" algorithm of C. F. Borges,
//! "An improved algorithm for hypot(a, b)", ACM Transactions on Mathematical Software 47 (1),
//! 2021 (arXiv:1904.09481), without fused multiply-add. Only IEEE `+ - * /` and `sqrt`: the same
//! bits everywhere.

use super::hypot;

/// \[numeric] Bounds of the arguments the correction handles without scaling (2^±500): their
/// squares neither overflow nor lose bits to underflow. Outside them, [`hypot`].
const LARGE: f64 = f64::from_bits(0x5f30_0000_0000_0000);
const SMALL: f64 = f64::from_bits(0x20b0_0000_0000_0000);

/// `√(x² + y²)`, correctly rounded in nearly every case (it gives the bits of a correctly
/// rounded `hypot`, such as recent glibc's, on dense samples), so that a measurement shared with
/// tools that use the platform's `hypot` (the benchmark) gives the same bits. Outside 2^±500,
/// [`hypot`] (about 1 ulp).
pub fn hypot_corrected(x: f64, y: f64) -> f64 {
    let (ax, ay) = if x.abs() >= y.abs() { (x.abs(), y.abs()) } else { (y.abs(), x.abs()) };
    if ax.is_nan() || ax > LARGE || (ay != 0.0 && ay < SMALL) {
        return hypot(x, y);
    }
    if ay == 0.0 {
        return ax;
    }
    let h = (ax * ax + ay * ay).sqrt();
    // The residual of h² − x² − y², split as in the paper by the size of y against h.
    let (t1, t2) = if h <= 2.0 * ay {
        let delta = h - ay;
        (ax * (2.0 * delta - ax), (delta - 2.0 * (ax - ay)) * delta)
    } else {
        let delta = h - ax;
        (2.0 * delta * (ax - 2.0 * ay), (4.0 * delta - ay) * ay + delta * delta)
    };
    h - (t1 + t2) / (2.0 * h)
}
