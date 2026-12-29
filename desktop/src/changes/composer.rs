use super::*;
use crate::icons;

const FORM: Color32 = Color32::from_rgb(21, 25, 32);
const BORDER: Color32 = Color32::from_rgb(60, 70, 83);
const PRIMARY: Color32 = Color32::from_rgb(87, 211, 182);
const DARK: Color32 = Color32::from_rgb(17, 45, 43);

fn ordinary(status: &WorkingChanges) -> bool {
    status.merge_parents.is_empty() && status.transplant.is_none()
}

fn label(session: &Session, status: &WorkingChanges) -> String {
    if ordinary(status) {
        return session.sync.commit_label();
    }
    match status.transplant {
        Some(luxogit_core::Transplant::Squash) => "Create squash commit",
        Some(luxogit_core::Transplant::CherryPick(_)) => "Continue cherry-pick",
        Some(luxogit_core::Transplant::Revert(_)) => "Continue revert",
        None => "Finish merge",
    }
    .into()
}

fn submit_title(
    ui: &Ui,
    session: &Session,
    status: &WorkingChanges,
    width: f32,
    enabled: bool,
) -> Arc<Galley> {
    let title = label(session, status);
    let color = if enabled {
        DARK
    } else {
        Color32::from_rgb(170, 184, 191)
    };
    let mut job = text::LayoutJob {
        halign: Align::Center,
        ..Default::default()
    };
    job.wrap.max_width = (width - if ordinary(status) { 59. } else { 20. }).max(60.);
    let (main, detail) = title.split_once(" · ").unwrap_or((&title, ""));
    job.append(main, 0., TextFormat::simple(bold(13.), color));
    if !detail.is_empty() {
        let detail = detail.replacen(" · ", "\n", 1);
        job.append(
            &format!("\n{detail}"),
            0.,
            TextFormat::simple(bold(12.), color),
        );
    }
    ui.painter().layout_job(job)
}

pub(super) fn height(ui: &Ui, session: &Session, status: &WorkingChanges) -> f32 {
    if session.changes.replay.is_some() {
        return 162.;
    }
    let label = submit_title(ui, session, status, ui.available_width() - 28., true);
    206. + (label.size().y + 16.).max(37.)
}

fn menu_choice(ui: &mut Ui, title: &str, detail: &str, selected: bool, enabled: bool) -> bool {
    let w = ui.available_width();
    let ink = if !enabled {
        MUTED
    } else if selected {
        Color32::from_rgb(129, 234, 210)
    } else {
        TEXT
    };
    let small = ui.painter().layout(
        detail.into(),
        FontId::proportional(12.),
        MUTED,
        (w - 42.).max(64.),
    );
    let (r, hit) = ui.allocate_exact_size(
        vec2(w, 38. + small.size().y),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    hit.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, enabled, format!("{title}\n{detail}"))
    });
    let p = ui.painter();
    if enabled && (hit.has_focus() || hit.hovered()) {
        p.rect_filled(r, 5, Color32::from_rgb(49, 68, 88));
    } else if selected {
        p.rect_filled(r, 5, Color32::from_rgb(35, 62, 61));
    }
    p.text(
        r.min + vec2(10., 8.),
        Align2::LEFT_TOP,
        title,
        bold(13.),
        ink,
    );
    p.galley(r.min + vec2(10., 27.), small, MUTED);
    if selected {
        checkmark(p, r.right_center() - vec2(16., 0.));
    }
    enabled && hit.clicked()
}

