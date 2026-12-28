//! Tests for engine::solve.
//!
//! These make up a sky, "photograph" it using the same projection as
//! make_starfield.py, and check that the solver recovers the pointing. No
//! image or catalogue files are needed.
//!
//! Run with:  cargo test --release --test solve_tests

use std::path::Path;
use std::sync::OnceLock;

use rust_lib_plate_solve::engine::camera::{lens_profiles, CameraModel};
use rust_lib_plate_solve::engine::database::{generate, DatabaseConfig, SolverDb};
use rust_lib_plate_solve::engine::geometry::{wrap_angle_deg, SkyCoord, Vec3};
use rust_lib_plate_solve::engine::solve::{crop_fraction, default_options, solve_stars};
use rust_lib_plate_solve::engine::{DetectedStar, LensDistortion, Solution, SolveError};

// ===========================================================================
// Helpers
// ===========================================================================

const NO_DISTORTION: LensDistortion = LensDistortion {
    k1: 0.0,
    k2: 0.0,
    p1: 0.0,
    p2: 0.0,
};

struct SkyStar {
    pos: SkyCoord,
    mag: f64,
}

/// Repeatable pseudo-random numbers in 0..1 (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// 5000 stars scattered over the whole sky, with many more faint than bright.
fn sky() -> &'static [SkyStar] {
    static SKY: OnceLock<Vec<SkyStar>> = OnceLock::new();
    SKY.get_or_init(|| {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        (0..5000)
            .map(|_| SkyStar {
                pos: SkyCoord::new(
                    360.0 * rng.next(),
                    (2.0 * rng.next() - 1.0).asin().to_degrees(),
                ),
                mag: 6.0 + 2.0 * rng.next().max(1e-3).log10(),
            })
            .collect()
    })
}

/// Build a database of our sky by writing it in tetra3's Gaia file format.
fn build_db(name: &str, min_fov_deg: f64, max_fov_deg: f64) -> SolverDb {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GDR3");
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&(sky().len() as u64).to_le_bytes());
    for (i, star) in sky().iter().enumerate() {
        bytes.extend_from_slice(&(i as i64 + 1).to_le_bytes());
        bytes.extend_from_slice(&star.pos.ra_deg.to_le_bytes());
        bytes.extend_from_slice(&star.pos.dec_deg.to_le_bytes());
        bytes.extend_from_slice(&(star.mag as f32).to_le_bytes());
        bytes.extend_from_slice(&[0u8; 8]); // no proper motion
    }
    let file = format!("plate_solve_solve_{}_{name}.bin", std::process::id());
    let path = std::env::temp_dir().join(file);
    std::fs::write(&path, bytes).unwrap();
    let cfg = DatabaseConfig {
        min_fov_deg,
        max_fov_deg,
        star_max_magnitude: Some(7.0),
        epoch_year: 2027.0,
        pattern_max_error: None,
    };
    let db = generate(&path, &cfg);
    let _ = std::fs::remove_file(&path);
    db.unwrap()
}

/// The same FOV ranges as the real databases. Built once, shared by all tests.
fn db_16mm() -> &'static SolverDb {
    static DB: OnceLock<SolverDb> = OnceLock::new();
    DB.get_or_init(|| build_db("16", 36.3, 44.4))
}

fn db_50mm() -> &'static SolverDb {
    static DB: OnceLock<SolverDb> = OnceLock::new();
    DB.get_or_init(|| build_db("50", 23.8, 29.1))
}

fn camera(focal_mm: f64) -> CameraModel {
    CameraModel::xt30(focal_mm, 6240, 4160)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a.0 * b.0 + a.1 * b.1 + a.2 * b.2
}

