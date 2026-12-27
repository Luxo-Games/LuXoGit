use resvg::{tiny_skia, usvg};
use std::{env, fs, path::PathBuf};

fn main() {
    // Keep the SVG as the source of truth without shipping a parser and
    // rasterizer for a single fixed-size window icon.
    let source = "../LuXoGit Design/Figures/LuXoGit cup.svg";
    println!("cargo:rerun-if-changed={source}");
    let tree = usvg::Tree::from_data(&fs::read(source).unwrap(), &Default::default()).unwrap();
    let mut image = tiny_skia::Pixmap::new(128, 128).unwrap();
    let scale = 128.0 / tree.size().width();
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(0.0, 4.0);
    resvg::render(&tree, transform, &mut image.as_mut());
    let rgba: Vec<u8> = image
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("cup.rgba"), rgba).unwrap();
}
