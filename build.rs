//! Build script: only tells cargo when to rebuild.
//!
//! rust-embed (src/assets.rs) tracks the files it embedded, but not files added to its folders later — in a
//! release build a freshly built `frontend/dist/app.js` (or a new file under `assets/`) would be missing until an
//! unrelated change. Watching both directories reruns this script, and with it recompiles the crate, whenever
//! anything inside them changes.

fn main() {
    println!("cargo::rerun-if-changed=assets");
    println!("cargo::rerun-if-changed=frontend/dist");
    // Source files are tracked by rustc's dep-info; listing them here is not needed.
}
