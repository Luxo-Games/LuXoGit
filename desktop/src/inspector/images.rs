//! Decode PNG/JPEG bytes on the patch worker. Limit compressed
//! input in core, then bound dimensions, allocation and texture upload here.
use super::*;
use ::image::{ImageError, ImageFormat, ImageReader, Limits};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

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

pub(crate) struct Images {
    textures: [Option<TextureHandle>; 2],
    names: [&'static str; 2],
    notices: [Option<&'static str>; 2],
}

impl Images {
    pub(crate) fn working(ctx: &Context, diff: &luxogit_core::WorkingDiff) -> Option<Self> {
        let sides = diff.image_sides()?;
        let names = match diff.side {
            luxogit_core::ChangeSide::Staged => ["HEAD", "Index"],
            luxogit_core::ChangeSide::Unstaged => ["Index", "Working copy"],
        };
        let mut result = Self {
            textures: [None, None],
            names,
            notices: [None, None],
        };
        for (i, side) in sides.into_iter().enumerate() {
            match side.map(|bytes| preview(ctx, bytes)) {
                Some(Ok(texture)) => result.textures[i] = Some(texture),
                Some(Err(message)) => result.notices[i] = Some(message),
                None => result.notices[i] = Some("absent"),
            }
        }
        Some(result)
    }

    pub(super) fn load(
        ctx: &Context,
        repo: &Repository,
        range: &Diff,
        change: &Change,
        cancel: &AtomicBool,
    ) -> Option<Self> {
        if !luxogit_core::FileConflict::image_path(&change.path) {
            return None;
        }
        let mut sides = [None, None];
        for (slot, blob) in sides
            .iter_mut()
            .zip(range.binary_sides_cancellable(repo, change, cancel))
        {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(result) = blob {
                *slot = Some(decode(ctx, &result.ok()?)?);
            }
        }
        sides.iter().any(Option::is_some).then_some(Self {
            textures: sides,
            names: ["Before", "After"],
            notices: [None, None],
        })
    }

    pub(crate) fn show(&self, ui: &mut Ui, id: Id, zoom: &mut Option<f32>) {
        let available = ui.available_size();
        let columns =
            self.textures.iter().flatten().count() + self.notices.iter().flatten().count();
        let width = ((available.x - 12.) / columns as f32).max(1.);
        let height = (available.y - 56.).max(1.);
        let fit = self
            .textures
            .iter()
            .flatten()
            .fold(1_f32, |scale, texture| {
                let size = texture.size_vec2();
                scale.min(width / size.x).min(height / size.y)
            });
        ui.horizontal(|ui| {
            ui.add_space(5.);
            if self.textures.iter().any(Option::is_some) {
                zoom_controls(ui, zoom, fit);
            } else {
                ui.colored_label(MUTED, "Preview unavailable · use the whole-file action.");
            }
        });
        let scale = zoom.unwrap_or(fit);
        ui.columns(columns, |panes| {
            let mut panes = panes.iter_mut();
            for (i, name) in self.names.into_iter().enumerate() {
                if let Some(reason) = self.notices[i] {
                    let color = if reason == "absent" { MUTED } else { AMBER };
                    panes.next().unwrap().add(
                        Label::new(RichText::new(format!("{name} · {reason}")).color(color)).wrap(),
                    );
                    continue;
                }
                let image = &self.textures[i];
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
