//! Decode only for display. Selection, export and save always read the
//! pinned Git blob, even if a preview fails or is still loading.
use super::*;
use crate::inspector::images;

type Preview = std::result::Result<TextureHandle, &'static str>;

pub(super) struct Comparison {
    job: Option<Job<[Preview; 2]>>,
    sides: [Preview; 2],
    zoom: Option<f32>,
    scale: f32,
    height: f32,
}

impl Comparison {
    pub fn start(ctx: &Context, input: Arc<FileConflict>) -> Self {
        let textures = ctx.clone();
        let job = Job::spawn(ctx, move || {
            Ok(
                [ConflictChoice::Current, ConflictChoice::Incoming].map(|side| {
                    input.version(side).ok_or("file deleted")?;
                    let bytes = input.preview_bytes(side).map_err(|error| {
                        if error.kind() == std::io::ErrorKind::FileTooLarge {
                            "encoded image exceeds 32 MiB"
                        } else {
                            "could not read Git version"
                        }
                    })?;
                    images::preview(&textures, &bytes)
                }),
            )
        });
        Self {
            job: Some(job),
            sides: [Err("loading"), Err("loading")],
            zoom: None,
            scale: 1.,
            height: 0.,
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, height: f32) {
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            self.sides = result.unwrap_or([Err("decoder stopped"), Err("decoder stopped")]);
        }
        // The two cards keep the same viewport and scale, even when one
        // version is absent. Leave the choice buttons visible on short screens.
        self.height = (height - 310.).clamp(48., 400.);
        let width = if ui.available_width() >= 500. {
            (ui.available_width() - ui.spacing().item_spacing.x) * 0.5
        } else {
            ui.available_width()
        };
        let fit = self.sides.iter().flatten().fold(1_f32, |scale, texture| {
            let size = texture.size_vec2();
            scale
                .min((width - 32.).max(1.) / size.x)
                .min(self.height / size.y)
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(MUTED, "Image zoom");
            ui.add_enabled_ui(self.sides.iter().any(Preview::is_ok), |ui| {
                images::zoom_controls(ui, &mut self.zoom, fit);
            });
        });
        self.scale = self.zoom.unwrap_or(fit);
    }

    pub fn side(&self, ui: &mut Ui, index: usize, caption: &str) {
        let texture = match &self.sides[index] {
            Ok(texture) => texture,
            Err(reason) => {
                let message = if self.job.is_some() {
                    format!("Loading {caption} preview…")
                } else {
                    format!("{caption} preview unavailable · {reason}")
                };
                ui.add_sized(
                    [ui.available_width(), self.height + 21.],
                    Label::new(RichText::new(message).color(MUTED)).wrap(),
                );
                return;
            }
        };
        let [w, h] = texture.size();
        ui.label(RichText::new(format!("{w} × {h} px")).size(12.).color(INK));
        let (area, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), self.height), Sense::hover());
        ui.painter().rect_filled(area, 4., TOOLBAR);
        let mut view = pane(ui, area, "conflict image");
        ScrollArea::both()
            .id_salt(texture.id())
            .min_scrolled_height(0.)
            .auto_shrink(false)
            .show(&mut view, |ui| {
                let size = texture.size_vec2() * self.scale;
                let (bounds, _) = ui.allocate_exact_size(area.size().max(size), Sense::hover());
                ui.painter().image(
                    texture.id(),
                    Rect::from_center_size(bounds.center(), size),
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_preview_textures_are_drawn_at_the_same_scale() {
        let ctx = Context::default();
        let sides = [(32, Color32::RED), (48, Color32::BLUE)].map(|(width, color)| {
            Ok(ctx.load_texture(
                "conflict test",
                ColorImage::filled([width, 24], color),
                TextureOptions::LINEAR,
            ))
        });
        let mut comparison = Comparison {
            sides,
            job: None,
            zoom: Some(1.25),
            scale: 1.,
            height: 0.,
        };
        let output = ctx.run(RawInput::default(), |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                comparison.controls(ui, 520.);
                ui.columns(2, |cols| {
                    comparison.side(&mut cols[0], 0, "Current");
                    comparison.side(&mut cols[1], 1, "Incoming");
                });
            });
        });
        for texture in comparison.sides.iter().flatten() {
            let bounds = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Mesh(mesh) if mesh.texture_id == texture.id() => {
                        Some(mesh.calc_bounds())
                    }
                    _ => None,
                })
                .expect("preview painted");
            assert_eq!(bounds.size(), texture.size_vec2() * 1.25);
        }
    }
}
