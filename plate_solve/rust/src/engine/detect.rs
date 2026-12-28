//! Star detection: find the stars in a photo and measure their centres.
//!
//! Steps:
//!   1. estimate_background  - sky level and noise, per tile (handles
//!                             light-pollution gradients and vignetting)
//!   2. threshold            - mark pixels well above the local sky
//!   3. label_blobs          - group touching marked pixels into blobs
//!   4. measure_blob         - sub-pixel centroid, flux, size
//!   5. filter + sort        - drop hot pixels, giant blobs, edge stars;
//!                             keep the brightest N
//!
//! Reference design worth reading: cedar-detect (Rust).

use super::types::{DetectedStar, DetectionConfig, GrayImage};
const MIN_NOISE: f32 = 1.0 / (255.0 * 12.92);
/// Median of a list. Reorders the list. Panics if it is empty.
pub fn median(numbers: &mut [f32]) -> f32 {
    numbers.sort_unstable_by(|a, b| a.total_cmp(b));
    let mid = numbers.len() / 2;
    if numbers.len() % 2 == 0 {
        (numbers[mid - 1] + numbers[mid]) / 2.0
    } else {
        numbers[mid]
    }
}

/// Run the full detection pipeline. Returns stars brightest first.
pub fn detect_stars(img: &GrayImage, cfg: &DetectionConfig) -> Vec<DetectedStar> {
    let background = BackgroundMap::estimate_background(img, cfg.background_tile_px);
    let mask = background.threshold(img, cfg.sigma_threshold);
    let blobs = label_blobs(&mask, img.width, img.height);

    let margin = cfg.edge_margin_px as f64;
    let (w, h) = (img.width as f64, img.height as f64);
    let mut stars = Vec::new();
    for blob in &blobs {
        let n = blob.pixels.len() as u32;
        if n < cfg.min_pixels || n > cfg.max_pixels.max(cfg.max_pixels_saturated) {
            continue; // noise speck, or too big to be any star
        }
        let star = measure_blob(blob, img, &background);
        let max_pixels = if star.saturated {
            cfg.max_pixels_saturated
        } else {
            cfg.max_pixels
        };
        if n > max_pixels {
            continue; // foliage / cloud / glow, or a foreground light
        }
        if cfg.reject_hot_pixels && looks_like_hot_pixel(&star, blob) {
            continue;
        }
        if star.x < margin || star.y < margin || star.x > w - margin || star.y > h - margin {
            continue; // too close to the edge
        }
        stars.push(star);
    }

    // 5. Brightest first, keep the best N
    stars.sort_by(|a, b| b.flux.total_cmp(&a.flux));
    stars.truncate(cfg.max_stars);
    stars
}

/// Sky brightness and noise across the image, one value per tile.
#[derive(Debug, Clone)]
pub struct BackgroundMap {
    pub tile_px: u32,
    /// Number of complete tiles across and down.
    pub tiles_x: u32,
    pub tiles_y: u32,
    /// Whether there is an extra, narrower tile at the right / bottom edge.
    pub excess_x: bool,
    pub excess_y: bool,
    /// Typical sky level per tile (median), row by row.
    pub level: Vec<f32>,
    /// Typical noise per tile (scaled MAD), row by row.
    pub noise: Vec<f32>,
}

impl BackgroundMap {
    /// (level, noise) of one tile, `w` x `h` pixels, at tile position (tile_x, tile_y).
    fn find_level(
        img: &GrayImage,
        tile_x: u32,
        tile_y: u32,
        tile_px: u32,
        w: u32,
        h: u32,
    ) -> (f32, f32) {
        let mut tile: Vec<f32> = Vec::with_capacity((w * h) as usize);
        for y in 0..h {
            for x in 0..w {
                tile.push(img.get(tile_x * tile_px + x, tile_y * tile_px + y));
            }
        }
        let level = median(&mut tile);
        let mut deviations: Vec<f32> = tile.iter().map(|p| (p - level).abs()).collect();
        (level, (1.4826 * median(&mut deviations)).max(MIN_NOISE))
    }

    /// Measure the sky in tiles, ignoring the stars themselves.
    pub fn estimate_background(img: &GrayImage, tile_px: u32) -> Self {
        let (complete_columns, final_column_size) = (img.width / tile_px, img.width % tile_px);
        let (complete_rows, final_row_size) = (img.height / tile_px, img.height % tile_px);
        let mut levels: Vec<f32> = Vec::new();
        let mut noises: Vec<f32> = Vec::new();

        // full rows
        for r in 0..complete_rows {
            for c in 0..complete_columns {
                let (level, noise) = Self::find_level(img, c, r, tile_px, tile_px, tile_px);
                levels.push(level);
                noises.push(noise);
            }
            // narrower final column
            if final_column_size > 0 {
                let (level, noise) = Self::find_level(
                    img,
                    complete_columns,
                    r,
                    tile_px,
                    final_column_size,
                    tile_px,
                );
                levels.push(level);
                noises.push(noise);
            }
        }
        // shorter final row
        if final_row_size > 0 {
            for c in 0..complete_columns {
                let (level, noise) =
                    Self::find_level(img, c, complete_rows, tile_px, tile_px, final_row_size);
                levels.push(level);
                noises.push(noise);
            }
            // bottom-right corner tile
            if final_column_size > 0 {
                let (level, noise) = Self::find_level(
                    img,
                    complete_columns,
                    complete_rows,
                    tile_px,
                    final_column_size,
                    final_row_size,
                );
                levels.push(level);
                noises.push(noise);
            }
        }

        Self {
            tile_px,
            tiles_x: complete_columns,
            tiles_y: complete_rows,
            excess_x: final_column_size > 0,
            excess_y: final_row_size > 0,
            level: levels,
            noise: noises,
        }
    }

