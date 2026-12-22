//! Build the solver databases for your lenses (run on the PC, once).
//!
//!   cargo run --release --example build_db -- \
//!       --catalogue ../../tools/hip2.dat --out ../assets/solver --lens all
//!
//! Writes one database per lens profile, e.g. solver_16mm.bin, solver_50mm.bin.

#![allow(unused)]

use rust_lib_plate_solve::engine::{camera, database};

/// Command-line options.
struct Args {
    catalogue: std::path::PathBuf,
    out_dir: std::path::PathBuf,
    /// "16", "50" or "all"
    lens: String,
}

fn parse_args() -> Args {
    // TODO: read std::env::args (or add the `clap` crate as a dev-dependency).
    todo!()
}

fn main() {
    // TODO:
    // 1. parse_args
    // 2. camera::lens_profiles(&out_dir), filtered by --lens
    // 3. for each profile:
    //      cfg = database::config_for_profile(&profile)
    //      db  = database::generate(&catalogue, &cfg)      (time it)
    //      db.save(&profile.database_path)
    //      print db.describe() and the file size
    let _args = parse_args();
    todo!()
}
