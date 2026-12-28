//! Tests for engine::database.
//!
//! These write a tiny fake star catalogue in tetra3's Gaia format, so the real
//! 17 MB catalogue is not needed.
//!
//! Run with:  cargo test --release --test database_tests

use std::path::{Path, PathBuf};

use rust_lib_plate_solve::engine::camera::{lens_profiles, LensProfile};
use rust_lib_plate_solve::engine::database::{
    config_for_profile, generate, DatabaseConfig, SolverDb,
};
use rust_lib_plate_solve::engine::SolveError;

// ===========================================================================
// Helpers
// ===========================================================================

/// A file in the temp folder that is deleted when the test ends.
struct TempFile(PathBuf);

impl TempFile {
    /// `name` must be different in every test, because tests run in parallel.
    fn new(name: &str) -> Self {
        let file = format!("plate_solve_{}_{name}", std::process::id());
        TempFile(std::env::temp_dir().join(file))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Write `count` stars spread evenly over the sky, magnitudes 1.0 to 6.0.
fn write_catalogue(path: &Path, count: u32) {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GDR3");
    bytes.extend_from_slice(&1u32.to_le_bytes()); // format version
    bytes.extend_from_slice(&(count as u64).to_le_bytes());
    for i in 0..count {
        // Golden-angle spiral: even coverage without a regular grid
        let ra = (i as f64 * 137.507_764) % 360.0;
        let dec = (1.0 - 2.0 * (i as f64 + 0.5) / count as f64)
            .asin()
            .to_degrees();
        let mag = 1.0 + 5.0 * ((i * 7919) % count) as f32 / count as f32;
        bytes.extend_from_slice(&(i as i64 + 1).to_le_bytes());
        bytes.extend_from_slice(&ra.to_le_bytes());
        bytes.extend_from_slice(&dec.to_le_bytes());
        bytes.extend_from_slice(&mag.to_le_bytes());
        bytes.extend_from_slice(&0f32.to_le_bytes()); // proper motion, RA
        bytes.extend_from_slice(&0f32.to_le_bytes()); // proper motion, Dec
    }
    std::fs::write(path, bytes).unwrap();
}

fn small_config() -> DatabaseConfig {
    DatabaseConfig {
        min_fov_deg: 37.0,
        max_fov_deg: 45.0,
        star_max_magnitude: Some(6.5),
        epoch_year: 2027.0,
        pattern_max_error: None,
    }
}

fn small_db(name: &str) -> SolverDb {
    let catalogue = TempFile::new(name);
    write_catalogue(&catalogue.0, 1000);
    generate(&catalogue.0, &small_config()).unwrap()
}

fn profile(focal: f64) -> LensProfile {
    lens_profiles(Path::new("db"))
        .into_iter()
        .find(|p| p.focal_length_mm == focal)
        .unwrap()
}

// ===========================================================================
// config_for_profile
// ===========================================================================

#[test]
fn config_16mm_uses_the_cropped_fov() {
    // Centre half of a 16 mm frame: 2 * atan(0.5 * 23.5 / 32) = 40.33 deg
    let cfg = config_for_profile(&profile(16.0));
    assert!((cfg.min_fov_deg - 36.30).abs() < 0.02, "{cfg:?}");
    assert!((cfg.max_fov_deg - 44.37).abs() < 0.02, "{cfg:?}");
}

#[test]
fn config_50mm_uses_the_full_frame() {
    // 2 * atan(23.5 / 100) = 26.45 deg
    let cfg = config_for_profile(&profile(50.0));
    assert!((cfg.min_fov_deg - 23.80).abs() < 0.02, "{cfg:?}");
    assert!((cfg.max_fov_deg - 29.09).abs() < 0.02, "{cfg:?}");
}

#[test]
fn configs_cover_the_fovs_measured_from_real_photos() {
    // real_solutions.csv: 73.5 deg full frame (16 mm) and 25.4 deg (50 mm)
    let cropped = 2.0
        * (0.5 * (73.5f64.to_radians() / 2.0).tan())
            .atan()
            .to_degrees();
    for (focal, measured) in [(16.0, cropped), (50.0, 25.4)] {
        let cfg = config_for_profile(&profile(focal));
        assert!(
            cfg.min_fov_deg < measured && measured < cfg.max_fov_deg,
            "{focal} mm: {measured} not in {cfg:?}"
        );
    }
}

// ===========================================================================
// generate / describe
// ===========================================================================

#[test]
fn generate_and_describe() {
    let text = small_db("describe").describe();
    assert!(text.contains("FOV 37.0-45.0 deg"), "{text}");
    assert!(text.contains("1000 stars to mag 6.5"), "{text}");
    assert!(!text.contains(" 0 patterns"), "{text}");
}

#[test]
fn magnitude_limit_drops_faint_stars() {
    let catalogue = TempFile::new("maglimit");
    write_catalogue(&catalogue.0, 1000);
    let cfg = DatabaseConfig {
        star_max_magnitude: Some(3.499),
        ..small_config()
    };
    // Magnitudes are spread evenly over 1.0..6.0, so half are below 3.5
    let text = generate(&catalogue.0, &cfg).unwrap().describe();
    assert!(text.contains(" 500 stars"), "{text}");
}

#[test]
fn generate_reports_missing_catalogue_as_io() {
    let result = generate(Path::new("no_such_catalogue.bin"), &small_config());
    assert!(matches!(result, Err(SolveError::Io(_))));
}

#[test]
fn generate_rejects_a_file_that_is_not_a_catalogue() {
    let file = TempFile::new("notcatalogue");
    std::fs::write(&file.0, b"this is not a star catalogue").unwrap();
    let result = generate(&file.0, &small_config());
    assert!(matches!(result, Err(SolveError::Database(_))));
}

#[test]
fn generate_rejects_bad_settings() {
    let catalogue = TempFile::new("badsettings");
    write_catalogue(&catalogue.0, 100);
    // Minimum FOV larger than the maximum
    let cfg = DatabaseConfig {
        min_fov_deg: 50.0,
        ..small_config()
    };
    let result = generate(&catalogue.0, &cfg);
    assert!(matches!(result, Err(SolveError::Database(_))));

    // Shows that pattern_max_error really is passed on to tetra3
    let cfg = DatabaseConfig {
        pattern_max_error: Some(0.9),
        ..small_config()
    };
    let result = generate(&catalogue.0, &cfg);
    assert!(matches!(result, Err(SolveError::Database(_))));
}

#[test]
fn generate_rejects_a_catalogue_with_too_few_stars() {
    let catalogue = TempFile::new("toofew");
    write_catalogue(&catalogue.0, 3); // a pattern needs 4
    let result = generate(&catalogue.0, &small_config());
    assert!(matches!(result, Err(SolveError::Database(_))));
}

// ===========================================================================
// save / load / from_bytes
// ===========================================================================

#[test]
fn save_then_load_gives_the_same_database() {
    let db = small_db("roundtrip_cat");
    let (first, second) = (TempFile::new("first_db"), TempFile::new("second_db"));
    db.save(&first.0).unwrap();
    let loaded = SolverDb::load(&first.0).unwrap();
    assert_eq!(loaded.describe(), db.describe());

    // Saving the loaded copy must reproduce the file byte for byte
    loaded.save(&second.0).unwrap();
    assert!(std::fs::read(&first.0).unwrap() == std::fs::read(&second.0).unwrap());
}

#[test]
fn load_reports_missing_file_as_io() {
    let result = SolverDb::load(Path::new("no_such_database.bin"));
    assert!(matches!(result, Err(SolveError::Io(_))));
}

#[test]
fn damaged_database_is_an_error_not_a_panic() {
    let file = TempFile::new("damaged_db");
    small_db("damaged_cat").save(&file.0).unwrap();
    let bytes = std::fs::read(&file.0).unwrap();
    let half = bytes[..bytes.len() / 2].to_vec(); // e.g. an interrupted copy

    for bad in [half, Vec::new(), b"not a database".to_vec()] {
        let result = SolverDb::from_bytes(bad);
        assert!(matches!(result, Err(SolveError::Database(_))));
    }
}