    /// Position in `level` / `noise` of the tile containing pixel (x, y).
    pub fn index(&self, x: u32, y: u32) -> usize {
        let row = y / self.tile_px;
        let column = x / self.tile_px;
        let columns_per_row = self.tiles_x + self.excess_x as u32;
        (row * columns_per_row + column) as usize
    }

    /// (level, noise) of the tile containing pixel (x, y).
    pub fn at(&self, x: u32, y: u32) -> (f32, f32) {
        let i = self.index(x, y);
        (self.level[i], self.noise[i])
    }

    /// true for pixels brighter than background + sigma * noise.
    pub fn threshold(&self, img: &GrayImage, sigma: f32) -> Vec<bool> {
        let mut thresh: Vec<bool> = Vec::new();
        for y in 0..img.height {
            for x in 0..img.width {
                let (back, noise) = self.at(x, y);
                thresh.push(back + sigma * noise < img.get(x, y));
            }
        }
        thresh
    }
}

/// A connected group of above-threshold pixels.
#[derive(Debug, Clone)]
pub struct Blob {
    /// Pixel coordinates belonging to the blob.
    pub pixels: Vec<(u32, u32)>,
    /// Bounding box (inclusive).
    pub min_x: u32,
    pub min_y: u32,
    pub max_x: u32,
    pub max_y: u32,
}

/// Group touching pixels (8-connectivity) into blobs.
pub fn label_blobs(mask: &[bool], width: u32, height: u32) -> Vec<Blob> {
    let mut visited = vec![false; mask.len()];
    let mut blobs = Vec::new();
    // Pixels waiting to be added to the current blob (our own stack, not recursion)
    let mut stack: Vec<(u32, u32)> = Vec::new();

    for start_y in 0..height {
        for start_x in 0..width {
            let start = (start_y * width + start_x) as usize;
            if !mask[start] || visited[start] {
                continue;
            }

            // New blob: flood-fill outwards from this pixel
            let mut blob = Blob {
                pixels: Vec::new(),
                min_x: start_x,
                min_y: start_y,
                max_x: start_x,
                max_y: start_y,
            };
            visited[start] = true;
            stack.push((start_x, start_y));

            while let Some((x, y)) = stack.pop() {
                blob.pixels.push((x, y));
                blob.min_x = blob.min_x.min(x);
                blob.min_y = blob.min_y.min(y);
                blob.max_x = blob.max_x.max(x);
                blob.max_y = blob.max_y.max(y);

                // The 8 neighbours, skipping any outside the image
                for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                        let i = (ny * width + nx) as usize;
                        if mask[i] && !visited[i] {
                            visited[i] = true; // mark when queued, so it's only queued once
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            blobs.push(blob);
        }
    }
    blobs
}

/// Background-subtracted, brightness-weighted centroid, flux and size.
/// Remember the +0.5 so centres match the truth-file pixel convention.
pub fn measure_blob(blob: &Blob, img: &GrayImage, bg: &BackgroundMap) -> DetectedStar {
    let mut sum_w = 0.0f64;
    let mut sum_wx = 0.0f64;
    let mut sum_wy = 0.0f64;
    let mut peak = 0.0f32;

    // First pass: total light and centroid
    for &(x, y) in &blob.pixels {
        let value = img.get(x, y);
        let (level, _) = bg.at(x, y);
        let w = (value - level).max(0.0) as f64; // light above the sky
        sum_w += w;
        sum_wx += w * (x as f64 + 0.5);
        sum_wy += w * (y as f64 + 0.5);
        peak = peak.max(value);
    }

    // Every blob pixel is above the threshold, so sum_w > 0; guard anyway
    let (cx, cy) = if sum_w > 0.0 {
        (sum_wx / sum_w, sum_wy / sum_w)
    } else {
        let (x, y) = blob.pixels[0];
        (x as f64 + 0.5, y as f64 + 0.5)
    };

    // Second pass: spread of the light around the centre -> size
    let mut sum_wr2 = 0.0f64;
    for &(x, y) in &blob.pixels {
        let (level, _) = bg.at(x, y);
        let w = (img.get(x, y) - level).max(0.0) as f64;
        let dx = x as f64 + 0.5 - cx;
        let dy = y as f64 + 0.5 - cy;
        sum_wr2 += w * (dx * dx + dy * dy);
    }
    // r^2 averages two axes, so sigma^2 per axis = <r^2> / 2
    let sigma = if sum_w > 0.0 {
        (sum_wr2 / sum_w / 2.0).sqrt()
    } else {
        0.0
    };

    DetectedStar {
        x: cx,
        y: cy,
        flux: sum_w,
        peak,
        npix: blob.pixels.len() as u32,
        fwhm_px: 2.3548 * sigma,
        saturated: peak >= 0.98,
    }
}

/// A single very sharp pixel with no spread is a hot pixel, not a star.
/// Real stars at these image scales are ~1.5-2 px across, so they always
/// light up several pixels with the light spread between them.
pub fn looks_like_hot_pixel(star: &DetectedStar, blob: &Blob) -> bool {
    /// Below this size the light is concentrated in essentially one pixel.
    const MIN_STAR_FWHM_PX: f64 = 0.8;
    blob.pixels.len() == 1 || star.fwhm_px < MIN_STAR_FWHM_PX
}
