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
    /// Blobs larger than this are clouds, glow, the Moon, foreground lights...
    pub max_pixels: u32,
    /// Keep only the brightest N stars (the solver needs ~20-50).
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
            max_stars: 50,
            edge_margin_px: 10,
            background_tile_px: 64,
            reject_hot_pixels: true,
        }
    }
}

/// Settings passed to the pattern-matching solver for one image.
#[derive(Debug, Clone)]
pub struct SolveOptions {
    /// Expected horizontal field of view, from the lens and sensor.
    pub fov_estimate_deg: f64,
    /// How wrong the estimate is allowed to be (None = solver default).
    pub fov_max_error_deg: Option<f64>,
    /// Use at most this many of the brightest detected stars.
    pub max_stars: usize,
    /// Give up after this long.
    pub timeout_ms: u64,
    /// Known radial distortion to remove before solving (None = assume none).
    pub distortion_k1: Option<f64>,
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
    NotEnoughStars { found: usize, needed: usize },
    NoMatch,
    Timeout,
    Database(String),
}

impl fmt::Display for SolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!("a short human-readable message per variant")
    }
}

impl std::error::Error for SolveError {}

impl From<std::io::Error> for SolveError {
    fn from(e: std::io::Error) -> Self {
        SolveError::Io(e)
    }
}
