//! Solver databases: building them on the PC (once) and loading them.
//!
//! Wraps the `tetra3` crate (tetra3rs). Building needs the merged
//! Gaia + Hipparcos catalogue, `gaia_merged.bin` (~17 MB):
//! <https://storage.googleapis.com/tetra3rs-testvecs/gaia_merged.bin>

use std::path::Path;

use tetra3::{GenerateDatabaseConfig, SolverDatabase};

use super::camera::{CameraModel, LensProfile};
use super::types::SolveError;

/// How far either side of a lens's calculated FOV the database reaches.
/// Covers the zoom not being exactly at its marked focal length.
const FOV_MARGIN: f64 = 0.10;

/// Star positions are moved to where they will be in this year.
const EPOCH_YEAR: f64 = 2027.0;

/// A loaded solver database.
pub struct SolverDb {
    pub(crate) inner: SolverDatabase,
}

/// Settings that shape a database (see "What do you mean by generate
/// database?" in the design notes).
#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    /// Narrowest and widest horizontal field of view this database must solve.
    pub min_fov_deg: f64,
    pub max_fov_deg: f64,
    /// Faintest catalogue star to include (None = let tetra3 choose from
    /// its stars-per-field settings).
    pub star_max_magnitude: Option<f64>,
    /// Propagate star positions to this year (proper motion).
    pub epoch_year: f64,
    /// How much a pattern's shape may differ from the catalogue and still
    /// match (None = tetra3's default, 0.001). Larger copes with more lens
    /// distortion, but gives more false candidates to check.
    pub pattern_max_error: Option<f32>,
}

impl DatabaseConfig {
    /// The same settings in tetra3's own config type.
    fn to_tetra3(&self) -> GenerateDatabaseConfig {
        let defaults = GenerateDatabaseConfig::default();
        GenerateDatabaseConfig {
            min_fov_deg: Some(self.min_fov_deg as f32),
            max_fov_deg: self.max_fov_deg as f32,
            star_max_magnitude: self.star_max_magnitude.map(|m| m as f32),
            epoch_proper_motion_year: Some(self.epoch_year),
            pattern_max_error: self.pattern_max_error.unwrap_or(defaults.pattern_max_error),
            ..defaults
        }
    }
}

/// tetra3's errors become ours, so `?` works on tetra3 calls.
impl From<tetra3::Error> for SolveError {
    fn from(e: tetra3::Error) -> Self {
        match e {
            tetra3::Error::Io(e) => SolveError::Io(e),
            other => SolveError::Database(other.to_string()),
        }
    }
}

/// Sensible settings for a lens: a little either side of its true FOV,
/// after cropping to `profile.crop_fraction`.
pub fn config_for_profile(profile: &LensProfile) -> DatabaseConfig {
    // FOV depends only on the sensor and lens, so the pixel size is irrelevant.
    let (full_fov, _) = CameraModel::xt30(profile.focal_length_mm, 1, 1).fov_deg();

    // Cropping scales the image width, and width goes with tan(fov / 2).
    let half_width = (full_fov.to_radians() / 2.0).tan() * profile.crop_fraction;
    let fov = 2.0 * half_width.atan().to_degrees();

    DatabaseConfig {
        min_fov_deg: fov * (1.0 - FOV_MARGIN),
        max_fov_deg: fov * (1.0 + FOV_MARGIN),
        star_max_magnitude: None,
        epoch_year: EPOCH_YEAR,
        pattern_max_error: None,
    }
}

/// Build a database from a Gaia catalogue file. Slow-ish; run on the PC only.
pub fn generate(catalogue: &Path, cfg: &DatabaseConfig) -> Result<SolverDb, SolveError> {
    // tetra3 wants the path as text; a Path isn't guaranteed to be valid UTF-8.
    let path = catalogue.to_str().ok_or_else(|| {
        SolveError::Database(format!(
            "catalogue path is not valid UTF-8: {}",
            catalogue.display()
        ))
    })?;
    let inner = SolverDatabase::generate_from_gaia(path, &cfg.to_tetra3())?;

    // tetra3 accepts this, but the result could never solve anything.
    if inner.props.num_patterns == 0 {
        return Err(SolveError::Database(
            "no star patterns generated: too few stars for this field of view".into(),
        ));
    }
    Ok(SolverDb { inner })
}

impl SolverDb {
    pub fn save(&self, path: &Path) -> Result<(), SolveError> {
        std::fs::write(path, self.inner.to_bytes()?)?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<SolverDb, SolveError> {
        SolverDb::from_bytes(std::fs::read(path)?)
    }

    /// Load from memory (on Android the database is a Flutter asset, not a
    /// file). Takes ownership because tetra3 keeps using the buffer, which
    /// avoids holding two copies of a large database.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<SolverDb, SolveError> {
        Ok(SolverDb {
            inner: SolverDatabase::from_vec(bytes)?,
        })
    }

    /// One-line summary for logs: FOV range, star count, pattern count.
    pub fn describe(&self) -> String {
        let props = &self.inner.props;
        format!(
            "FOV {:.1}-{:.1} deg, {} stars to mag {:.1}, {} patterns",
            props.min_fov_rad.to_degrees(),
            props.max_fov_rad.to_degrees(),
            self.inner.star_catalog.len(),
            props.star_max_magnitude,
            props.num_patterns,
        )
    }
}
