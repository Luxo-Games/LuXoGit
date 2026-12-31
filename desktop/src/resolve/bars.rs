//! Fixed editor controls and context from the active Git operation.
use super::*;
use crate::{icons, workspace::pane};
use std::path::Path;

pub(super) const CURRENT: Color32 = Color32::from_rgb(107, 223, 166);
pub(super) const INCOMING: Color32 = Color32::from_rgb(117, 197, 255);
const BORDER: Color32 = Color32::from_rgb(60, 70, 83);
const PRIMARY: Color32 = Color32::from_rgb(87, 211, 182);
const DARK: Color32 = Color32::from_rgb(17, 45, 43);

#[derive(Default)]
pub(super) struct Files {
    conflicts: Vec<PathBuf>,
    pending: Vec<PathBuf>,
    staged: Vec<PathBuf>,
    automatic: Vec<PathBuf>,
    hashes: [Option<String>; 2],
    pub(super) saved: bool,
}

impl Files {
    // Supporting information only. A failure to load the rail must not
    // prevent the user from reviewing an otherwise valid Git resolution.
    pub(super) fn read(repo: &Repository, path: &Path) -> Self {
        let mut files = Self::default();
        files.hashes[0] = repo.head.clone();
        let Ok(status) = repo.working_changes() else {
            return files;
        };
        files.hashes[1] = status
            .merge_parents
            .get(1)
            .cloned()
            .or_else(|| status.transplant_source.clone());
        let resolutions = repo.reviewed_resolutions(&status).unwrap_or_default();
        let saved = &resolutions.saved;
        files.saved =
            saved.iter().any(|f| f == path) && repo.resolution_saved(path).unwrap_or(false);
        for f in status.reviews(saved) {
            if f.path == path {
                continue;
            }
            if resolutions.pending.contains(&f.path) {
                files.pending.push(f.path.clone())
            } else if f.unmerged {
                files.conflicts.push(f.path.clone())
            } else if f.staged.is_some() {
                if status.merge_parents.len() == 2 && !saved.contains(&f.path) {
                    files.automatic.push(f.path.clone())
                } else {
                    files.staged.push(f.path.clone())
                }
            }
        }
        files
    }
}

fn section(ui: &mut Ui, title: &str, paths: &[PathBuf], selected: bool) {
    if paths.is_empty() {
        return;
    }
    ui.add_space(28.);
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), 27.));
    text(
        ui.painter(),
        r.left() + 10.,
        r.center().y,
        r.width() - 20.,
        title,
        FontId::proportional(13.),
        MUTED,
    );
    for path in paths {
        let (r, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 39.), Sense::hover());
        if !ui.is_rect_visible(r) {
            continue;
        }
        let p = ui.painter();
        if selected {
            p.rect_filled(r, 4, SELECTED);
        }
        let icon = r.left_center() + vec2(17., 0.);
        if selected || title == "Conflicts" {
            icons::paint(ui, "Changes", icon, 17., AMBER);
        } else {
            checkmark(p, icon);
        }
        text(
            p,
            r.left() + 34.,
            r.center().y,
            r.width() - 40.,
            &path.to_string_lossy(),
            FontId::proportional(13.),
            if selected { INK } else { TEXT },
        );
        hit.on_hover_text(path.display().to_string());
    }
}

