//! Solve one image and print the result (and how it compares with the truth
//! file, if there is one next to the image).
//!
//!   cargo run --release --example solve_file -- ../../testdata/16mm_carina.jpg
//!
//! Options: --db <dir> (default ../assets/solver), --lens 16|50 (default:
//! from EXIF), --stars (print every detected star)

#![allow(unused)]

mod common;

use rust_lib_plate_solve::engine::{self, camera, database, DetectionConfig};

struct Args {
    image: std::path::PathBuf,
    db_dir: std::path::PathBuf,
    lens: Option<f64>,
    print_stars: bool,
}

fn parse_args() -> Args {
    todo!()
}

fn main() {
    // TODO:
    // 1. parse_args
    // 2. pick the lens profile: --lens, else EXIF focal length
    //    (engine::image::load_jpeg gives you ImageMeta), else error
    // 3. database::SolverDb::load(&profile.database_path)
    // 4. engine::solve_jpeg_file(...)
    // 5. print: stars detected, RA/Dec (also as h:m:s / d:m:s), roll, FOV,
    //    matched stars, RMSE, timings
    // 6. if common::truth::truth_path_for(image) exists:
    //       score_solution + score_detection, print PASS/FAIL with errors
    let _args = parse_args();
    todo!()
}
