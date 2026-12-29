//! The graph holds only subjects. Start a bounded message read after the
//! selected file list loads, so a quick pass through history stays cheap.
use super::*;

impl Inspector {
    pub(super) fn poll_description(&mut self, ctx: &Context) {
        if self.description.is_none() && matches!(self.view.files, Read::Ready(_)) {
            let repo = self.view.repo.clone();
            let id = self.commit.id.clone();
            self.description = Some(Read::Loading(
                self.view.reads.message.submit(ctx, move |cancel| {
                    repo.commit_description_cancellable(&id, cancel)
                }),
            ));
        }
        if let Some(Read::Loading(job)) = &self.description
            && let Some(data) = job.poll()
        {
            self.description = Some(Read::Ready(data));
        }
    }

    pub(super) fn description_row(&self, ui: &mut Ui, mut row: Rect) -> f32 {
        let Some(Read::Ready(result)) = &self.description else {
            return 0.;
        };
        row.set_height(23.);
        let body = match result {
            Ok(body) if body.is_empty() => return 0.,
            Ok(body) => body,
            Err(error) => {
                ui.put(
                    row,
                    Label::new(RichText::new("Message unavailable").color(AMBER)),
                )
                .on_hover_text(error.to_string());
                return row.height();
            }
        };
        let hit = ui.interact(
            row,
            ui.id().with(("message", &self.commit.id)),
            Sense::click(),
        );
        hit.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, "Read commit description")
        });
        let hot = hit.hovered() || hit.has_focus();
        if hot {
            ui.painter().rect_filled(row, 4, LINE);
        }
        let first = body.lines().next().unwrap_or_default();
        let preview: String = first.chars().take(180).collect();
        text(
            ui.painter(),
            row.left(),
            row.center().y,
            row.width() - 21.,
            &preview,
            FontId::proportional(13.),
            if hot { INK } else { TEXT },
        );
        icons::paint(ui, "Down", row.right_center() - vec2(9., 0.), 13., TEAL);
        let hit = hit
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Read full commit message");
        let screen = ui.ctx().content_rect().size();
        let width = (screen.x - 56.).clamp(170., 500.);
        Popup::menu(&hit)
            .width(width)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Commit message").font(bold(14.)).color(INK));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Copy description").clicked() {
                            ui.ctx().copy_text(body.clone());
                            ui.close();
                        }
                    });
                });
                ui.separator();
                ScrollArea::vertical()
                    .max_height((screen.y * 0.45).clamp(60., 420.))
                    .show(ui, |ui| {
                        ui.add(
                            Label::new(
                                RichText::new(&self.commit.subject)
                                    .font(bold(15.))
                                    .color(INK),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        ui.add_space(6.);
                        ui.add(Label::new(body).wrap().selectable(true));
                    });
            });
        row.height()
    }
}