/// Where every star lands in the photo, brightest first. Same maths as
/// `camera_basis` and `project` in make_starfield.py, plus k2, p1 and p2.
fn photograph(
    cam: &CameraModel,
    centre: SkyCoord,
    roll: f64,
    lens: LensDistortion,
) -> Vec<DetectedStar> {
    let (w, h) = (cam.width_px as f64, cam.height_px as f64);
    let f = cam.focal_length_px();
    let half_diagonal = 0.5 * w.hypot(h);
    let (north, east) = centre.glob_ne();
    let (sin, cos) = roll.to_radians().sin_cos();

    let mut stars = Vec::new();
    for star in sky() {
        let v = star.pos.to_vec();
        let (z, n, e) = (dot(v, centre.to_vec()), dot(v, north), dot(v, east));
        if z < 0.1 {
            continue; // behind the camera, or nearly
        }
        // Position with a perfect lens (right, down), corner of frame at r = 1
        let x = f * (-cos * e + sin * n) / z / half_diagonal;
        let y = -f * (cos * n + sin * e) / z / half_diagonal;
        let r2 = x * x + y * y;
        let s = 1.0 + lens.k1 * r2 + lens.k2 * r2 * r2;
        let xd = x * s + 2.0 * lens.p1 * x * y + lens.p2 * (r2 + 2.0 * x * x);
        let yd = y * s + lens.p1 * (r2 + 2.0 * y * y) + 2.0 * lens.p2 * x * y;
        let (px, py) = (w / 2.0 + xd * half_diagonal, h / 2.0 + yd * half_diagonal);
        if px > 0.0 && px < w && py > 0.0 && py < h {
            stars.push(fake_star(px, py, 10f64.powf(-0.4 * star.mag)));
        }
    }
    stars.sort_by(|a, b| b.flux.total_cmp(&a.flux));
    stars
}

fn fake_star(x: f64, y: f64, flux: f64) -> DetectedStar {
    DetectedStar {
        x,
        y,
        flux,
        peak: 0.5,
        npix: 12,
        fwhm_px: 2.0,
        saturated: false,
    }
}

fn assert_pointing(got: &Solution, centre: SkyCoord, roll: f64, max_arcmin: f64) {
    let off = SkyCoord::new(got.ra_deg, got.dec_deg).separation_deg(&centre) * 60.0;
    assert!(off < max_arcmin, "centre is {off:.3}' away from {centre:?}");
    let roll_error = wrap_angle_deg((got.roll_deg, roll)).abs();
    assert!(roll_error < 0.05, "roll {} instead of {roll}", got.roll_deg);
}

// ===========================================================================
// Finding the pointing
// ===========================================================================

#[test]
fn solves_16mm_across_the_sky() {
    let cam = camera(16.0);
    for (ra, dec, roll) in [
        (10.0, 5.0, 0.0),
        (66.2, -22.6, 58.0),
        (161.3, -59.9, -120.0),
        (0.05, 30.0, 179.0), // RA wraps around within the frame
        (201.0, 75.0, 90.0),
    ] {
        let centre = SkyCoord::new(ra, dec);
        let stars = photograph(&cam, centre, roll, NO_DISTORTION);
        let got = solve_stars(&stars, &cam, db_16mm(), &default_options(&cam, None)).unwrap();
        assert_pointing(&got, centre, roll, 0.2);
    }
}

#[test]
fn solves_50mm_at_every_roll() {
    let cam = camera(50.0);
    let centre = SkyCoord::new(101.8, -19.5);
    for step in 0..12 {
        let roll = step as f64 * 30.0 - 180.0;
        let stars = photograph(&cam, centre, roll, NO_DISTORTION);
        let got = solve_stars(&stars, &cam, db_50mm(), &default_options(&cam, None)).unwrap();
        assert_pointing(&got, centre, roll, 0.2);
    }
}

#[test]
fn solves_near_the_south_celestial_pole() {
    let cam = camera(50.0);
    let centre = SkyCoord::new(45.0, -89.5);
    let stars = photograph(&cam, centre, 20.0, NO_DISTORTION);
    let got = solve_stars(&stars, &cam, db_50mm(), &default_options(&cam, None)).unwrap();
    // Roll is poorly defined this close to the pole, so only check the centre
    let off = SkyCoord::new(got.ra_deg, got.dec_deg).separation_deg(&centre) * 60.0;
    assert!(off < 0.2, "{off}'");
}

