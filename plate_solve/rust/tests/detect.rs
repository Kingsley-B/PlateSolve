//! Detection tests against the generated test images.
//! Needs ../../testdata (run tools/make_starfield.py --batch first).

#[path = "../examples/common/mod.rs"]
#[allow(dead_code)]
mod common;

#[test]
#[ignore = "TODO: implement image + detect"]
fn finds_brightest_stars_16mm() {
    // For each 16mm_*.jpg (not "hard"): detect, then
    // score_detection(..., n_brightest = 30, radius_px = 2.0):
    //   recall >= 0.9, median offset < 0.3 px.
    todo!()
}

#[test]
#[ignore = "TODO"]
fn finds_brightest_stars_50mm() {
    todo!()
}

#[test]
#[ignore = "TODO"]
fn ignores_hot_pixels() {
    // Few unmatched detections among the brightest 50.
    todo!()
}

#[test]
#[ignore = "TODO"]
fn copes_with_bright_sky_and_trails() {
    // The two "hard" images: enough stars detected to attempt a solve (>= 15).
    todo!()
}
