//! Solve every image in a folder and score each against its truth file.
//! This is the Phase 1 "definition of done" check.
//!
//!   cargo run --release --example eval_testset -- ../../testdata
//!
//! Prints one row per image and a summary; exits with code 1 if any
//! non-"hard" image fails, so it can run in CI later.

#![allow(unused)]

mod common;

use rust_lib_plate_solve::engine::{self, camera, database, DetectionConfig};

/// One row of the results table.
struct Row {
    image: String,
    lens_mm: f64,
    stars_detected: usize,
    detection_recall: f64,
    centre_error_arcmin: Option<f64>,
    roll_error_deg: Option<f64>,
    total_ms: f64,
    pass: bool,
    /// Solver error message if it failed outright.
    error: Option<String>,
}

fn print_table(rows: &[Row]) {
    todo!()
}

fn print_summary(rows: &[Row]) {
    // TODO: pass rate per lens, worst centre error, median and max time.
    todo!()
}

fn main() {
    // TODO:
    // 1. folder from args; list *.jpg files that have a matching .json
    // 2. load each lens's database ONCE up front (loading is the slow part)
    // 3. for each image: pick profile from truth.lens_focal_mm, solve, score
    // 4. print_table, print_summary
    // 5. std::process::exit(1) if any image without "hard" in its name failed
    todo!()
}