pub(super) fn rail(ui: &mut Ui, area: Rect, doc: &Document, path: &Path) -> Rect {
    if area.width() < 1180. {
        return area;
    }
    let width = (area.width() * 0.16).round().clamp(196., 248.);
    let (left, right) = area.split_left_right_at_x(area.left() + width);
    ui.painter().rect_filled(left, 0, RAIL);
    ui.painter()
        .vline(left.right() - 0.5, left.y_range(), (1., LINE));
    let mut rail = pane(ui, left.shrink2(vec2(9., 0.)), "file rail");
    ScrollArea::vertical()
        .auto_shrink(false)
        .show(&mut rail, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let (_, title) = ui.allocate_space(vec2(ui.available_width(), 52.));
            text(
                ui.painter(),
                title.left() + 10.,
                title.center().y,
                title.width() - 20.,
                &format!("{} files", doc.input.operation),
                bold(15.),
                INK,
            );
            section(
                ui,
                if doc.saved() { "Saved" } else { "Draft" },
                &[path.to_owned()],
                true,
            );
            section(ui, "Conflicts", &doc.files.conflicts, false);
            section(ui, "Awaiting staging", &doc.files.pending, false);
            section(ui, "Auto-merged", &doc.files.automatic, false);
            section(ui, "Staged", &doc.files.staged, false);
        });
    right
}

pub(super) fn control(ui: &Ui, rect: Rect, label: &str, enabled: bool, accent: bool) -> Response {
    let response = ui.interact(
        rect,
        ui.id().with(label),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    let hot = enabled && (response.has_focus() || response.hovered());
    let p = ui.painter();
    let primary = label == "Save result";
    let (ink, bg, edge) = if primary {
        if enabled {
            (
                DARK,
                if hot {
                    Color32::from_rgb(117, 232, 204)
                } else {
                    PRIMARY
                },
                Color32::TRANSPARENT,
            )
        } else {
            (MUTED, Color32::from_rgb(43, 60, 64), Color32::TRANSPARENT)
        }
    } else {
        (
            if !enabled {
                Color32::from_rgb(117, 129, 145)
            } else if accent {
                TEAL
            } else {
                TEXT
            },
            if hot {
                SELECTED
            } else if label == "Base" && accent {
                Color32::from_rgb(32, 52, 49)
            } else {
                Color32::TRANSPARENT
            },
            if hot {
                TEAL
            } else if accent {
                Color32::from_rgb(64, 102, 83)
            } else {
                BORDER
            },
        )
    };
    p.rect_filled(rect, 5, bg);
    p.rect_stroke(rect, 5, (1., edge), StrokeKind::Inside);
    let font = if primary {
        bold(13.)
    } else {
        FontId::proportional(if rect.height() > 31. { 13. } else { 12. })
    };
    let mut center = rect.center();
    if matches!(label, "Undo" | "Redo") && rect.width() > 64. {
        let c = rect.left_center() + vec2(17., 0.);
        let sign = if label == "Undo" { 1. } else { -1. };
        let at = |x: f32, y: f32| c + vec2(sign * x, y);
        let mut points = vec![at(-2., -6.), at(-5., -3.), at(-2., 0.)];
        p.add(Shape::line(points, (1.4, ink)));
        points = vec![at(-5., -3.)];
        for i in 0..=12 {
            let angle = std::f32::consts::PI * (i as f32 / 12. - 0.5);
            points.push(at(1. + 4. * angle.cos(), 1. + 4. * angle.sin()));
        }
        points.push(at(-4., 5.));
        p.add(Shape::line(points, (1.4, ink)));
        center.x += 10.;
    }
    p.text(center, Align2::CENTER_CENTER, label, font, ink);
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

fn edge(r: Rect, w: f32, h: f32) -> Rect {
    Rect::from_center_size(r.right_center() - vec2(w / 2., 0.), vec2(w, h))
}

fn navigation(ui: &Ui, mut r: Rect, doc: &mut Document) -> f32 {
    let blocks = &doc.comparison.blocks;
    if blocks.len() < 2 {
        return r.right();
    }
    let tight = r.width() < 640.;
    r.max.x -= 8.;
    let next = edge(r, if tight { 30. } else { 51. }, 29.);
    let count = format!("{0} / {0}", blocks.len());
    let font = FontId::proportional(12.);
    let width = ui
        .painter()
        .layout_no_wrap(count, font.clone(), TEXT)
        .size()
        .x
        .max(33.)
        + 16.;
    r.max.x = next.left() - width;
    let prev = edge(r, if tight { 30. } else { 71. }, 29.);
    let previous = control(ui, prev, if tight { "‹" } else { "Previous" }, true, false)
        .on_hover_text("Previous change in this file · Shift+F7")
        .clicked();
    let forward = control(ui, next, if tight { "›" } else { "Next" }, true, false)
        .on_hover_text("Next change in this file · F7")
        .clicked();
    if ui.is_enabled() && !Popup::is_any_open(ui.ctx()) {
        if previous || ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F7)) {
            doc.sources.jump(blocks, false);
        } else if forward || ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F7)) {
            doc.sources.jump(blocks, true);
        }
    }
    let counter = Rect::from_min_max(prev.right_top(), next.left_bottom());
    ui.painter().text(
        counter.center(),
        Align2::CENTER_CENTER,
        format!("{} / {}", doc.sources.block + 1, blocks.len()),
        font,
        TEXT,
    );
    ui.interact(counter, ui.id().with("source changes"), Sense::hover())
        .on_hover_text("Position among the changes in this file");
    prev.left()
}

