use super::*;
use ::image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use std::{fs, io::Cursor};

fn encoded(format: ImageFormat, width: u32, color: [u8; 3]) -> Vec<u8> {
    let pixels = RgbImage::from_pixel(width, 24, Rgb(color));
    let mut bytes = Cursor::new(vec![]);
    DynamicImage::ImageRgb8(pixels)
        .write_to(&mut bytes, format)
        .unwrap();
    bytes.into_inner()
}

fn conflict(format: ImageFormat, incoming: Option<&[u8]>) -> (BranchUi, &'static str, Vec<u8>) {
    let mut ui = BranchUi::new();
    let root = ui.app.tabs[0].repo.root.clone();
    let run = |args: &[&str]| assert!(git(&root).args(args).status().unwrap().success());
    let name = if format == ImageFormat::Png {
        "poster.png"
    } else {
        "poster.JPEG"
    };
    let path = root.join(name);
    run(&["config", "core.autocrlf", "false"]);
    fs::write(&path, encoded(format, 16, [40, 40, 40])).unwrap();
    run(&["add", name]);
    run(&["commit", "-qm", "Base"]);
    run(&["switch", "-qc", "topic"]);
    if let Some(incoming) = incoming {
        fs::write(&path, incoming).unwrap();
    } else {
        run(&["rm", "-q", "--", name]);
    }
    run(&["commit", "-qam", "Incoming artwork"]);
    run(&["switch", "-q", "main"]);
    let current = encoded(format, 32, [225, 28, 66]);
    fs::write(&path, &current).unwrap();
    run(&["commit", "-qam", "Current artwork"]);
    assert_eq!(
        git(&root)
            .args(["merge", "topic"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
    ui.app.tabs[0] = Session::open(root).unwrap();
    ui.app.tabs[0].changes.open_conflict();
    (ui, name, current)
}

fn index(root: &Path) -> Vec<u8> {
    git(root)
        .args(["ls-files", "--stage", "-z"])
        .output()
        .unwrap()
        .stdout
}

#[test]
fn png_and_jpeg_share_zoom_cancel_then_save_exact_bytes_before_staging() {
    for format in [ImageFormat::Png, ImageFormat::Jpeg] {
        let incoming = encoded(format, 48, [0, 170, 220]);
        let (mut ui, name, current) = conflict(format, Some(&incoming));
        if format == ImageFormat::Png {
            ui.size = vec2(760., 480.);
        }
        let root = ui.app.tabs[0].repo.root.clone();
        let path = root.join(name);
        let before = index(&root);
        let left = ui.wait("32 × 24 px");
        let right = ui.wait("48 × 24 px");
        assert!(left.x < right.x && (left.y - right.y).abs() < 1.);
        ui.wait("Current");
        ui.wait("main");
        ui.wait("Incoming");
        ui.wait("topic");
        ui.click("+");
        ui.wait("125%");
        ui.click("Fit");
        ui.wait("100%");
        let footer = ui.wait("Back to Changes");
        for action in ["Use current", "Use incoming"] {
            let button = ui.wait(action);
            assert!(
                button.y + 32. < footer.y,
                "{action} at {button:?}, footer at {footer:?}"
            );
        }
        ui.click("Use current");
        ui.click("Use incoming");
        ui.click("Back to Changes");
        ui.wait("Resolve");
        assert_eq!(index(&root), before);
        assert_eq!(fs::read(&path).unwrap(), current);
        ui.click("Resolve");
        ui.wait("48 × 24 px");
        ui.click("Use incoming");
        ui.click("Save result");
        ui.wait("Edit result");
        assert_eq!(fs::read(&path).unwrap(), incoming);
        assert_eq!(index(&root), before);
        ui.click("Stage");
        ui.wait("Unstaged   0");
        assert!(
            git(&root)
                .args(["ls-files", "-u"])
                .output()
                .unwrap()
                .stdout
                .is_empty()
        );
        assert_eq!(
            git(&root)
                .args(["show", &format!(":{name}")])
                .output()
                .unwrap()
                .stdout,
            incoming
        );
    }
}

#[test]
fn unavailable_image_preserves_other_preview_export_and_deletion_checks() {
    let invalid = b"\x89PNG\r\n\x1a\n".to_vec();
    let oversized = encoded(ImageFormat::Png, 4097, [20, 40, 120]);
    for (incoming, reason) in [
        (None, "file deleted"),
        (Some(invalid), "invalid PNG or JPEG"),
        (Some(oversized), "image exceeds preview limits"),
    ] {
        let (mut ui, name, current) = conflict(ImageFormat::Png, incoming.as_deref());
        let root = ui.app.tabs[0].repo.root.clone();
        let before = index(&root);
        ui.wait("32 × 24 px");
        ui.wait(&format!("Incoming preview unavailable · {reason}"));
        let outside = tempfile::tempdir().unwrap();
        let copy = outside.path().join("original.copy");
        ui.ctx
            .data_mut(|d| d.insert_temp(Id::new("test export conflict"), copy.clone()));
        let buttons = ui
            .labels
            .iter()
            .filter(|(s, _)| s == "Export version…")
            .map(|(_, pos)| *pos)
            .collect::<Vec<_>>();
        assert_eq!(buttons.len(), 1 + usize::from(incoming.is_some()));
        ui.click_at(*buttons.last().unwrap());
        ui.wait(&format!("Exported to {}", copy.display()));
        assert_eq!(
            fs::read(copy).unwrap(),
            incoming.as_ref().unwrap_or(&current).as_slice()
        );
        let choose = ui.wait("Use incoming");
        assert!(
            choose.y + 16. < ui.size.y - 50.,
            "Selection overlaps footer at {choose:?}"
        );
        ui.click_at(choose);
        if incoming.is_none() {
            ui.click("Save deletion…");
            ui.click("Cancel");
        }
        ui.click("Back to Changes");
        ui.wait("Resolve");
        assert_eq!(fs::read(root.join(name)).unwrap(), current);
        assert_eq!(index(&root), before);
    }
}

#[test]
fn large_image_versions_allow_export_and_save_with_or_without_a_preview() {
    use ::image::{
        ExtendedColorType, ImageEncoder,
        codecs::png::{CompressionType, FilterType, PngEncoder},
    };

    for (format, label) in [
        (ImageFormat::Png, "2048 × 1024 px"),
        (
            ImageFormat::Jpeg,
            "Incoming preview unavailable · encoded image exceeds 32 MiB",
        ),
    ] {
        let mut large = Vec::new();
        if format == ImageFormat::Png {
            PngEncoder::new_with_quality(
                &mut large,
                CompressionType::Uncompressed,
                FilterType::NoFilter,
            )
            .write_image(
                &vec![128; 8 * 1024 * 1024],
                2048,
                1024,
                ExtendedColorType::Rgba8,
            )
            .unwrap();
        } else {
            large = encoded(format, 48, [60, 200, 125]);
            large.resize(32 * 1024 * 1024 + 1, 0);
        }
        assert!(large.len() > 8 * 1024 * 1024);
        let (mut ui, name, current) = conflict(format, Some(&large));
        let root = ui.app.tabs[0].repo.root.clone();
        let before = index(&root);
        ui.wait("32 × 24 px");
        ui.wait(label);
        let outside = tempfile::tempdir().unwrap();
        let copy = outside.path().join("large.copy");
        ui.ctx
            .data_mut(|d| d.insert_temp(Id::new("test export conflict"), copy.clone()));
        let export = ui
            .labels
            .iter()
            .rev()
            .find(|(s, _)| s == "Export version…")
            .unwrap()
            .1;
        ui.click_at(export);
        ui.wait(&format!("Exported to {}", copy.display()));
        assert_eq!(fs::read(copy).unwrap(), large);
        ui.click("Use incoming");
        assert_eq!(fs::read(root.join(name)).unwrap(), current);
        assert_eq!(index(&root), before);
        ui.click("Save result");
        ui.wait("Edit result");
        assert_eq!(fs::read(root.join(name)).unwrap(), large);
        assert_eq!(index(&root), before);
        ui.click("Stage");
        ui.wait("Unstaged   0");
        assert!(
            git(&root)
                .args(["ls-files", "-u"])
                .output()
                .unwrap()
                .stdout
                .is_empty()
        );
    }
}
