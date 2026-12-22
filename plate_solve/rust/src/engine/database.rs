//! Solver databases: building them on the PC (once) and loading them.
//!
//! Wraps the `tetra3` crate (tetra3rs). Building needs a star catalogue file
//! (e.g. Hipparcos "hip2.dat" from VizieR I/311, or the Gaia+Hipparcos merged
//! catalogue tetra3rs documents). Check the crate docs for the Cargo feature
//! that enables your catalogue format.

use std::path::Path;

use super::camera::LensProfile;
use super::types::SolveError;

/// A loaded solver database.
pub struct SolverDb {
    // TODO: inner: tetra3::SolverDatabase,
    _private: (),
}

/// Settings that shape a database (see "What do you mean by generate
/// database?" in the design notes).
#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    /// Narrowest and widest field of view this database must solve.
    pub min_fov_deg: f64,
    pub max_fov_deg: f64,
    /// Faintest catalogue star to include (None = let tetra3 choose from
    /// its stars-per-field settings).
    pub star_max_magnitude: Option<f64>,
    /// Propagate star positions to this year (proper motion).
    pub epoch_year: f64,
}

/// Sensible settings for a lens: a little either side of its true FOV.
pub fn config_for_profile(profile: &LensProfile) -> DatabaseConfig {
    let _ = profile;
    todo!()
}

/// Build a database from a catalogue file. Slow-ish; run on the PC only.
pub fn generate(catalogue: &Path, cfg: &DatabaseConfig) -> Result<SolverDb, SolveError> {
    let _ = (catalogue, cfg);
    todo!()
}

impl SolverDb {
    pub fn save(&self, path: &Path) -> Result<(), SolveError> {
        let _ = path;
        todo!()
    }

    pub fn load(path: &Path) -> Result<SolverDb, SolveError> {
        let _ = path;
        todo!()
    }

    /// One-line summary for logs: FOV range, star count, pattern count.
    pub fn describe(&self) -> String {
        todo!()
    }
}