pub(super) fn header(ui: &Ui, r: Rect, path: &Path, doc: &mut Document, base: &mut bool) {
    let p = ui.painter();
    p.rect_filled(r, 0, Color32::from_rgb(25, 29, 37));
    p.hline(r.x_range(), r.bottom() - 0.5, (1., LINE));
    let tight = r.width() < 640.;
    let inner = r.shrink2(vec2(if tight { 10. } else { 17. }, 0.));
    let button = edge(inner, 54., 29.);
    if control(ui, button, "Base", true, *base)
        .on_hover_text("Show or hide the common ancestor")
        .clicked()
    {
        *base = !*base;
    }
    let mut left = inner.left();
    let cy = r.center().y;
    if !tight {
        icons::paint(ui, "Changes", pos2(left + 8., cy), 18., MUTED);
        left += 25.;
    }
    let status = match doc.input.progress {
        Some((step, total)) => format!("Rebase · {step} of {total}"),
        None => format!("{} in progress", doc.input.operation),
    };
    let galley = p.layout_no_wrap(status.clone(), FontId::proportional(12.), AMBER);
    let right = navigation(ui, inner.split_left_right_at_x(button.left()).0, doc);
    let room = (right - left - 14.).max(0.);
    let width = if tight {
        room
    } else {
        (room - galley.size().x - 25.).max(40.)
    };
    let font = bold(if tight { 13. } else { 15. });
    let path = path.to_string_lossy();
    text(p, left, cy, width, &path, font.clone(), INK);
    if !tight {
        let next = left
            + p.layout_no_wrap(path.to_string(), font, INK)
                .size()
                .x
                .min(width)
            + 16.;
        p.circle_filled(pos2(next, cy), 3., AMBER);
        p.galley(pos2(next + 10., cy - galley.size().y * 0.5), galley, AMBER);
    }
    ui.interact(
        inner.split_left_right_at_x(right - 4.).0,
        ui.id().with("path"),
        Sense::hover(),
    )
    .on_hover_text(format!("{path}\n{status}"));
}

pub(super) fn captions(operation: &str) -> [&'static str; 2] {
    match operation {
        "Cherry-pick" => ["Destination", "Cherry-pick"],
        "Rebase" => ["Rebased so far", "Replaying"],
        "Stash" => ["Current files", "Stashed changes"],
        _ => ["Current", "Incoming"],
    }
}

