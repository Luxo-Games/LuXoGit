use resvg::{tiny_skia, usvg};
use std::{env, fs, path::PathBuf};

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
    // Rasterize the same symbols that the interactive prototype uses. Keep
    // SVG parsing and rendering out of the shipped application.
    let prototype = "../LuXoGit Design/Prototype/LuXoGit.html";
    println!("cargo:rerun-if-changed={prototype}");
    let html = fs::read_to_string(prototype).unwrap();
    let mut names = Vec::new();
    let mut pixels = Vec::new();
    let mut add = |name: &str, svg: String| {
        let svg = svg.replace("currentColor", "#ffffff");
        let tree = usvg::Tree::from_str(&svg, &Default::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut tile = tiny_skia::Pixmap::new(64, 64).unwrap();
        resvg::render(&tree, tiny_skia::Transform::identity(), &mut tile.as_mut());
        names.push(name.to_owned());
        pixels.extend(rgba(&tile));
    };
    for block in html.split("<symbol ").skip(1) {
        let (header, content) = block.split_once('>').unwrap();
        let attr = |key| header.split_once(key).unwrap().1.split('"').next().unwrap();
        let name = attr("id=\"");
        let bounds = attr("viewBox=\"");
        let (paths, _) = content.split_once("</symbol>").unwrap();
        add(
            name.strip_prefix("ic-").unwrap_or(name),
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="{bounds}">{paths}</svg>"#
            ),
        );
    }
    for (name, variable) in [
        ("Local", "laptop"),
        ("Owner", "owner"),
        ("Repository", "repoIcon"),
    ] {
        let prefix = format!("const {variable}='<svg ");
        let source = html
            .split_once(&prefix)
            .unwrap()
            .1
            .split_once("</svg>")
            .unwrap()
            .0;
        add(
            name,
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" {source}</svg>"#
            ),
        );
    }
    for (name, paths) in [
        (
            "Remote",
            r#"<circle cx="10" cy="10" r="8"/><ellipse cx="10" cy="10" rx="3.3" ry="8"/><path d="M2 10h16"/>"#,
        ),
        ("Chevron", r#"<path d="m8 5 5 5-5 5"/>"#),
        ("Down", r#"<path d="m5 8 5 5 5-5"/>"#),
        ("Plus", r#"<path d="M10 4v12M4 10h12"/>"#),
        (
            "File",
            r#"<path d="M4 2h7l5 5v11H4z M11 2v5h5 M7 11h6 M7 14h5"/>"#,
        ),
    ] {
        add(
            name,
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 20 20" fill="none" stroke="white" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{paths}</svg>"#
            ),
        );
    }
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

fn rgba(image: &tiny_skia::Pixmap) -> Vec<u8> {
    image
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}
