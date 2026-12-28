//! Pattern matching: detected stars -> where the camera was pointing.
//! A thin adapter between our types and the `tetra3` crate.

use tetra3::{Centroid, Distortion, RadialDistortion, SolveConfig, SolveStatus};

use super::camera::CameraModel;
use super::database::SolverDb;
use super::geometry::{SkyCoord, Vec3};
use super::types::{DetectedStar, LensDistortion, Solution, SolveError, SolveOptions, StarMatch};

/// tetra3 needs 4 stars to form a pattern and 1 more to confirm it.
const MIN_STARS: usize = 5;

/// Default FOV tolerance, as a fraction of the FOV.
const FOV_TOLERANCE: f64 = 0.10;

/// Sensible solve options for a camera model. Pass the lens profile's
/// `distortion`, or None to assume a perfect lens.
pub fn default_options(cam: &CameraModel, distortion: Option<LensDistortion>) -> SolveOptions {
    let (fov, _) = cam.fov_deg();
    SolveOptions {
        fov_estimate_deg: fov,
        fov_max_error_deg: Some(fov * FOV_TOLERANCE),
        max_stars: 100,
        timeout_ms: 5000,
        distortion,
    }
}

/// How much of the frame (width and height, about the centre) to solve.
///
/// 1.0 if the photo's FOV is already within the database's range. A wider
/// photo is cropped to the middle of that range: a full 16 mm frame (~73 deg)
/// becomes ~40 deg with the 36-44 deg database. This also drops the edges,
/// where distortion and foreground are worst.
pub fn crop_fraction(fov_deg: f64, db: &SolverDb) -> f64 {
    let min_fov = db.inner.props.min_fov_rad as f64;
    let max_fov = db.inner.props.max_fov_rad as f64;
    let fov = fov_deg.to_radians();
    if fov <= max_fov {
        return 1.0;
    }
    // Image width goes with tan(fov / 2), not with the angle itself.
    let target = (min_fov + max_fov) / 2.0;
    (target / 2.0).tan() / (fov / 2.0).tan()
}

/// Identify the star pattern and return the pointing.
///
/// `stars` must be brightest first and cover the whole frame; cropping
/// happens in here (see [`crop_fraction`]), so callers can't forget it.
pub fn solve_stars(
    stars: &[DetectedStar],
    cam: &CameraModel,
    db: &SolverDb,
    opts: &SolveOptions,
) -> Result<Solution, SolveError> {
    check_input(cam, opts)?;
    let (width, height) = (cam.width_px as f64, cam.height_px as f64);

    // 1. Keep the brightest stars inside the crop. The crop shares the
    //    frame's centre, so the solved centre is still the photo's centre.
    let crop = crop_fraction(opts.fov_estimate_deg, db);
    let used: Vec<&DetectedStar> = stars
        .iter()
        .filter(|s| {
            (s.x - width / 2.0).abs() <= crop * width / 2.0
                && (s.y - height / 2.0).abs() <= crop * height / 2.0
        })
        .take(opts.max_stars)
        .collect();
    if used.len() < MIN_STARS {
        return Err(SolveError::NotEnoughStars {
            found: used.len(),
            needed: MIN_STARS,
        });
    }

    // 2. tetra3 measures positions from the image centre (x right, y down).
    let centroids: Vec<Centroid> = used
        .iter()
        .map(|s| Centroid {
            x: (s.x - width / 2.0) as f32,
            y: (s.y - height / 2.0) as f32,
            mass: Some(s.flux as f32),
            cov: None,
        })
        .collect();

    // 3. Solve.
    let config = tetra3_config(cam, opts, crop);
    let raw =
        db.inner
            .solve_from_centroids(&centroids, &config)
            .map_err(|failure| match failure.status {
                SolveStatus::NoMatch => SolveError::NoMatch,
                SolveStatus::Timeout => SolveError::Timeout,
                SolveStatus::TooFew => SolveError::NotEnoughStars {
                    found: used.len(),
                    needed: MIN_STARS,
                },
                SolveStatus::InvalidConfig => {
                    SolveError::InvalidInput("the solver rejected the camera settings".into())
                }
            })?;

    // A photo of the sky is never mirrored, so a mirrored match is a false one.
    if raw.parity_flip {
        return Err(SolveError::NoMatch);
    }
    Ok(to_solution(&raw, &used, cam, db))
}