pub(super) fn sides(ui: &Ui, r: Rect, doc: &Document) {
    let p = ui.painter();
    p.rect_filled(r, 0, TOOLBAR);
    p.hline(r.x_range(), r.bottom() - 0.5, (1., LINE));
    let (a, b) = r.split_left_right_at_x(r.center().x);
    p.vline(a.right(), r.y_range(), (1., BORDER));
    let input = &doc.input;
    let captions = captions(input.operation);
    for (i, (rect, color, name, empty)) in [
        (a, CURRENT, &input.current_name, input.current.is_empty()),
        (b, INCOMING, &input.incoming_name, input.incoming.is_empty()),
    ]
    .into_iter()
    .enumerate()
    {
        let caption = captions[i];
        let name = if input.progress.is_some() {
            name.rsplit(" · ").next().unwrap_or(name)
        } else {
            name.strip_prefix("Cherry-pick ").unwrap_or(name)
        };
        let tight = rect.width() < 316.;
        let mut x = rect.left() + if rect.width() < 398. { 10. } else { 17. };
        let cy = rect.center().y;
        let y = if tight { cy + 8. } else { cy };
        let title = p.text(
            pos2(x, if tight { cy - 9. } else { cy }),
            Align2::LEFT_CENTER,
            caption,
            FontId::proportional(12.),
            MUTED,
        );
        if !tight {
            x = title.right() + 10.;
        }
        icons::paint(ui, "Branch", pos2(x + 8., y), 16., color);
        x += 22.;
        let mut right = rect.right() - 12.;
        if empty {
            right = p
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    "Empty file",
                    FontId::proportional(12.),
                    MUTED,
                )
                .left()
                - 10.;
        } else if !tight
            && input.progress.is_none()
            && let Some(id) = &doc.files.hashes[i]
            && !id.starts_with(name)
        {
            right = p
                .text(
                    pos2(right, y),
                    Align2::RIGHT_CENTER,
                    id.get(..7).unwrap_or(id),
                    FontId::monospace(12.),
                    MUTED,
                )
                .left()
                - 10.;
        }
        text(p, x, y, right - x, name, bold(13.), color);
        ui.interact(rect, ui.id().with(("source", i)), Sense::hover())
            .on_hover_text(format!("{caption} · {name}"));
    }
}

