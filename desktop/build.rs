mod icon_atlas;
mod notice_check;

use flate2::{Compression, write::ZlibEncoder};
use icon_atlas::rgba;
use resvg::{tiny_skia, usvg};
use std::{env, fs, io::Write, path::PathBuf};

fn embed_notices(out: &std::path::Path) {
    let read = |file: &str| {
        println!("cargo:rerun-if-changed={file}");
        fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("Cannot read {file}: {e}"))
            .replace("\r\n", "\n")
    };
    let inputs = [
        "../Cargo.lock",
        "../Cargo.toml",
        "../core/Cargo.toml",
        "Cargo.toml",
        "THIRD_PARTY_NOTICES.txt",
    ]
    .map(read);
    notice_check::verify(&inputs, &read("THIRD_PARTY_NOTICES.sha256"))
        .unwrap_or_else(|e| panic!("{e}. Review tools/THIRD_PARTY.md and regenerate the notices."));

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(inputs[4].as_bytes()).unwrap();
    fs::write(out.join("notices.zlib"), encoder.finish().unwrap()).unwrap();
}

fn build_info() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use semver::Version;
    for key in [
        "LUXOGIT_RELEASE_TAG",
        "LUXOGIT_RELEASE_CHANNEL",
        "LUXOGIT_REVISION",
        "LUXOGIT_UPDATE_BASE",
        "LUXOGIT_UPDATE_KEY",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let var = |name| env::var(name).unwrap_or_default();
    let tag = var("LUXOGIT_RELEASE_TAG");
    let revision = var("LUXOGIT_REVISION");
    let base = var("LUXOGIT_UPDATE_BASE");
    let key = var("LUXOGIT_UPDATE_KEY");
    if tag.is_empty() {
        assert!(
            base.is_empty() && key.is_empty(),
            "An update feed requires a release tag"
        );
    } else {
        let version = Version::parse(
            tag.strip_prefix('v')
                .expect("Expected a v-prefixed release tag"),
        )
        .expect("Invalid release version");
        assert!(version.build.is_empty() && tag.len() <= 80);
        let channel = match var("LUXOGIT_RELEASE_CHANNEL").as_str() {
            "preview" => "preview",
            "" if !version.pre.is_empty() => "preview",
            "" | "stable" if version.pre.is_empty() => "stable",
            _ => panic!("Invalid release channel for {tag}"),
        };
        println!("cargo:rustc-env=LUXOGIT_DEFAULT_CHANNEL={channel}");
        assert!(
            revision.len() == 40 && revision.bytes().all(|c| c.is_ascii_hexdigit()),
            "Expected the full release commit ID"
        );
        println!("cargo:rustc-env=LUXOGIT_VERSION={version}");
        println!("cargo:rustc-env=LUXOGIT_BUILD={revision}");
    }
    if !base.is_empty() || !key.is_empty() {
        let url = url::Url::parse(&base).expect("Invalid distribution URL");
        assert!(
            url.scheme() == "https"
                && url.has_host()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && base.ends_with('/')
                && url.as_str() == base,
            "Expected a canonical HTTPS directory URL without credentials"
        );
        assert_eq!(
            STANDARD
                .decode(&key)
                .expect("Invalid update public key")
                .len(),
            32
        );
        println!("cargo:rustc-env=LUXOGIT_FEED={base}");
        println!("cargo:rustc-env=LUXOGIT_VERIFY_KEY={key}");
    }
}

fn main() {
    build_info();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    embed_notices(&out);
    println!("cargo:rerun-if-changed=icon_atlas.rs");
    println!("cargo:rerun-if-changed=icons.svg");
    let (names, pixels) = icon_atlas::render(include_str!("icons.svg"), "desktop/icons.svg")
        .unwrap_or_else(|error| panic!("{error}"));
    fs::write(out.join("icon_names.rs"), format!("&{names:?}")).unwrap();
    fs::write(out.join("art.rgba"), pixels).unwrap();

    let source = "../LuXoGit Design/Figures/LuXoGit cup.svg";
    println!("cargo:rerun-if-changed={source}");
    let tree = usvg::Tree::from_data(&fs::read(source).unwrap(), &Default::default()).unwrap();
    let cup = |size: u32| {
        let mut image = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        let transform =
            tiny_skia::Transform::from_scale(scale, scale).post_translate(0.0, size as f32 / 32.0);
        resvg::render(&tree, transform, &mut image.as_mut());
        rgba(&image)
    };
    fs::write(out.join("cup.rgba"), cup(128)).unwrap();

    // Let iconutil consume the same SVG as the window icon, including Retina sizes.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let set = out.join("LuXoGit.iconset");
        fs::create_dir_all(&set).unwrap();
        for points in [16, 32, 128, 256, 512] {
            for (scale, suffix) in [(1, ""), (2, "@2x")] {
                let size = points * scale;
                let file = set.join(format!("icon_{points}x{points}{suffix}.png"));
                image::save_buffer(file, &cup(size), size, size, image::ColorType::Rgba8)
                    .expect("render the macOS icon");
            }
        }
    }

    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        use image::codecs::ico::{IcoEncoder, IcoFrame};

        let frames = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256].map(|size| {
            IcoFrame::as_png(&cup(size), size, size, image::ExtendedColorType::Rgba8).unwrap()
        });
        let icon = out.join("cup.ico");
        IcoEncoder::new(fs::File::create(&icon).unwrap())
            .encode_images(&frames)
            .unwrap();
        let mut resource = winresource::WindowsResource::new();
        if let Ok(tag) = env::var("LUXOGIT_RELEASE_TAG")
            && let Some(version) = tag.strip_prefix('v')
        {
            resource
                .set("ProductVersion", version)
                .set("FileVersion", version);
        }
        resource
            .set_icon(icon.to_str().unwrap())
            .compile()
            .expect("embed the LuXoGit icon in the Windows executable");
    }
}