#[test]
fn reports_the_full_frame_fov_and_scale() {
    // Take the photo at 15.7 mm but tell the solver 16 mm, like the real lens
    let truth = camera(15.7);
    let assumed = camera(16.0);
    let stars = photograph(&truth, SkyCoord::new(66.2, -22.6), 58.0, NO_DISTORTION);
    let opts = default_options(&assumed, None);
    let got = solve_stars(&stars, &assumed, db_16mm(), &opts).unwrap();
    assert!((got.fov_deg - truth.fov_deg().0).abs() < 0.05, "{got:?}");
    assert!((got.pixel_scale_arcsec - truth.pixel_scale_arcsec()).abs() < 0.05);
}

#[test]
fn matches_name_the_right_stars() {
    let cam = camera(50.0);
    let centre = SkyCoord::new(101.8, -19.5);
    let stars = photograph(&cam, centre, 30.0, NO_DISTORTION);
    let got = solve_stars(&stars, &cam, db_50mm(), &default_options(&cam, None)).unwrap();
    assert_eq!(got.matches.len(), got.matched_stars as usize);
    assert!(got.matches.len() > 20, "{} matches", got.matches.len());
    for m in &got.matches {
        // Our catalogue ids are "position in sky() + 1"
        let id: usize = m
            .catalogue_id
            .strip_prefix("Gaia ")
            .unwrap()
            .parse()
            .unwrap();
        let star = &sky()[id - 1];
        assert!(SkyCoord::new(m.ra_deg, m.dec_deg).separation_deg(&star.pos) < 0.001);
        assert!((m.mag - star.mag).abs() < 0.001);
        // ...and that star's light really is at this place in the image
        let flux = 10f64.powf(-0.4 * star.mag);
        assert!(stars.iter().any(|s| {
            s.x == m.image_x && s.y == m.image_y && (s.flux / flux - 1.0).abs() < 1e-9
        }));
    }
}

/// The measured distortion of one of the real lenses.
fn lens_distortion(focal_mm: f64) -> LensDistortion {
    lens_profiles(Path::new(""))
        .iter()
        .find(|p| p.focal_length_mm == focal_mm)
        .and_then(|p| p.distortion)
        .unwrap()
}

#[test]
fn known_distortion_is_removed() {
    let barrel = LensDistortion {
        k1: -0.035, // make_starfield.py's 16 mm lens
        ..NO_DISTORTION
    };
    let centre = SkyCoord::new(66.2, -22.6);
    for (focal, lens, db) in [
        (16.0, barrel, db_16mm()),
        (16.0, lens_distortion(16.0), db_16mm()),
        (50.0, lens_distortion(50.0), db_50mm()),
    ] {
        let cam = camera(focal);
        let stars = photograph(&cam, centre, 58.0, lens);
        let got = solve_stars(&stars, &cam, db, &default_options(&cam, Some(lens))).unwrap();
        assert_pointing(&got, centre, 58.0, 0.1);
        assert!(
            got.rmse_arcsec < 2.0,
            "{focal} mm: rmse {}",
            got.rmse_arcsec
        );
        assert!((got.fov_deg - cam.fov_deg().0).abs() < 0.02, "{focal} mm");
    }
}

#[test]
fn ignoring_the_16mm_distortion_shifts_the_centre() {
    // Shows the correction matters, so the test above can't pass by accident
    let (cam, lens) = (camera(16.0), lens_distortion(16.0));
    let centre = SkyCoord::new(66.2, -22.6);
    let stars = photograph(&cam, centre, 58.0, lens);
    let got = solve_stars(&stars, &cam, db_16mm(), &default_options(&cam, None)).unwrap();
    let off = SkyCoord::new(got.ra_deg, got.dec_deg).separation_deg(&centre) * 60.0;
    assert!(off > 0.5, "centre only moved {off}'");
}

// ===========================================================================
// Cropping
// ===========================================================================

