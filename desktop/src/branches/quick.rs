//! Quick access to refs, with the same checkout path as a double-click.
use super::*;

pub(crate) fn item(ui: &mut Ui, name: &str, label: &str, selected: bool) -> Response {
    item_with_image(ui, name, label, selected, None)
}

fn item_with_image(
    ui: &mut Ui,
    name: &str,
    label: &str,
    selected: bool,
    image: Option<TextureId>,
) -> Response {
    let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    if hit.hovered() || hit.has_focus() {
        ui.painter()
            .rect_filled(r, 5, Color32::from_rgb(49, 68, 88));
    }
    let ink = if selected { TEAL } else { TEXT };
    let center = r.left_center() + vec2(19., 0.);
    if let Some(texture) = image {
        ui.painter().image(
            texture,
            Rect::from_center_size(center, Vec2::splat(18.)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
    } else {
        crate::icons::paint(ui, name, center, 18., ink);
    }
    text(
        ui.painter(),
        r.left() + 37.,
        r.center().y,
        r.width() - if selected { 65. } else { 42. },
        label,
        FontId::proportional(14.),
        ink,
    );
    if selected {
        checkmark(ui.painter(), r.right_center() - vec2(14., 0.));
    }
    hit.on_hover_cursor(CursorIcon::PointingHand)
}

impl Branches {
    pub fn shared_ref_item(
        &mut self,
        ui: &mut Ui,
        repo: &Arc<Repository>,
        r: &Ref,
        owner: Option<TextureId>,
        origin: Id,
    ) {
        let icon = match r.kind {
            RefKind::Remote => "Remote",
            RefKind::Tag => "History",
            RefKind::Local => "Local",
        };
        let checked = repo.branch.as_ref() == Some(&r.name);
        let hit = item_with_image(ui, icon, r.short(), checked, owner).on_hover_text(&r.name);
        if self.ref_actions(repo, r, &hit, origin) {
            ui.close();
        } else if hit.clicked() {
            if !checked {
                self.activate(r.clone(), origin);
            }
            ui.close();
        }
    }

    pub fn checkout_menu(&mut self, hit: &Response, repo: &Arc<Repository>) {
        Popup::menu(hit)
            .width(268.)
            .frame(visuals::menu_frame().inner_margin(6))
            .show(|ui| {
                ui.set_width(256.);
                ui.spacing_mut().item_spacing.y = 1.;
                ui.label(
                    RichText::new("   Checkout a branch")
                        .font(bold(12.))
                        .color(MUTED),
                );
                let count = repo.refs.partition_point(|r| r.kind == RefKind::Local);
                let search = hit.id.with(("filter", &repo.root));
                let mut query = ui
                    .data(|d| d.get_temp::<String>(search))
                    .unwrap_or_default();
                if hit.clicked() || count <= 8 {
                    query.clear();
                }
                if count > 8 {
                    let field = ui.add(
                        TextEdit::singleline(&mut query)
                            .hint_text("Filter branches…")
                            .desired_width(f32::INFINITY),
                    );
                    if hit.clicked() {
                        field.request_focus();
                    }
                    ui.data_mut(|d| d.insert_temp(search, query.clone()));
                }
                let needle = query.to_lowercase();
                let matches = if needle.is_empty() {
                    None
                } else {
                    Some(
                        repo.refs[..count]
                            .iter()
                            .filter(|r| r.short().to_lowercase().contains(&needle))
                            .collect::<Vec<_>>(),
                    )
                };
                let n = matches.as_ref().map_or(count, Vec::len);
                if n == 0 {
                    ui.colored_label(MUTED, "   No matching branches");
                }
                ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() - 245.).clamp(125., 350.))
                    .show_rows(ui, 34., n, |ui, range| {
                        for i in range {
                            let r = matches
                                .as_ref()
                                .map_or_else(|| &repo.refs[i], |refs| refs[i]);
                            let checked = repo.branch.as_ref() == Some(&r.name);
                            if item(ui, "Local", r.short(), checked)
                                .on_hover_text(&r.name)
                                .clicked()
                            {
                                if !checked {
                                    self.activate(r.clone(), hit.id);
                                }
                                ui.close();
                            }
                        }
                    });
                ui.separator();
                if let Some(id) = &repo.head
                    && item(ui, "Plus", "Create branch here…", false).clicked()
                {
                    self.create_here(ui.ctx(), id, hit.id);
                    ui.close();
                }
                if count > 0 && item(ui, "History", "Branch actions…", false).clicked() {
                    self.picker(ui.ctx(), repo, None, Some(hit.id));
                    ui.close();
                }
            });
    }
}
