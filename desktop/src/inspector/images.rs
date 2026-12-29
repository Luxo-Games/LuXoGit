//! Decode committed PNG/JPEG bytes on the patch worker. Limit compressed
//! input in core, then bound dimensions, allocation and texture upload here.
use super::*;
use ::image::{ImageError, ImageFormat, ImageReader, Limits};
use std::{io::Cursor, path::Path};

pub(crate) fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| {
            ["png", "jpg", "jpeg"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind))
        })
}

pub(super) fn decode(ctx: &Context, bytes: &[u8]) -> Option<TextureHandle> {
    preview(ctx, bytes).ok()
}

pub(crate) fn preview(ctx: &Context, bytes: &[u8]) -> Result<TextureHandle, &'static str> {
    const INVALID: &str = "invalid PNG or JPEG";
    const LARGE: &str = "image exceeds preview limits";
    let reason = |error| match error {
        ImageError::Limits(_) => LARGE,
        _ => INVALID,
    };
    let Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg)) = ::image::guess_format(bytes) else {
        return Err(INVALID);
    };
    let max = ctx.input(|i| i.max_texture_side.min(4096)) as u32;
    let mut limits = Limits::default();
    limits.max_image_width = Some(max);
    limits.max_image_height = Some(max);
    limits.max_alloc = Some(48 * 1024 * 1024);
    let reader = || {
        let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
        reader.limits(limits.clone());
        reader
    };
    let (width, height) = reader().into_dimensions().map_err(reason)?;
    if width > max || height > max || u64::from(width) * u64::from(height) > 8 * 1024 * 1024 {
        return Err(LARGE);
    }
    let image = reader().decode().map_err(reason)?;
    let rgba = image.into_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Ok(ctx.load_texture(
        "Git snapshot",
        ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()),
        TextureOptions::LINEAR,
    ))
}

pub(super) struct Images([Option<TextureHandle>; 2]);

impl Images {
    pub(super) fn load(
        ctx: &Context,
        repo: &Repository,
        range: &Diff,
        change: &Change,
    ) -> Option<Self> {
        if !supported(&change.path) {
            return None;
        }
        let mut sides = [None, None];
        for (slot, blob) in sides.iter_mut().zip(range.binary_sides(repo, change)) {
            if let Some(result) = blob {
                *slot = Some(decode(ctx, &result.ok()?)?);
            }
        }
        sides.iter().any(Option::is_some).then_some(Self(sides))
    }

    pub(super) fn show(&self, ui: &mut Ui, id: Id, zoom: &mut Option<f32>) {
        let available = ui.available_size();
        let columns = self.0.iter().flatten().count();
        let width = ((available.x - 12.) / columns as f32).max(1.);
        let height = (available.y - 56.).max(1.);
        let fit = self.0.iter().flatten().fold(1_f32, |scale, texture| {
            let size = texture.size_vec2();
            scale.min(width / size.x).min(height / size.y)
        });
        ui.horizontal(|ui| {
            ui.add_space(5.);
            zoom_controls(ui, zoom, fit);
        });
        let scale = zoom.unwrap_or(fit);
        ui.columns(columns, |panes| {
            let mut panes = panes.iter_mut();
            for (name, image) in ["Before", "After"].into_iter().zip(&self.0) {
                let Some(texture) = image else { continue };
                let panel = panes.next().unwrap();
                let [w, h] = texture.size();
                let title = format!("{name} · {w} × {h}");
                panel
                    .add(Label::new(RichText::new(&title).color(MUTED)).truncate())
                    .on_hover_text(title);
                ScrollArea::both()
                    .id_salt((id, name))
                    .min_scrolled_height(0.)
                    .show(panel, |ui| {
                        ui.image((texture.id(), texture.size_vec2() * scale));
                    });
            }
        });
    }
}

pub(crate) fn zoom_controls(ui: &mut Ui, zoom: &mut Option<f32>, fit: f32) {
    if ui.button("Fit").clicked() {
        *zoom = None;
    }
    if ui.button("−").on_hover_text("Zoom out").clicked() {
        *zoom = Some((zoom.unwrap_or(fit) / 1.25).max(0.001));
    }
    if ui.button("+").on_hover_text("Zoom in").clicked() {
        *zoom = Some((zoom.unwrap_or(fit) * 1.25).min(8.));
    }
    if ui
        .button(format!("{:.0}%", zoom.unwrap_or(fit) * 100.))
        .on_hover_text("Actual size")
        .clicked()
    {
        *zoom = Some(1.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn png_and_jpeg_use_native_dimensions_and_bad_data_falls_back() {
        let ctx = Context::default();
        for format in [ImageFormat::Png, ImageFormat::Jpeg] {
            let mut bytes = Cursor::new(Vec::new());
            ::image::DynamicImage::new_rgb8(7, 5)
                .write_to(&mut bytes, format)
                .unwrap();
            assert_eq!(decode(&ctx, bytes.get_ref()).unwrap().size(), [7, 5]);
        }
        assert!(decode(&ctx, b"not an image").is_none());
        assert!(decode(&ctx, b"\x89PNG\r\n\x1a\n").is_none());
    }
}
