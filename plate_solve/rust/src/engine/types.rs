//! Plain data types shared by every stage of the engine.

use std::fmt;

/// A single-channel image in linear-ish brightness, 0.0..=1.0, row-major.
#[derive(Debug, Clone)]
pub struct GrayImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<f32>,
}

impl GrayImage {
    /// An all-black image of the given size.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0.0; width as usize * height as usize],
        }
    }

    /// Position of pixel (x, y) in `pixels`.
    pub fn index(&self, x: u32, y: u32) -> usize {
        y as usize * self.width as usize + x as usize
    }

    /// Pixel value at integer coordinates. Panics if (x, y) is outside the image.
    pub fn get(&self, x: u32, y: u32) -> f32 {
        self.pixels[self.index(x, y)]
    }

    /// Set the pixel value at integer coordinates. Panics if outside the image.
    pub fn set(&mut self, x: u32, y: u32, value: f32) {
        let i = self.index(x, y);
        self.pixels[i] = value;
    }
}

/// What we can learn about a photo from its file and EXIF data.
#[derive(Debug, Clone, Default)]
pub struct ImageMeta {
    pub width: u32,
    pub height: u32,
    pub make: Option<String>,
    pub model: Option<String>,
    /// EXIF FocalLength (real, not 35 mm equivalent).
    pub focal_length_mm: Option<f64>,
    /// EXIF DateTimeOriginal as written by the camera (local or UTC).
    pub capture_time: Option<String>,
    /// EXIF OffsetTimeOriginal, e.g. "+11:00", if present.
    pub capture_time_offset: Option<String>,
}

/// A star found in the image.
#[derive(Debug, Clone, Copy)]
pub struct DetectedStar {
    /// Sub-pixel centroid, same convention as the truth files.
    pub x: f64,
    pub y: f64,
    /// Background-subtracted summed brightness (used for ordering).
    pub flux: f64,
    pub peak: f32,
    /// Number of pixels above threshold.
    pub npix: u32,
    /// Rough size estimate, useful for rejecting hot pixels and blobs.
    pub fwhm_px: f64,
    /// Peak at or near the image maximum (centroid is less reliable).
    pub saturated: bool,
}

/// Tunable settings for star detection.
#[derive(Debug, Clone)]
pub struct DetectionConfig {
    /// A pixel is "bright" if it exceeds background + k * noise.
    pub sigma_threshold: f32,
    /// Blobs smaller than this are noise or hot pixels.
    pub min_pixels: u32,
    /// Unsaturated blobs larger than this are foliage, clouds, glow...
    /// (Pixel limits are for full-size images; scale them down if binning.)
    pub max_pixels: u32,
    /// Saturated blobs may be this large: very bright stars spread out, but
    /// anything bigger is the Moon or a foreground light.
    pub max_pixels_saturated: u32,
    /// Keep only the brightest N stars in the whole frame. Generous, because
    /// the solver crops first and then picks its own brightest 100.
    pub max_stars: usize,
    /// Ignore stars this close to the edge (partial, vignetted, distorted).
    pub edge_margin_px: u32,
    /// Background is estimated in square tiles of this size.
    pub background_tile_px: u32,
    pub reject_hot_pixels: bool,
}

impl Default for DetectionConfig {
    fn default() -> Self {
        Self {
            sigma_threshold: 5.0,
            min_pixels: 3,
            max_pixels: 500,
            max_pixels_saturated: 2000,
            max_stars: 1000,
            edge_margin_px: 10,
            background_tile_px: 64,
            reject_hot_pixels: true,
        }
    }
}

/// How a lens shifts stars away from where a perfect lens would put them
/// (the Brown-Conrady model).
///
/// With (x, y) measured from the image centre, x right and y down, in units
/// where the corner of the full frame is at r = 1:
///
/// ```text
/// x_d = x * (1 + k1*r^2 + k2*r^4) + 2*p1*x*y + p2*(r^2 + 2*x^2)
/// y_d = y * (1 + k1*r^2 + k2*r^4) + p1*(r^2 + 2*y^2) + 2*p2*x*y
/// ```
///
/// `k1` means the same as in the truth files. These units don't depend on the
/// number of pixels, so the values still hold for a resized (uncropped) photo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LensDistortion {
    /// Radial terms: the same in every direction (negative = barrel).
    pub k1: f64,
    pub k2: f64,
    /// Tilt terms: one side of the frame differs from the other.
    pub p1: f64,
    pub p2: f64,
}

/// Settings passed to the pattern-matching solver for one image.
#[derive(Debug, Clone)]
pub struct SolveOptions {
    /// Expected horizontal field of view of the whole frame (before any
    /// cropping), from the lens and sensor.
    pub fov_estimate_deg: f64,
    /// How wrong the estimate is allowed to be (None = solver default).
    pub fov_max_error_deg: Option<f64>,
    /// Use at most this many of the brightest stars inside the crop.
    pub max_stars: usize,
    /// Give up after this long.
    pub timeout_ms: u64,
    /// Known lens distortion to remove before solving (None = assume none).
    pub distortion: Option<LensDistortion>,
}

/// One detected star that the solver identified in the catalogue.
#[derive(Debug, Clone)]
pub struct StarMatch {
    pub image_x: f64,
    pub image_y: f64,
    pub catalogue_id: String,
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub mag: f64,
}

/// The answer: where the camera was pointing.
#[derive(Debug, Clone)]
pub struct Solution {
    /// Sky position of the image centre.
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Same convention as the truth files.
    pub roll_deg: f64,
    /// Measured horizontal field of view.
    pub fov_deg: f64,
    pub pixel_scale_arcsec: f64,
    /// How many detected stars matched catalogue stars.
    pub matched_stars: u32,
    /// RMS residual of matched stars.
    pub rmse_arcsec: f64,
    /// Solver's estimate of the chance this is a false match.
    pub false_match_probability: f64,
    pub matches: Vec<StarMatch>,
}

/// Everything that can go wrong.
#[derive(Debug)]
pub enum SolveError {
    Io(std::io::Error),
    ImageDecode(String),
    /// The solver was given something it can't work with (e.g. a rotated photo).
    InvalidInput(String),
    NotEnoughStars {
        found: usize,
        needed: usize,
    },
    NoMatch,
    Timeout,
    Database(String),
}

impl fmt::Display for SolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SolveError::Io(e) => write!(f, "could not read file: {e}"),
            SolveError::ImageDecode(msg) => write!(f, "could not decode image: {msg}"),
            SolveError::InvalidInput(msg) => write!(f, "invalid input: {msg}"),
            SolveError::NotEnoughStars { found, needed } => {
                write!(f, "found {found} stars, need at least {needed}")
            }
            SolveError::NoMatch => write!(f, "no matching star pattern found"),
            SolveError::Timeout => write!(f, "solver timed out"),
            SolveError::Database(msg) => write!(f, "solver database error: {msg}"),
        }
    }
}

impl std::error::Error for SolveError {}

impl From<std::io::Error> for SolveError {
    fn from(e: std::io::Error) -> Self {
        SolveError::Io(e)
    }
}
