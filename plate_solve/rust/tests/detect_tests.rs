//! Tests for engine::detect.
//!
//! Part 1 builds small synthetic images in code (no files needed).
//! Part 2 runs detection on the generated test images and scores it against
//! their truth files (needs ../../testdata and serde_json as a dev-dependency).
//!
//! Run with:  cargo test --test detect

use rust_lib_plate_solve::engine::detect::{
    detect_stars, label_blobs, looks_like_hot_pixel, measure_blob, median, BackgroundMap,
};
use rust_lib_plate_solve::engine::{DetectedStar, DetectionConfig, GrayImage};

// ===========================================================================
// Helpers for building synthetic images
// ===========================================================================

/// Repeatable pseudo-random numbers (so tests never flake).
struct Rng(u32);

impl Rng {
    /// Uniform in -0.5..0.5
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32 - 0.5
    }
}

/// Flat sky of `level` with uniform noise of total width `noise`.
fn sky(width: u32, height: u32, level: f32, noise: f32, seed: u32) -> GrayImage {
    let mut img = GrayImage::new(width, height);
    let mut rng = Rng(seed);
    for p in img.pixels.iter_mut() {
        *p = level + noise * rng.next();
    }
    img
}

/// Add a Gaussian star with total light `flux`, centred at (cx, cy) in the
/// truth-file convention (pixel centres at +0.5).
fn add_star(img: &mut GrayImage, cx: f64, cy: f64, flux: f64, sigma: f64) {
    let r = (5.0 * sigma).ceil() as i64 + 1;
    let norm = flux / (2.0 * std::f64::consts::PI * sigma * sigma);
    for y in (cy as i64 - r)..=(cy as i64 + r) {
        for x in (cx as i64 - r)..=(cx as i64 + r) {
            if x < 0 || y < 0 || x >= img.width as i64 || y >= img.height as i64 {
                continue;
            }
            let dx = x as f64 + 0.5 - cx;
            let dy = y as f64 + 0.5 - cy;
            let v = norm * (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
            let (ux, uy) = (x as u32, y as u32);
            let new = (img.get(ux, uy) as f64 + v).min(1.0) as f32; // clip like a sensor
            img.set(ux, uy, new);
        }
    }
}

/// Star size used in the synthetic tests (FWHM ~1.9 px, like the 16 mm lens).
const SIGMA: f64 = 0.8;

fn assert_close(actual: f64, expected: f64, tol: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{what}: expected {expected}, got {actual} (diff {:e})",
        (actual - expected).abs()
    );
}