fn submit(
    ui: &mut Ui,
    session: &mut Session,
    status: &WorkingChanges,
    reason: Option<&str>,
    galley: Arc<Galley>,
) -> bool {
    let r = ui.max_rect();
    let enabled = reason.is_none();
    let split = ordinary(status);
    let (main, arrow) = r.split_left_right_at_x(if split { r.right() - 39. } else { r.right() });
    let hit = ui.interact(
        main,
        ui.id().with("submit"),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label(session, status)));
    let fill = if !enabled {
        Color32::from_rgb(43, 60, 64)
    } else if hit.hovered() || hit.has_focus() {
        Color32::from_rgb(117, 232, 204)
    } else {
        PRIMARY
    };
    let p = ui.painter();
    p.rect_filled(
        main,
        if split {
            CornerRadius {
                ne: 0,
                se: 0,
                ..CornerRadius::same(5)
            }
        } else {
            CornerRadius::same(5)
        },
        fill,
    );
    let pos = main.center() - galley.rect.center().to_vec2();
    p.galley(pos, galley, DARK);
    if hit.has_focus() {
        p.rect_stroke(main.shrink(2.), 4, (1., DARK), StrokeKind::Inside);
    }
    let clicked = hit.clicked() && enabled;
    if let Some(reason) = reason {
        hit.on_hover_text(reason);
    } else {
        let hit = hit.on_hover_cursor(CursorIcon::PointingHand);
        if split && !session.sync.is_commit_push() {
            hit.on_hover_text("Commit locally · Ctrl+Enter in the message");
        }
    }
    if !split {
        return clicked;
    }

    let menu = ui
        .interact(arrow, ui.id().with("choices"), Sense::click())
        .on_hover_text("Choose commit action");
    menu.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Choose commit action"));
    let popup = Popup::from_toggle_button_response(&menu)
        .align(RectAlign::TOP_END)
        .anchor(r)
        .gap(4.)
        .width(r.width())
        .frame(
            Frame::new()
                .fill(MENU)
                .stroke((1., BORDER))
                .corner_radius(8)
                .inner_margin(5)
                .shadow(ui.visuals().popup_shadow),
        );
    let open = popup.is_open();
    let hot = open || menu.hovered() || menu.has_focus();
    let color = if hot {
        Color32::from_rgb(117, 232, 204)
    } else if enabled {
        PRIMARY
    } else {
        Color32::from_rgb(51, 81, 79)
    };
    p.rect_filled(
        arrow,
        CornerRadius {
            nw: 0,
            sw: 0,
            ..CornerRadius::same(5)
        },
        color,
    );
    p.vline(arrow.left(), r.y_range(), (1., DARK.gamma_multiply(0.45)));
    let c = arrow.center();
    let dir = if open { -1. } else { 1. };
    let ink = if enabled || hot {
        DARK
    } else {
        Color32::from_rgb(131, 235, 212)
    };
    p.add(Shape::line(
        vec![
            c + vec2(-5., -2. * dir),
            c + vec2(0., 3. * dir),
            c + vec2(5., -2. * dir),
        ],
        (1.8, ink),
    ));
    popup.show(|ui| {
        ui.set_width((r.width() - 12.).max(150.));
        ui.spacing_mut().item_spacing.y = 0.;
        let branch = session
            .repo
            .branch
            .as_deref()
            .map_or("Detached HEAD", |s| s.trim_start_matches("refs/heads/"));
        let pushing = session.sync.is_commit_push();
        let disabled = session.sync.commit_disabled();
        let caption = session.sync.commit_option();
        let detail = disabled
            .as_deref()
            .or_else(|| caption.strip_prefix("Commit & Push · "))
            .unwrap_or("Choose a destination…");
        if menu_choice(
            ui,
            "Commit",
            &format!("Local only · {branch}"),
            !pushing,
            true,
        ) {
            session.sync.reset_commit();
            ui.close();
        }
        if menu_choice(ui, "Commit & Push", detail, pushing, disabled.is_none()) {
            session.sync.choose_commit_push();
            ui.close();
        }
    });
    clicked
}