#[test]
fn wide_photos_are_cropped_into_the_database_range() {
    for focal in [12.0, 15.0, 16.0, 18.0, 23.0] {
        let (fov, _) = camera(focal).fov_deg();
        let crop = crop_fraction(fov, db_16mm());
        let half_tan = (fov.to_radians() / 2.0).tan();
        let cropped = 2.0 * (crop * half_tan).atan().to_degrees();
        assert!((36.0..=44.4).contains(&cropped), "{focal} mm -> {cropped}");
    }
    // The 16 mm lens keeps the centre half
    let crop = crop_fraction(camera(16.0).fov_deg().0, db_16mm());
    assert!((crop - 0.5).abs() < 0.01, "{crop}");
}

#[test]
fn photos_already_in_range_are_not_cropped() {
    assert_eq!(crop_fraction(camera(50.0).fov_deg().0, db_50mm()), 1.0);
}

#[test]
fn bright_foreground_outside_the_crop_is_ignored() {
    // 200 "stars" brighter than any real one, all outside the centre half
    let cam = camera(16.0);
    let centre = SkyCoord::new(66.2, -22.6);
    let mut rng = Rng(42);
    let mut stars: Vec<DetectedStar> = (0..200)
        .map(|_| fake_star(6240.0 * rng.next(), 4160.0 - 900.0 * rng.next(), 1e6))
        .collect();
    stars.extend(photograph(&cam, centre, 58.0, NO_DISTORTION));
    let got = solve_stars(&stars, &cam, db_16mm(), &default_options(&cam, None)).unwrap();
    assert_pointing(&got, centre, 58.0, 0.2);
    // Centre half of 6240 x 4160
    for m in &got.matches {
        assert!((m.image_x - 3120.0).abs() < 1580.0 && (m.image_y - 2080.0).abs() < 1053.0);
    }
}

// ===========================================================================
// Failures
// ===========================================================================

#[test]
fn portrait_image_is_rejected() {
    let cam = CameraModel::xt30(50.0, 4160, 6240);
    let result = solve_stars(&[], &cam, db_50mm(), &default_options(&cam, None));
    match result {
        Err(e @ SolveError::InvalidInput(_)) => assert!(e.to_string().contains("portrait")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn bad_fov_is_an_error_not_a_panic() {
    let cam = camera(50.0);
    for fov in [0.0, -5.0, 180.0, f64::NAN] {
        let mut opts = default_options(&cam, None);
        opts.fov_estimate_deg = fov;
        let result = solve_stars(&[], &cam, db_50mm(), &opts);
        assert!(matches!(result, Err(SolveError::InvalidInput(_))), "{fov}");
    }
}

#[test]
fn only_stars_inside_the_crop_count() {
    let cam = camera(16.0);
    let mut stars = vec![fake_star(100.0, 100.0, 9.0); 50]; // all in a corner
    for i in 0..4 {
        stars.push(fake_star(3000.0 + 100.0 * i as f64, 2000.0, 1.0));
    }
    let result = solve_stars(&stars, &cam, db_16mm(), &default_options(&cam, None));
    assert!(
        matches!(
            result,
            Err(SolveError::NotEnoughStars {
                found: 4,
                needed: 5
            })
        ),
        "{result:?}"
    );
}

#[test]
fn random_dots_do_not_match() {
    let cam = camera(50.0);
    let mut rng = Rng(7);
    let stars: Vec<DetectedStar> = (0..60)
        .map(|i| fake_star(6240.0 * rng.next(), 4160.0 * rng.next(), 100.0 - i as f64))
        .collect();
    let result = solve_stars(&stars, &cam, db_50mm(), &default_options(&cam, None));
    assert!(
        matches!(result, Err(SolveError::NoMatch | SolveError::Timeout)),
        "{result:?}"
    );
}

#[test]
fn mirrored_image_does_not_match() {
    let cam = camera(50.0);
    let mut stars = photograph(&cam, SkyCoord::new(101.8, -19.5), 30.0, NO_DISTORTION);
    for s in &mut stars {
        s.x = 6240.0 - s.x;
    }
    let result = solve_stars(&stars, &cam, db_50mm(), &default_options(&cam, None));
    assert!(matches!(result, Err(SolveError::NoMatch)), "{result:?}");
}
