//! Raster building blocks (docs/ALGORITHM.md §14.1): image planes, color conversion, noise
//! model, input classification, Gaussian filters, pyramid, and the exact-coverage rasterizer.

pub mod classify;
pub mod cleanup;
pub mod colorfulness;
pub mod coverage;
pub mod gauss;
pub mod noise;
pub mod oklab;
pub mod plane;
pub mod pyramid;
pub mod resample;
pub mod two_level;

pub use coverage::Coverage;
pub use plane::Plane;

#[cfg(test)]
mod tests;
