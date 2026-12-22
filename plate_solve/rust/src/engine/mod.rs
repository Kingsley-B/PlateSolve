//! The plate-solving engine.
//!
//! This module is deliberately OUTSIDE `crate::api`, so flutter_rust_bridge
//! does not expose it to Dart. Phase 1 drives it from desktop examples and
//! tests; Phase 2 adds a small `api::solver` wrapper for the app.
//!
//! Pipeline:  JPEG ──image──► GrayImage + ImageMeta
//!                 ──detect──► Vec<DetectedStar>
//!                 ──solve───► Solution (RA, Dec, roll, FOV)
//!
//! Coordinate conventions (identical to tools/make_starfield.py):
//! * Pixel (0,0) is the top-left corner of the top-left pixel; x right, y down.
//! * roll_deg = 0 means north up, east left; positive turns "up" from north
//!   towards east.
//! * RA/Dec in J2000 degrees.

// Skeleton stage: remove this once the functions are implemented.
#![allow(unused_variables, dead_code)]

pub mod camera;
pub mod database;
pub mod detect;
pub mod geometry;
pub mod image;
pub mod solve;
pub mod types;

use std::path::Path;

pub use types::*;

/// Everything produced by one end-to-end solve, for logging and evaluation.
#[derive(Debug, Clone)]
pub struct SolveReport {
    pub meta: ImageMeta,
    /// Stars found in the image, brightest first.
    pub detected: Vec<DetectedStar>,
    pub solution: Solution,
    pub timings: Timings,
}

/// How long each stage took, in milliseconds.
#[derive(Debug, Clone, Copy, Default)]
pub struct Timings {
    pub decode_ms: f64,
    pub detect_ms: f64,
    pub solve_ms: f64,
}

impl Timings {
    pub fn total_ms(&self) -> f64 {
        todo!("sum of the stages")
    }
}

/// Decode a JPEG from disk, detect stars and solve. Desktop convenience
/// wrapper around [`solve_jpeg_bytes`].
pub fn solve_jpeg_file(
    path: &Path,
    db: &database::SolverDb,
    profile: &camera::LensProfile,
    detect_cfg: &DetectionConfig,
) -> Result<SolveReport, SolveError> {
    // TODO: read the file, then call solve_jpeg_bytes.
    let _ = (path, db, profile, detect_cfg);
    todo!()
}

/// The same pipeline from in-memory bytes (what the phone will pass in).
pub fn solve_jpeg_bytes(
    bytes: &[u8],
    db: &database::SolverDb,
    profile: &camera::LensProfile,
    detect_cfg: &DetectionConfig,
) -> Result<SolveReport, SolveError> {
    // TODO:
    // 1. image::decode_jpeg            -> GrayImage + ImageMeta   (time it)
    // 2. camera::CameraModel::xt30      using EXIF focal length if present,
    //                                   else profile.focal_length_mm
    // 3. detect::detect_stars           (time it)
    // 4. build SolveOptions from the camera model (FOV estimate + tolerance)
    // 5. solve::solve_stars             (time it)
    // 6. assemble SolveReport
    let _ = (bytes, db, profile, detect_cfg);
    todo!()
}
