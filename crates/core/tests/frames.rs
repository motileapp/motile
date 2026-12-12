//! The Mac's and iOS's frames in `fixtures/frames`, which the other clients are held to, have every
//! golden tree and every node of it (`scripts/compare-frames.sh --bless` writes them).

#[allow(dead_code)]
#[path = "../examples/compare_frames.rs"]
mod compare_frames;

use std::path::Path;

#[test]
fn the_references_lay_out_every_golden_tree() {
    let frames = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/frames");
    for (client, mobile) in [("mac", false), ("ios", true)] {
        let folder = frames.join(client);
        let drift = compare_frames::compare_folders(&folder, &folder, mobile, "").drift;
        assert!(drift.is_empty(), "{client}'s frames:\n{}", drift.join("\n"));
    }
}