/// Catch mistakes that would otherwise show up as a puzzling "no match".
fn check_input(cam: &CameraModel, opts: &SolveOptions) -> Result<(), SolveError> {
    if cam.width_px == 0 || cam.height_px == 0 {
        return Err(SolveError::InvalidInput("the image is empty".into()));
    }
    // The FOV estimate describes the sensor's long side. In a rotated image
    // that is no longer the width, and nothing would match.
    if cam.height_px > cam.width_px {
        return Err(SolveError::InvalidInput(format!(
            "image is portrait ({} x {}); pass the camera's original, unrotated photo",
            cam.width_px, cam.height_px
        )));
    }
    let fov = opts.fov_estimate_deg;
    if !(fov > 0.0 && fov < 180.0) {
        return Err(SolveError::InvalidInput(format!(
            "field of view must be between 0 and 180 degrees, got {fov}"
        )));
    }
    Ok(())
}

/// Describe the cropped image to tetra3.
fn tetra3_config(cam: &CameraModel, opts: &SolveOptions, crop: f64) -> SolveConfig {
    let (width, height) = (cam.width_px as f64, cam.height_px as f64);

    // Cropping narrows the view but leaves the focal length alone.
    let half_tan = (opts.fov_estimate_deg.to_radians() / 2.0).tan();
    let mut camera = tetra3::CameraModel::from_fov(
        2.0 * (crop * half_tan).atan(),
        ((crop * width).round() as u32).max(1),
        ((crop * height).round() as u32).max(1),
    );
    if let Some(d) = opts.distortion {
        // Same formula as tetra3's, but ours measures positions in
        // half-diagonals of the full frame and tetra3's in pixels.
        let half_diagonal = 0.5 * width.hypot(height);
        camera.distortion = Distortion::Radial(RadialDistortion::with_tangential(
            d.k1 / half_diagonal.powi(2),
            d.k2 / half_diagonal.powi(4),
            0.0,
            d.p1 / half_diagonal,
            d.p2 / half_diagonal,
        ));
    }

    // Keep the tolerance the same *fraction* of the FOV after cropping.
    let cropped_fov = camera.fov_rad();
    let fov_max_error_rad = opts
        .fov_max_error_deg
        .map(|e| (cropped_fov * e / opts.fov_estimate_deg) as f32);

    SolveConfig {
        fov_max_error_rad,
        solve_timeout_ms: Some(opts.timeout_ms),
        ..SolveConfig::with_camera_model(camera)
    }
}

/// Convert tetra3's answer to ours, described for the full, uncropped frame.
fn to_solution(
    raw: &tetra3::Solution,
    used: &[&DetectedStar],
    cam: &CameraModel,
    db: &SolverDb,
) -> Solution {
    let sky_at = |x: f64, y: f64| {
        let (ra, dec) = raw.pixel_to_world(x, y);
        SkyCoord::new(ra, dec)
    };
    let centre = sky_at(0.0, 0.0);
    let f_px = raw.camera_model.focal_length_px; // as measured by the solve

    let catalogue = db.inner.star_catalog.stars();
    let matches = raw
        .matched_catalog_ids
        .iter()
        .zip(&raw.matched_centroid_indices)
        .filter_map(|(&id, &i)| {
            let star = catalogue.iter().find(|s| s.id == id)?;
            Some(StarMatch {
                image_x: used[i].x,
                image_y: used[i].y,
                catalogue_id: catalogue_name(id),
                ra_deg: (star.ra_rad as f64).to_degrees(),
                dec_deg: (star.dec_rad as f64).to_degrees(),
                mag: star.mag as f64,
            })
        })
        .collect();

    Solution {
        ra_deg: centre.ra_deg,
        dec_deg: centre.dec_deg,
        // y points down, so "up" is towards negative y
        roll_deg: roll_deg(&centre, &sky_at(0.0, -100.0)),
        fov_deg: 2.0 * (cam.width_px as f64 / 2.0 / f_px).atan().to_degrees(),
        pixel_scale_arcsec: (1.0 / f_px).atan().to_degrees() * 3600.0,
        matched_stars: raw.num_matches,
        rmse_arcsec: (raw.rmse_rad as f64).to_degrees() * 3600.0,
        false_match_probability: raw.prob,
        matches,
    }
}

/// Direction of `above` (a point straight up the image from `centre`),
/// measured from north towards east, in -180..=180.
fn roll_deg(centre: &SkyCoord, above: &SkyCoord) -> f64 {
    let dot = |a: Vec3, b: Vec3| a.0 * b.0 + a.1 * b.1 + a.2 * b.2;
    let (north, east) = centre.glob_ne();
    let up = above.to_vec();
    dot(up, east).atan2(dot(up, north)).to_degrees()
}

/// The merged catalogue uses Gaia source ids, with negative ids for the
/// bright stars filled in from Hipparcos.
fn catalogue_name(id: i64) -> String {
    if id < 0 {
        format!("HIP {}", id.unsigned_abs())
    } else {
        format!("Gaia {id}")
    }
}
