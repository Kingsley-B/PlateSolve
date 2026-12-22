//! Pattern matching: detected stars -> where the camera was pointing.
//! A thin adapter between our types and the `tetra3` crate.

use super::camera::CameraModel;
use super::database::SolverDb;
use super::types::{DetectedStar, Solution, SolveError, SolveOptions};

/// Identify the star pattern and return the pointing.
pub fn solve_stars(
    stars: &[DetectedStar],
    cam: &CameraModel,
    db: &SolverDb,
    opts: &SolveOptions,
) -> Result<Solution, SolveError> {
    // TODO:
    // 1. need at least ~4 stars (better 10+) -> SolveError::NotEnoughStars
    // 2. take the brightest opts.max_stars
    // 3. remove lens distortion (geometry::undistort) if opts.distortion_k1
    // 4. convert to tetra3 centroids - check which origin/units it expects
    //    (its docs show pixel coordinates with the origin at the image centre)
    // 5. call the tetra3 solver with FOV estimate + tolerance + timeout
    // 6. convert its result (rotation quaternion etc.) with to_solution
    let _ = (stars, cam, db, opts);
    todo!()
}

/// Sensible solve options for a camera model.
pub fn default_options(cam: &CameraModel, distortion_k1: f64) -> SolveOptions {
    let _ = (cam, distortion_k1);
    todo!()
}

// TODO: fn to_tetra3_centroids(stars: &[DetectedStar], cam: &CameraModel) -> Vec<tetra3::Centroid>
// TODO: fn to_solution(raw: &tetra3::Solution, cam: &CameraModel) -> Solution
//       Use geometry::pointing_from_quaternion and VERIFY the roll convention
//       against a truth file - this is the classic place for a sign error.