fn fields(ui: &mut Ui, session: &mut Session, compact: bool, local: bool) -> bool {
    let mut submit = false;
    let mut area = ui.max_rect();
    let branch = session
        .repo
        .branch
        .as_deref()
        .map_or("Detached HEAD", |b| b.trim_start_matches("refs/heads/"));
    let p = ui.painter();
    let y = area.top() + 10.;
    p.text(
        pos2(area.left(), y),
        Align2::LEFT_CENTER,
        "Commit to",
        FontId::proportional(13.),
        MUTED,
    );
    icons::paint(ui, "Branch", pos2(area.left() + 76., y), 16., GREEN);
    text(
        p,
        area.left() + 92.,
        y,
        area.width() - 94.,
        branch,
        bold(13.),
        INK,
    );
    ui.interact(
        area.split_top_bottom_at_y(area.top() + 21.).0,
        ui.id().with("branch"),
        Sense::hover(),
    )
    .on_hover_text(branch);
    let gap = if compact { 5. } else { 8. };
    area.min.y += 22. + gap;
    let (summary, mut description) =
        area.split_top_bottom_at_y(area.top() + if compact { 31. } else { 37. });
    description.min.y += gap;
    let focus_description = session.changes.message.last_description;
    for (r, caption, value, multi) in [
        (
            summary,
            "Summary",
            &mut session.changes.message.summary,
            false,
        ),
        (
            description,
            "Description (optional)",
            &mut session.changes.message.description,
            true,
        ),
    ] {
        let id = ui.id().with((
            caption,
            &session.repo.root,
            &session.repo.branch,
            session.repo.branch.is_none().then_some(&session.repo.head),
            &session.changes.parents,
            &session.changes.source,
        ));
        let focused = ui.memory(|m| m.has_focus(id));
        if local && focused && ui.is_enabled() && !Popup::is_any_open(ui.ctx()) {
            submit |= ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Enter));
        }
        let edge = if focused { TEAL } else { BORDER };
        ui.painter().rect_filled(r, 5, FORM);
        ui.painter()
            .rect_stroke(r, 5, (1., edge), StrokeKind::Inside);
        let mut field = pane(ui, r.shrink2(vec2(1., 1.)), caption);
        let edit = if multi {
            TextEdit::multiline(value)
        } else {
            TextEdit::singleline(value)
        };
        let edit = edit
            .id(id)
            .margin(Margin::symmetric(
                10,
                if r.height() < 30. {
                    3
                } else if compact {
                    5
                } else {
                    8
                },
            ))
            .frame(false)
            .desired_width(f32::INFINITY)
            .desired_rows(1)
            .min_size(r.size() - Vec2::splat(2.))
            .text_color(INK)
            .font(FontId::proportional(13.))
            .hint_text(RichText::new(caption).size(13.).color(MUTED));
        let response = if multi {
            ScrollArea::vertical()
                .id_salt(id)
                .min_scrolled_height(0.)
                .auto_shrink(false)
                .show(&mut field, |ui| ui.add(edit))
                .inner
        } else {
            field.add(edit)
        };
        if response.changed() {
            session.changes.recovery.edited(ui.ctx());
            session.changes.message.edited = true;
            session.changes.message.last_description = multi;
        }
        if session.changes.message.refocus && response.enabled() && multi == focus_description {
            session.changes.message.refocus = false;
            response.request_focus();
            response.scroll_to_me(None);
        }
    }
    submit
}