pub(super) fn actions(ui: &mut Ui, r: Rect, doc: &mut Document, selected: usize) {
    let tight = r.width() < 640.;
    let p = ui.painter().clone();
    p.rect_filled(r, 0, TOOLBAR);
    p.hline(r.x_range(), r.top() + 0.5, (1., BORDER));
    p.hline(r.x_range(), r.bottom() - 0.5, (1., LINE));
    let mut right = r.shrink2(vec2(if tight { 8. } else { 17. }, 0.));
    let (mut undo, mut redo) = if ui.is_enabled() {
        ui.input_mut(history_keys)
    } else {
        (false, false)
    };
    let mut combine = false;
    for (title, action, enabled) in [
        ("Redo", &mut redo, !doc.redo.is_empty()),
        ("Undo", &mut undo, !doc.undo.is_empty()),
    ] {
        let button = edge(right, if tight { 46. } else { 74. }, 29.);
        let shortcut = match title {
            "Redo" if ui.ctx().os().is_mac() => {
                key_hint(ui.ctx(), Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            }
            "Redo" => key_hint(ui.ctx(), Modifiers::COMMAND, Key::Y),
            _ => key_hint(ui.ctx(), Modifiers::COMMAND, Key::Z),
        };
        *action |= control(ui, button, title, enabled, false)
            .on_hover_text(format!("{title} · {shortcut}"))
            .clicked();
        right.max.x = button.left() - 6.;
    }
    if let Some(toolbar) = &doc.toolbar {
        let button = edge(right, if tight { 94. } else { 108. }, 29.);
        let enabled = toolbar.eligible(&doc.draft);
        combine = control(ui, button, "Combine items", enabled, true)
            .on_hover_text(if enabled {
                "Keep the shared toolbar items once, then append additions from each side."
            } else {
                "Keep your custom items line or select an original toolbar line first."
            })
            .clicked();
        right.max.x = button.left() - 10.;
    }
    if doc.input.base.is_none() {
        for (label, side) in [
            ("Use incoming", ConflictChoice::Incoming),
            ("Use current", ConflictChoice::Current),
        ] {
            let rect = edge(right, if tight { 91. } else { 108. }, 29.);
            if control(ui,rect,label,true,doc.draft.chosen == Some(side))
                .on_hover_text("Both branches added this file. Replace the draft with this version. Undo restores your edits.")
                .clicked() {
                doc.choose_addition(side);
            }
            right.max.x = rect.left() - 6.;
        }
    }
    let cy = r.center().y;
    text(
        &p,
        right.left(),
        cy,
        right.width(),
        if doc.input.base.is_none() {
            "Both added"
        } else {
            "Merged file"
        },
        bold(if tight { 13. } else { 15. }),
        INK,
    );
    if right.width() > 172. {
        p.text(
            right.left_center() + vec2(99., 0.),
            Align2::LEFT_CENTER,
            "Editable",
            FontId::proportional(12.),
            TEAL,
        );
    }
    if right.width() > 288. {
        p.text(
            right.left_center() + vec2(160., 0.),
            Align2::LEFT_CENTER,
            format!(
                "{selected} line{} selected",
                if selected == 1 { "" } else { "s" }
            ),
            FontId::proportional(12.),
            MUTED,
        );
    }
    if undo || redo {
        doc.history(redo);
    } else if combine
        && let Some(toolbar) = &doc.toolbar
        && let Some(merged) = toolbar.combine(&doc.draft)
    {
        let previous = std::mem::replace(&mut doc.draft, merged);
        doc.remember(previous);
    }
}

pub(super) fn footer(ui: &mut Ui, r: Rect, doc: &Document, notice: Option<&str>) -> Command {
    let p = ui.painter().clone();
    p.rect_filled(r, 0, TOOLBAR);
    p.hline(r.x_range(), r.top() + 0.5, (1., LINE));
    let inner = r.shrink2(vec2(12., 0.));
    let back = Rect::from_center_size(inner.left_center() + vec2(62., 0.), vec2(124., 34.));
    let close = control(ui, back, "Back to Changes", true, false)
        .on_hover_text("Back to Changes · Esc")
        .clicked();
    let save = edge(inner, 106., 34.);
    let blocker = doc.blocker();
    let enabled = blocker.is_none();
    let mut submit = control(ui, save, "Save result", enabled, false)
        .on_hover_text(
            blocker.unwrap_or("Write the working copy. Review and stage separately in Changes."),
        )
        .clicked();
    let mut command = Command::None;
    let options = [
        ("Reload from disk", 122., Command::Reload),
        ("Export draft", 96., Command::Export),
        ("Copy draft", 86., Command::Copy),
    ];
    let mut right = save.left() - 10.;
    if r.width() >= 700. {
        for (caption, width, action) in options {
            let rect =
                Rect::from_center_size(pos2(right - width / 2., r.center().y), vec2(width, 34.));
            if control(ui, rect, caption, true, false).clicked() {
                command = action;
            }
            right = rect.left() - 7.;
        }
    } else {
        let button = Rect::from_center_size(pos2(right - 33., r.center().y), vec2(66., 34.));
        let menu = control(ui, button, "Draft ▾", true, false);
        Popup::menu(&menu).align(RectAlign::TOP_END).show(|ui| {
            for (caption, _, action) in options.into_iter().rev() {
                if ui.button(caption).clicked() {
                    command = action;
                    ui.close();
                }
            }
        });
        right = button.left() - 8.;
    }
    let cy = r.center().y;
    let status = blocker.or(notice).unwrap_or(if doc.saved() {
        "Saved result"
    } else {
        "Unsaved draft"
    });
    let space = Rect::from_min_max(
        pos2(back.right() + 12., r.top()),
        pos2(right.max(back.right() + 12.), r.bottom()),
    );
    text(
        &p,
        space.left(),
        cy,
        space.width(),
        status,
        FontId::proportional(12.),
        if enabled { MUTED } else { AMBER },
    );
    ui.interact(space, ui.id().with("status"), Sense::hover())
        .on_hover_text(status);
    submit |= ui.is_enabled() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
    if close {
        Command::Back
    } else if enabled && submit {
        Command::Save
    } else {
        command
    }
}
