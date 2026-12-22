//! Reading the .json truth files written by tools/make_starfield.py and
//! scoring solver/detector output against them.
//!
//! Suggested crates (as [dev-dependencies]): serde (derive), serde_json.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use rust_lib_plate_solve::engine::{DetectedStar, Solution};

/// The parts of a truth file we use. Field names match the JSON keys.
/// TODO: #[derive(serde::Deserialize)] on these structs.
#[derive(Debug, Clone)]
pub struct Truth {
    pub image: String,
    pub synthetic: bool,
    pub label: String,
    pub lens_focal_mm: f64,
    pub width: u32,
    pub height: u32,
    pub center: TruthCenter,
    pub roll_deg: f64,
    pub fov_deg: [f64; 2],
    pub pixel_scale_arcsec: f64,
    pub distortion: TruthDistortion,
    pub trail_px: f64,
    pub limit_mag: f64,
    pub stars: Vec<TruthStar>,
}

#[derive(Debug, Clone)]
pub struct TruthCenter {
    pub ra_deg: f64,
    pub dec_deg: f64,
}

#[derive(Debug, Clone)]
pub struct TruthDistortion {
    pub k1: f64,
}

#[derive(Debug, Clone)]
pub struct TruthStar {
    pub id: String,
    pub name: String,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub mag: f64,
    pub x: f64,
    pub y: f64,
}

/// "foo/16mm_carina.jpg" -> "foo/16mm_carina.json"
pub fn truth_path_for(image: &Path) -> PathBuf {
    let _ = image;
    todo!()
}

pub fn load_truth(path: &Path) -> Result<Truth, Box<dyn std::error::Error>> {
    let _ = path;
    todo!()
}

/// Pass/fail limits for a solve.
#[derive(Debug, Clone, Copy)]
pub struct Tolerances {
    pub centre_arcmin: f64,
    pub roll_deg: f64,
    pub fov_percent: f64,
}

impl Default for Tolerances {
    fn default() -> Self {
        todo!("e.g. 2 arcmin, 0.2 deg, 1 %")
    }
}

/// How far a solution is from the truth.
#[derive(Debug, Clone, Copy)]
pub struct SolveScore {
    pub centre_error_arcmin: f64,
    pub roll_error_deg: f64,
    pub fov_error_percent: f64,
    pub pass: bool,
}

pub fn score_solution(sol: &Solution, truth: &Truth, tol: &Tolerances) -> SolveScore {
    // TODO: use engine::geometry::angular_separation_deg and wrap_angle_deg.
    let _ = (sol, truth, tol);
    todo!()
}

/// How well the detector found the catalogue stars.
#[derive(Debug, Clone, Copy)]
pub struct DetectionScore {
    /// Fraction of the brightest N truth stars that were detected.
    pub recall_brightest: f64,
    /// Detections with no truth star nearby (noise, hot pixels...).
    pub unmatched_detections: usize,
    /// Median centroid error of matched stars, in pixels.
    pub median_offset_px: f64,
}

/// Match detections to truth stars within `radius_px`, scoring the
/// brightest `n_brightest` truth stars.
pub fn score_detection(
    detected: &[DetectedStar],
    truth: &Truth,
    n_brightest: usize,
    radius_px: f64,
) -> DetectionScore {
    let _ = (detected, truth, n_brightest, radius_px);
    todo!()
}