/// Detect stars and return the one nearest (x, y), with its distance.
fn nearest(stars: &[DetectedStar], x: f64, y: f64) -> Option<(DetectedStar, f64)> {
    stars
        .iter()
        .map(|s| (*s, ((s.x - x).powi(2) + (s.y - y).powi(2)).sqrt()))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

// ===========================================================================
// median
// ===========================================================================

#[test]
fn median_odd_and_even() {
    assert_eq!(median(&mut [3.0, 1.0, 2.0]), 2.0);
    assert_eq!(median(&mut [4.0, 1.0, 3.0, 2.0]), 2.5);
    assert_eq!(median(&mut [7.0]), 7.0);
}

#[test]
fn median_ignores_outliers() {
    // A few very bright "star" pixels don't move the median
    let mut v = vec![0.03; 100];
    v[0] = 1.0;
    v[1] = 0.9;
    v[2] = 0.8;
    assert_eq!(median(&mut v), 0.03);
}

// ===========================================================================
// BackgroundMap
// ===========================================================================

#[test]
fn background_of_flat_sky() {
    let img = sky(300, 200, 0.03, 0.004, 1);
    let bg = BackgroundMap::estimate_background(&img, 64);
    for &(x, y) in &[(0, 0), (150, 100), (299, 199)] {
        let (level, noise) = bg.at(x, y);
        assert_close(level as f64, 0.03, 0.001, "level");
        assert!(noise > 0.0 && noise < 0.004, "noise {noise} at ({x},{y})");
    }
}

#[test]
fn background_ignores_stars() {
    let mut img = sky(256, 256, 0.03, 0.004, 2);
    for k in 0..20 {
        add_star(&mut img, 10.0 + 12.0 * k as f64, 30.0 + 9.0 * k as f64, 3.0, SIGMA);
    }
    let bg = BackgroundMap::estimate_background(&img, 64);
    for (i, &level) in bg.level.iter().enumerate() {
        assert_close(level as f64, 0.03, 0.002, &format!("tile {i}"));
    }
}

#[test]
fn background_follows_a_gradient() {
    // Sky brightens from 0.02 on the left to 0.06 on the right
    let mut img = sky(640, 128, 0.0, 0.002, 3);
    for y in 0..128 {
        for x in 0..640 {
            let v = img.get(x, y) + 0.02 + 0.04 * x as f32 / 640.0;
            img.set(x, y, v);
        }
    }
    let bg = BackgroundMap::estimate_background(&img, 64);
    let left = bg.at(10, 60).0;
    let right = bg.at(630, 60).0;
    assert!(left < 0.03, "left {left}");
    assert!(right > 0.05, "right {right}");
}

#[test]
fn background_tile_counts_with_leftovers() {
    // 3000 x 1991 like the test images: 46 + partial across, 31 + partial down
    let img = GrayImage::new(3000, 1991);
    let bg = BackgroundMap::estimate_background(&img, 64);
    assert_eq!((bg.tiles_x, bg.excess_x), (46, true));
    assert_eq!((bg.tiles_y, bg.excess_y), (31, true));
    assert_eq!(bg.level.len(), 47 * 32);
    assert_eq!(bg.noise.len(), 47 * 32);
    // Corner pixels must map to valid tiles (no panic)
    let _ = bg.at(0, 0);
    let _ = bg.at(2999, 1990);
}

#[test]
fn background_exact_fit_has_no_leftovers() {
    let img = GrayImage::new(256, 128);
    let bg = BackgroundMap::estimate_background(&img, 64);
    assert_eq!((bg.tiles_x, bg.excess_x, bg.tiles_y, bg.excess_y), (4, false, 2, false));
    assert_eq!(bg.level.len(), 8);
}

#[test]
fn background_image_smaller_than_a_tile() {
    let img = sky(20, 10, 0.05, 0.002, 4);
    let bg = BackgroundMap::estimate_background(&img, 64);
    assert_eq!(bg.level.len(), 1);
    assert_close(bg.at(19, 9).0 as f64, 0.05, 0.001, "level");
}

#[test]
fn background_index_is_row_by_row() {
    let img = GrayImage::new(200, 150); // 3+1 tiles across, 2+1 down
    let bg = BackgroundMap::estimate_background(&img, 64);
    assert_eq!(bg.index(0, 0), 0);
    assert_eq!(bg.index(64, 0), 1);
    assert_eq!(bg.index(199, 0), 3); // partial column
    assert_eq!(bg.index(0, 64), 4); // second row starts after 4 tiles
    assert_eq!(bg.index(199, 149), 11); // bottom-right partial tile
}

// ===========================================================================
// threshold
// ===========================================================================

#[test]
fn threshold_marks_only_bright_pixels() {
    let mut img = sky(200, 100, 0.03, 0.004, 5);
    img.set(50, 50, 0.5);
    img.set(150, 20, 0.9);
    let bg = BackgroundMap::estimate_background(&img, 64);
    let mask = bg.threshold(&img, 5.0);
    assert_eq!(mask.len(), 200 * 100);
    let on: Vec<usize> = (0..mask.len()).filter(|&i| mask[i]).collect();
    assert_eq!(on, vec![img.index(150, 20), img.index(50, 50)]);
}

#[test]
fn higher_sigma_marks_fewer_pixels() {
    let mut img = sky(256, 256, 0.03, 0.004, 6);
    add_star(&mut img, 128.0, 128.0, 2.0, SIGMA);
    let bg = BackgroundMap::estimate_background(&img, 64);
    let count = |s: f32| bg.threshold(&img, s).iter().filter(|&&b| b).count();
    assert!(count(3.0) >= count(5.0));
    assert!(count(5.0) >= count(10.0));
    assert!(count(10.0) > 0, "a bright star must survive sigma 10");
}

// ===========================================================================
// label_blobs
// ===========================================================================

/// Build a mask from a picture: '#' = true, '.' = false.
fn mask_from(rows: &[&str]) -> (Vec<bool>, u32, u32) {
    let h = rows.len() as u32;
    let w = rows[0].len() as u32;
    let mask = rows.iter().flat_map(|r| r.chars().map(|c| c == '#')).collect();
    (mask, w, h)
}

#[test]
fn separate_groups_are_separate_blobs() {
    let (mask, w, h) = mask_from(&[
        "##....",
        "##....",
        "......",
        "....##",
    ]);
    let blobs = label_blobs(&mask, w, h);
    assert_eq!(blobs.len(), 2);
    let mut sizes: Vec<usize> = blobs.iter().map(|b| b.pixels.len()).collect();
    sizes.sort();
    assert_eq!(sizes, vec![2, 4]);
}

#[test]
fn diagonal_pixels_join() {
    // 8-connectivity: corners touching count as one blob
    let (mask, w, h) = mask_from(&[
        "#...",
        ".#..",
        "..#.",
    ]);
    let blobs = label_blobs(&mask, w, h);
    assert_eq!(blobs.len(), 1);
    assert_eq!(blobs[0].pixels.len(), 3);
}

#[test]
fn bounding_box_is_correct() {
    let (mask, w, h) = mask_from(&[
        "......",
        "..#...",
        ".###..",
        "..##..",
        "......",
    ]);
    let blobs = label_blobs(&mask, w, h);
    assert_eq!(blobs.len(), 1);
    let b = &blobs[0];
    assert_eq!((b.min_x, b.min_y, b.max_x, b.max_y), (1, 1, 3, 3));
    assert_eq!(b.pixels.len(), 6);
}

#[test]
fn blobs_touching_the_image_edges() {
    let (mask, w, h) = mask_from(&[
        "#..#",
        "....",
        "#..#",
    ]);
    let blobs = label_blobs(&mask, w, h);
    assert_eq!(blobs.len(), 4, "corner pixels must not crash or merge");
}

#[test]
fn every_marked_pixel_lands_in_exactly_one_blob() {
    let (mask, w, h) = mask_from(&[
        "##..#.#",
        "#..##..",
        "...#..#",
        "##.....",
    ]);
    let blobs = label_blobs(&mask, w, h);
    let total: usize = blobs.iter().map(|b| b.pixels.len()).sum();
    assert_eq!(total, mask.iter().filter(|&&m| m).count());
    let mut seen = std::collections::HashSet::new();
    for b in &blobs {
        for p in &b.pixels {
            assert!(seen.insert(*p), "pixel {p:?} in two blobs");
        }
    }
}

#[test]
fn empty_mask_gives_no_blobs() {
    let (mask, w, h) = mask_from(&["....", "...."]);
    assert!(label_blobs(&mask, w, h).is_empty());
}

#[test]
fn large_blob_does_not_overflow_the_stack() {
    // A 500 x 500 solid blob (like a glow) - would crash a recursive fill
    let mask = vec![true; 500 * 500];
    let blobs = label_blobs(&mask, 500, 500);
    assert_eq!(blobs.len(), 1);
    assert_eq!(blobs[0].pixels.len(), 250_000);
}

// ===========================================================================
// measure_blob
// ===========================================================================

/// Background, mask, blobs and measured stars for an image.
fn measure_all(img: &GrayImage) -> Vec<(DetectedStar, usize)> {
    let bg = BackgroundMap::estimate_background(img, 64);
    let mask = bg.threshold(img, 5.0);
    label_blobs(&mask, img.width, img.height)
        .iter()
        .map(|b| (measure_blob(b, img, &bg), b.pixels.len()))
        .collect()
}

#[test]
fn centroid_is_sub_pixel_accurate() {
    // Stars placed at awkward sub-pixel positions
    let positions = [(40.5, 40.5), (100.25, 60.75), (160.9, 30.1), (220.37, 90.62)];
    let mut img = sky(256, 128, 0.03, 0.002, 7);
    for &(x, y) in &positions {
        add_star(&mut img, x, y, 2.0, SIGMA);
    }
    let stars: Vec<DetectedStar> = measure_all(&img).into_iter().map(|(s, _)| s).collect();
    for &(x, y) in &positions {
        let (_, d) = nearest(&stars, x, y).expect("no star found");
        assert!(d < 0.1, "star at ({x}, {y}) measured {d:.3} px away");
    }
}

#[test]
fn brighter_star_has_more_flux() {
    let mut img = sky(256, 128, 0.03, 0.002, 8);
    add_star(&mut img, 60.0, 60.0, 1.0, SIGMA);
    add_star(&mut img, 180.0, 60.0, 4.0, SIGMA);
    let stars: Vec<DetectedStar> = measure_all(&img).into_iter().map(|(s, _)| s).collect();
    let faint = nearest(&stars, 60.0, 60.0).unwrap().0;
    let bright = nearest(&stars, 180.0, 60.0).unwrap().0;
    assert!(bright.flux > 3.0 * faint.flux, "bright {} vs faint {}", bright.flux, faint.flux);
}

#[test]
fn size_is_roughly_right() {
    let mut img = sky(128, 128, 0.03, 0.002, 9);
    add_star(&mut img, 64.3, 64.6, 3.0, SIGMA);
    let stars: Vec<DetectedStar> = measure_all(&img).into_iter().map(|(s, _)| s).collect();
    let s = nearest(&stars, 64.3, 64.6).unwrap().0;
    let true_fwhm = 2.3548 * SIGMA;
    // Only above-threshold pixels are measured, so the size reads a little small
    assert!(
        s.fwhm_px > 0.6 * true_fwhm && s.fwhm_px < 1.2 * true_fwhm,
        "fwhm {} vs true {}",
        s.fwhm_px,
        true_fwhm
    );
}

#[test]
fn saturated_flag() {
    let mut img = sky(256, 128, 0.03, 0.002, 10);
    add_star(&mut img, 60.0, 60.0, 1.0, SIGMA); // peak ~0.25, not clipped
    add_star(&mut img, 180.0, 60.0, 40.0, SIGMA); // clipped at 1.0
    let stars: Vec<DetectedStar> = measure_all(&img).into_iter().map(|(s, _)| s).collect();
    assert!(!nearest(&stars, 60.0, 60.0).unwrap().0.saturated);
    assert!(nearest(&stars, 180.0, 60.0).unwrap().0.saturated);
}

#[test]
fn saturated_star_is_still_centred() {
    let mut img = sky(128, 128, 0.03, 0.002, 11);
    add_star(&mut img, 64.4, 63.7, 40.0, SIGMA);
    let stars: Vec<DetectedStar> = measure_all(&img).into_iter().map(|(s, _)| s).collect();
    let (s, d) = nearest(&stars, 64.4, 63.7).unwrap();
    assert!(s.saturated);
    assert!(d < 0.15, "saturated star off by {d:.3} px");
}

// ===========================================================================
// looks_like_hot_pixel
// ===========================================================================

#[test]
fn single_bright_pixel_is_hot() {
    let mut img = sky(128, 128, 0.03, 0.002, 12);
    img.set(70, 40, 0.8);
    let bg = BackgroundMap::estimate_background(&img, 64);
    let mask = bg.threshold(&img, 5.0);
    let blobs = label_blobs(&mask, img.width, img.height);
    assert_eq!(blobs.len(), 1);
    let star = measure_blob(&blobs[0], &img, &bg);
    assert!(looks_like_hot_pixel(&star, &blobs[0]));
}

#[test]
fn real_stars_are_not_hot() {
    let mut img = sky(256, 128, 0.03, 0.002, 13);
    for (k, flux) in [0.5, 1.0, 3.0, 10.0, 40.0].iter().enumerate() {
        add_star(&mut img, 30.0 + 45.0 * k as f64, 64.0, *flux, SIGMA);
    }
    let bg = BackgroundMap::estimate_background(&img, 64);
    let mask = bg.threshold(&img, 5.0);
    for blob in label_blobs(&mask, img.width, img.height) {
        let star = measure_blob(&blob, &img, &bg);
        if blob.pixels.len() >= 3 {
            assert!(
                !looks_like_hot_pixel(&star, &blob),
                "star at ({:.1}, {:.1}) wrongly marked hot (fwhm {:.2})",
                star.x,
                star.y,
                star.fwhm_px
            );
        }
    }
}

// ===========================================================================
// detect_stars (whole pipeline, synthetic)
// ===========================================================================

#[test]
fn finds_all_stars_and_sorts_brightest_first() {
    let mut img = sky(400, 300, 0.03, 0.004, 14);
    let stars_in = [(80.3, 70.6, 2.0), (200.1, 150.9, 8.0), (320.7, 220.2, 4.0), (120.5, 240.5, 1.0)];
    for &(x, y, f) in &stars_in {
        add_star(&mut img, x, y, f, SIGMA);
    }
    let found = detect_stars(&img, &DetectionConfig::default());
    assert_eq!(found.len(), 4, "found {found:?}");
    // Brightest first: 8, 4, 2, 1
    for (s, &(x, y)) in found.iter().zip(&[(200.1, 150.9), (320.7, 220.2), (80.3, 70.6), (120.5, 240.5)]) {
        let d = ((s.x - x).powi(2) + (s.y - y).powi(2)).sqrt();
        assert!(d < 0.15, "expected star at ({x}, {y}), got ({:.2}, {:.2})", s.x, s.y);
    }
}

#[test]
fn ignores_hot_pixels() {
    let mut img = sky(400, 300, 0.03, 0.004, 15);
    add_star(&mut img, 150.0, 150.0, 3.0, SIGMA);
    for &(x, y) in &[(30, 40), (300, 50), (220, 260), (380, 200)] {
        img.set(x, y, 0.9);
    }
    let found = detect_stars(&img, &DetectionConfig::default());
    assert_eq!(found.len(), 1, "found {found:?}");
}

#[test]
fn hot_pixels_kept_when_rejection_is_off() {
    let mut img = sky(400, 300, 0.03, 0.004, 16);
    // A single hot pixel. min_pixels = 1 so only the hot-pixel check can reject it.
    img.set(100, 100, 0.9);
    let cfg = DetectionConfig { min_pixels: 1, reject_hot_pixels: false, ..Default::default() };
    assert_eq!(detect_stars(&img, &cfg).len(), 1);
    let cfg = DetectionConfig { min_pixels: 1, reject_hot_pixels: true, ..Default::default() };
    assert_eq!(detect_stars(&img, &cfg).len(), 0);
}

#[test]
fn ignores_stars_near_the_edge() {
    let mut img = sky(400, 300, 0.03, 0.004, 17);
    add_star(&mut img, 200.0, 150.0, 3.0, SIGMA); // centre: kept
    add_star(&mut img, 4.0, 150.0, 3.0, SIGMA); // 4 px from left edge: dropped
    add_star(&mut img, 200.0, 296.0, 3.0, SIGMA); // 4 px from bottom: dropped
    let found = detect_stars(&img, &DetectionConfig::default());
    assert_eq!(found.len(), 1, "found {found:?}");
    assert!((found[0].x - 200.0).abs() < 0.2);
}

#[test]
fn ignores_large_glows() {
    let mut img = sky(400, 300, 0.03, 0.004, 18);
    add_star(&mut img, 300.0, 150.0, 3.0, SIGMA);
    // A big bright patch, like a street light or the Moon (40 x 40 = 1600 px)
    for y in 100..140 {
        for x in 60..100 {
            img.set(x, y, 0.6);
        }
    }
    let found = detect_stars(&img, &DetectionConfig::default());
    assert_eq!(found.len(), 1, "found {found:?}");
    assert!((found[0].x - 300.0).abs() < 0.2);
}

/// Sky with a uniform disc centred on a tile corner, so that it covers only a
/// small part of each background tile.
fn sky_with_disc(radius: f64, value: f32) -> GrayImage {
    let mut img = sky(400, 300, 0.03, 0.004, 21);
    for y in 0..img.height {
        for x in 0..img.width {
            let (dx, dy) = (x as f64 + 0.5 - 192.0, y as f64 + 0.5 - 128.0);
            if dx * dx + dy * dy <= radius * radius {
                img.set(x, y, value);
            }
        }
    }
    img
}

#[test]
fn keeps_large_saturated_star() {
    // ~800 px, like the brightest star in DSCF0023
    let found = detect_stars(&sky_with_disc(16.0, 1.0), &DetectionConfig::default());
    assert_eq!(found.len(), 1, "found {found:?}");
    assert!(found[0].saturated);
    assert!(found[0].npix > DetectionConfig::default().max_pixels);
    assert_close(found[0].x, 192.0, 0.1, "x");
    assert_close(found[0].y, 128.0, 0.1, "y");
}

#[test]
fn ignores_large_unsaturated_blob() {
    // Same size but not saturated: foliage or cloud, not a star
    let found = detect_stars(&sky_with_disc(16.0, 0.4), &DetectionConfig::default());
    assert!(found.is_empty(), "found {found:?}");
}

#[test]
fn ignores_huge_saturated_blob() {
    // ~2800 px: the Moon or a street light, even though it is saturated
    let found = detect_stars(&sky_with_disc(30.0, 1.0), &DetectionConfig::default());
    assert!(found.is_empty(), "found {found:?}");
}

#[test]
fn keeps_only_max_stars() {
    let mut img = sky(600, 400, 0.03, 0.004, 19);
    for k in 0..30 {
        let (x, y) = (40.0 + 50.0 * (k % 10) as f64, 60.0 + 120.0 * (k / 10) as f64);
        add_star(&mut img, x + 0.3, y + 0.6, 1.0 + k as f64, SIGMA);
    }
    let cfg = DetectionConfig { max_stars: 10, ..Default::default() };
    let found = detect_stars(&img, &cfg);
    assert_eq!(found.len(), 10);
    // The 10 kept must be the 10 brightest (flux 21..30)
    assert!(found.iter().all(|s| s.flux > found[9].flux - 1e-9));
    assert!(found.windows(2).all(|p| p[0].flux >= p[1].flux));
}

#[test]
fn blank_sky_finds_nothing() {
    let img = sky(400, 300, 0.03, 0.004, 20);
    assert!(detect_stars(&img, &DetectionConfig::default()).is_empty());
}

// ===========================================================================
// Part 2: real test images vs truth files
// ===========================================================================

mod truth_files {
    use super::*;
    use rust_lib_plate_solve::engine::image::load_jpeg;
    use std::path::PathBuf;

    fn testdata(name: &str) -> PathBuf {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata").join(name);
        assert!(
            path.exists(),
            "missing {}\nGenerate the test set first (from the repo root):\n  \
             python tools/make_starfield.py --catalogue tools/hyg_v42.csv.gz --batch --k1 0 --out testdata",
            path.display()
        );
        path
    }

    /// Truth star positions (x, y), brightest first.
    fn truth_stars(stem: &str) -> Vec<(f64, f64)> {
        let text = std::fs::read_to_string(testdata(&format!("{stem}.json"))).unwrap();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        json["stars"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| (s["x"].as_f64().unwrap(), s["y"].as_f64().unwrap()))
            .collect()
    }

    /// Score only the brightest detections: the truth files leave out the
    /// faintest stars, so with more than this we'd find stars they don't list.
    const SCORED_STARS: usize = 100;

    struct Score {
        detected: usize,
        recall_brightest_30: f64,
        median_offset_px: f64,
        unmatched: usize,
    }

    fn score(stem: &str) -> Score {
        let (img, _) = load_jpeg(&testdata(&format!("{stem}.jpg"))).unwrap();
        let cfg = DetectionConfig { max_stars: SCORED_STARS, ..Default::default() };
        let found = detect_stars(&img, &cfg);
        let truth = truth_stars(stem);

        // Brightest 30 truth stars that are inside the edge margin
        let m = cfg.edge_margin_px as f64 + 1.0;
        let (w, h) = (img.width as f64, img.height as f64);
        let targets: Vec<(f64, f64)> = truth
            .iter()
            .copied()
            .filter(|&(x, y)| x > m && y > m && x < w - m && y < h - m)
            .take(30)
            .collect();
        let hits = targets
            .iter()
            .filter(|&&(x, y)| nearest(&found, x, y).map_or(false, |(_, d)| d < 1.5))
            .count();

        // How far each detection is from its nearest truth star
        let mut offsets = Vec::new();
        let mut unmatched = 0;
        for s in &found {
            let d = truth
                .iter()
                .map(|&(x, y)| ((s.x - x).powi(2) + (s.y - y).powi(2)).sqrt())
                .fold(f64::INFINITY, f64::min);
            if d < 2.0 {
                offsets.push(d);
            } else {
                unmatched += 1;
            }
        }
        offsets.sort_by(|a, b| a.total_cmp(b));
        let median_offset_px = offsets.get(offsets.len() / 2).copied().unwrap_or(f64::INFINITY);

        Score {
            detected: found.len(),
            recall_brightest_30: hits as f64 / targets.len().max(1) as f64,
            median_offset_px,
            unmatched,
        }
    }

    fn check_standard(stem: &str) {
        let s = score(stem);
        println!(
            "{stem}: {} stars, recall {:.0}%, median offset {:.3} px, unmatched {}",
            s.detected,
            100.0 * s.recall_brightest_30,
            s.median_offset_px,
            s.unmatched
        );
        assert_eq!(s.detected, SCORED_STARS, "{stem}: too few stars");
        assert!(s.recall_brightest_30 >= 0.9, "{stem}: recall {:.2}", s.recall_brightest_30);
        assert!(s.median_offset_px < 0.3, "{stem}: offset {:.3}", s.median_offset_px);
        assert!(s.unmatched <= 3, "{stem}: {} detections match no star", s.unmatched);
    }

    #[test]
    fn standard_16mm_images() {
        for stem in ["16mm_carina", "16mm_omegacen", "16mm_scp", "16mm_orion"] {
            check_standard(stem);
        }
    }

    #[test]
    fn standard_50mm_images() {
        for stem in ["50mm_carina", "50mm_omegacen", "50mm_scp", "50mm_orion"] {
            check_standard(stem);
        }
    }

    #[test]
    fn hard_images_still_give_enough_stars() {
        // Trailed and bright-sky frames: just need enough stars to try a solve
        for stem in ["16mm_hard_trailed", "16mm_hard_brightsky"] {
            let s = score(stem);
            println!(
                "{stem}: {} stars, recall {:.0}%, median offset {:.3} px, unmatched {}",
                s.detected,
                100.0 * s.recall_brightest_30,
                s.median_offset_px,
                s.unmatched
            );
            assert!(s.detected >= 15, "{stem}: only {} stars", s.detected);
            assert!(s.recall_brightest_30 >= 0.7, "{stem}: recall {:.2}", s.recall_brightest_30);
        }
    }
}
