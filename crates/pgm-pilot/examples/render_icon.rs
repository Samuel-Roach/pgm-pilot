//! Renders `assets/icon/icon.svg` into the app icon files:
//! `assets/icon/icon-512.png` (the dock icon set at start-up) and a macOS
//! iconset that `tools/make-icons.sh` turns into `assets/icon/PGM Pilot.icns`.
//!
//! cargo run -p pgm-pilot --example render_icon -- <iconset dir>

use std::path::{Path, PathBuf};

fn render(tree: &resvg::usvg::Tree, size: u32, out: &Path) {
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("pixmap");
    let scale = size as f32 / tree.size().width();
    resvg::render(tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    pixmap.save_png(out).expect("write png");
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon");
    let svg = std::fs::read(dir.join("icon.svg")).expect("read icon.svg");
    let tree = resvg::usvg::Tree::from_data(&svg, &resvg::usvg::Options::default()).expect("parse icon.svg");
    render(&tree, 512, &dir.join("icon-512.png"));
    let set: PathBuf = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("pgm-pilot.iconset"));
    std::fs::create_dir_all(&set).expect("iconset dir");
    for base in [16, 32, 128, 256, 512] {
        render(&tree, base, &set.join(format!("icon_{base}x{base}.png")));
        render(&tree, base * 2, &set.join(format!("icon_{base}x{base}@2x.png")));
    }
    println!("{}", set.display());
}