pub(super) fn show(ui: &mut Ui, session: &mut Session, status: Arc<WorkingChanges>, hidden: usize) {
    let r = ui.max_rect();
    if session.changes.replay.is_some() {
        ScrollArea::vertical().show(ui, |ui| {
            Frame::new()
                .inner_margin(12)
                .show(ui, |ui| replay_controls(ui, session, status));
        });
        return;
    }
    let compact = r.height() < 222.;
    let inner = r.shrink2(if compact {
        vec2(10., 7.)
    } else {
        vec2(14., 12.)
    });
    let galley = submit_title(ui, session, &status, inner.width(), true);
    let h =
        (galley.size().y + if compact { 10. } else { 16. }).max(if compact { 32. } else { 37. });
    let (mut form, footer) = inner.split_top_bottom_at_y(inner.bottom() - h);
    let validation_y = form.bottom() - if compact { 12. } else { 16. };
    form.max.y -= if compact { 24. } else { 33. };
    if hidden > 0 {
        let changes = &mut session.changes;
        let (fields, scope) = form.split_top_bottom_at_y(form.bottom() - 24.);
        form = fields;
        let total = changes.staged_count;
        let hint = format!(
            "Commit, Ctrl+Enter and Commit & Push include all {total} staged files. \
             The path filter hides {hidden}."
        );
        pane(ui, scope, "commit scope").with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .button("Review all")
                .on_hover_text("Clear the filter and reveal all staged paths")
                .clicked()
            {
                changes.filter.clear();
                changes.filter_open = false;
                changes.picked = Default::default();
                for file in status.files.iter().filter(|f| f.staged.is_some()) {
                    reveal_parents(&mut changes.folders, &file.path, Staged);
                }
                ui.ctx().request_repaint();
            }
            let label = format!("Commit includes {total} staged · {hidden} hidden");
            ui.add(Label::new(RichText::new(label).size(12.).color(AMBER)).truncate())
                .on_hover_text(hint);
        });
    }
    let local = ordinary(&status) && !session.sync.is_commit_push();
    let mut submit_key = false;
    if form.height() < 87. {
        let mut field = pane(ui, form, "short fields");
        ScrollArea::vertical()
            .min_scrolled_height(0.)
            .show(&mut field, |ui| {
                let (_, r) = ui.allocate_space(vec2(ui.available_width(), 120.));
                submit_key = fields(&mut pane(ui, r, "fields"), session, true, local);
            });
    } else {
        submit_key = fields(&mut pane(ui, form, "fields"), session, compact, local);
    }
    let blocked = status
        .commit_blocker()
        .map(|message| {
            if status
                .reviews(&session.changes.saved)
                .any(|f| f.unmerged && !session.changes.saved.contains(&f.path))
            {
                "Resolve all conflicts first.".into()
            } else if status.files.iter().any(|f| f.unmerged) {
                "Stage the saved file to continue.".into()
            } else if message == "Stage a change before committing." {
                "Stage a file to commit.".into()
            } else {
                message
            }
        })
        .or_else(|| {
            session
                .changes
                .message
                .summary
                .trim()
                .is_empty()
                .then(|| "Enter a commit summary.".into())
        });
    let details = blocked.clone().unwrap_or_else(|| {
        let n = session.changes.staged_count;
        let part = status
            .files
            .iter()
            .filter(|f| f.staged.is_some() && f.unstaged.is_some())
            .count();
        let extra = if part > 0 {
            format!(" · {part} partial")
        } else {
            String::new()
        };
        format!("{n} file{} staged{extra}", if n == 1 { "" } else { "s" })
    });
    text(
        ui.painter(),
        inner.left(),
        validation_y,
        inner.width(),
        &details,
        FontId::proportional(12.),
        MUTED,
    );
    let galley = if blocked.is_some() {
        submit_title(ui, session, &status, inner.width(), false)
    } else {
        galley
    };
    if submit(
        &mut pane(ui, footer, "action"),
        session,
        &status,
        blocked.as_deref(),
        galley,
    ) || (submit_key
        && blocked.is_none()
        && session.branches.request.is_none()
        && !session.sync.is_commit_push())
    {
        let route = if ordinary(&status) && session.sync.is_commit_push() {
            let Some(route) = session.sync.commit_route() else {
                session.warning = Some("Review the push destination before committing.".into());
                return;
            };
            Some(Box::new(route))
        } else {
            None
        };
        session.changes.record_context(&session.repo);
        session.branches.request = Some(Request::Changes(Box::new(Write::Commit {
            snapshot: status,
            summary: session.changes.message.summary.clone(),
            description: session.changes.message.description.clone(),
            context: session.changes.message.context.clone(),
            route,
            created: None,
            receipt: None,
        })));
    }
}
