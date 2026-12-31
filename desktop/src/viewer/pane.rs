//! The title, status and line numbers stay fixed when the code scrolls.
use super::*;
use crate::{icons, workspace::pane};
use luxogit_core::file::WorkingPath;

const PAPER: Color32 = Color32::from_rgb(22, 25, 32);
const GUTTER: Color32 = Color32::from_rgb(23, 28, 36);

impl Viewer {
    pub(super) fn contents(&mut self, ui: &mut Ui, rect: Rect, session: &mut Session) -> bool {
        let compact = rect.width() < 535.;
        let header = rect.with_max_y(rect.top() + if compact { 62. } else { 50. });
        let footer = rect.with_min_y(rect.bottom() - 32.);
        ui.painter().rect_filled(rect, 0, PAPER);
        ui.painter().rect_filled(header, 0, PANEL);
        ui.painter()
            .hline(rect.x_range(), header.bottom() - 0.5, (1., LINE));
        let close = self.title(ui, header, compact);
        if self.mode == Mode::Diff {
            let mut patch = pane(ui, rect.with_min_y(header.bottom()), "full patch");
            if self.side.is_some() {
                crate::changes::show_patch(&mut patch, session, !self.busy());
            } else if let Some(inspector) = session.inspector.as_mut() {
                inspector.show_patch(&mut patch, &mut session.workspace.prefs.structural);
            }
            return close;
        }
        let mut body = rect.with_min_y(header.bottom()).with_max_y(footer.top());
        if self.restore.revision.is_some()
            && self.load.is_none()
            && self
                .document
                .as_ref()
                .is_some_and(|doc| doc.exists() && !doc.editable())
        {
            let (actions, rest) = body.split_top_bottom_at_y(body.top() + 36.);
            let mut row = pane(ui, actions.shrink2(vec2(10., 0.)), "restore");
            self.restore.actions(&mut row, &session.repo, &self.path);
            body = rest;
        }
        if let Some(message) = &self.warning {
            let recover = self.document.as_ref().is_some_and(Snapshot::editable);
            let actions = if recover { 36. } else { 0. };
            let measured = ui
                .painter()
                .layout(
                    message.clone(),
                    FontId::proportional(13.),
                    AMBER,
                    (body.width() - 28.).max(40.),
                )
                .size()
                .y;
            let height = (measured + 12.).min((body.height() * 0.45 - actions).max(34.));
            let (banner, rest) = body.split_top_bottom_at_y(body.top() + height + actions);
            let (warning, buttons) = banner.split_top_bottom_at_y(banner.top() + height);
            ui.painter()
                .rect_filled(banner, 0, Color32::from_rgb(44, 37, 32));
            ui.painter()
                .rect_filled(banner.with_max_x(banner.left() + 2.), 0, AMBER);
            let mut notice = pane(ui, warning.shrink2(vec2(12., 5.)), "viewer warning");
            ScrollArea::vertical()
                .min_scrolled_height(0.)
                .show(&mut notice, |ui| {
                    ui.add(Label::new(RichText::new(message).color(AMBER).size(13.)).wrap());
                });
            if recover {
                self.recovery_actions(ui, buttons);
            }
            body = rest;
        }
        if self.load.is_some() {
            let mut loading = pane(ui, body, "reading file");
            loading.centered_and_justified(|ui| {
                ui.spinner();
            });
        } else if self.document.is_some() && body.is_positive() {
            let mut target = None;
            if let Some(find) = session.document_search()
                && find.visible(ui.ctx())
            {
                let mut bar = pane(ui, body, "file search");
                target = find.bar(
                    &mut bar,
                    Id::new(("file", &self.path, &self.draft)),
                    "Find in file",
                    std::iter::once(self.draft.as_str()),
                );
                body = body.with_min_y(body.top() + 34.);
                self.focus = false;
            }
            if !body.is_positive() {
                return close;
            }
            // Edit working copy can show a different version than the
            // selected historical or staged comparison.
            let marks = match self.side {
                Some(ChangeSide::Unstaged) => session.changes.marks(),
                _ if self.document.as_ref().is_some_and(Snapshot::editable) => None,
                Some(ChangeSide::Staged) => session.changes.marks(),
                None => session.inspector.as_mut().and_then(|i| i.marks()),
            };
            let (cursor, pos, galley, clip) = self.editor(ui, body, compact, marks, target);
            if let Some(find) = session.document_search() {
                find.paint(&ui.painter().with_clip_rect(clip), 0, 0, pos, &galley);
            }
            self.status(ui, footer, cursor);
        }
        close
    }

    fn title(&mut self, ui: &mut Ui, rect: Rect, compact: bool) -> bool {
        let rect = rect.shrink2(vec2(if compact { 8. } else { 12. }, 0.));
        let row = if compact {
            rect.with_max_y(rect.top() + 37.)
        } else {
            rect
        };
        let mut title = pane(ui, row, "file title");
        let mut save = false;
        let mut close = false;
        let editable = self.document.as_ref().is_some_and(Snapshot::editable);
        let diff = self.mode == Mode::Diff;
        let revision = if diff {
            if self.side == Some(ChangeSide::Unstaged) {
                "Unstaged · saved on disk".into()
            } else {
                self.source.clone()
            }
        } else if editable {
            let branch = self
                .repo
                .branch
                .as_deref()
                .map(|b| b.trim_start_matches("refs/heads/"))
                .unwrap_or("detached HEAD");
            format!("Working copy · {branch}")
        } else {
            self.source.clone()
        };
        let mut label = text::LayoutJob::default();
        let style = |color| TextFormat::simple(FontId::proportional(12.), color);
        if let Some(branch) = revision.strip_prefix("Working copy · ") {
            label.append("Working copy · ", 0., style(MUTED));
            label.append(branch, 0., style(TEAL));
        } else {
            label.append(&revision, 0., style(MUTED));
        }
        title.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            close = ui
                .add_enabled_ui(!self.saving(), |ui| {
                    icons::button(ui, "Close", "Close file · Esc", false)
                })
                .inner
                .clicked();
            if ui
                .add_enabled(
                    !self.saving(),
                    Button::new(
                        RichText::new(if diff { "Full file" } else { "Diff" })
                            .size(12.)
                            .color(TEAL),
                    )
                    .min_size(vec2(45., 29.)),
                )
                .on_hover_text(if diff {
                    "Read the full file or edit the working copy"
                } else {
                    "Show the selected Git comparison. Unsaved edits are excluded."
                })
                .clicked()
            {
                self.mode = if diff { Mode::FullFile } else { Mode::Diff };
                self.focus = diff;
                ui.ctx().request_repaint();
            }
            if self.mode == Mode::Diff {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if self.dirty() {
                        ui.colored_label(AMBER, "Unsaved edits excluded");
                    } else if !compact {
                        ui.add(Label::new(label.clone()).truncate());
                    }
                });
                return;
            }
            if let Some(doc) = &self.document
                && self.load.is_none()
            {
                if editable {
                    save = ui
                        .add_enabled(
                            self.dirty() && !self.saving() && !self.confirm,
                            Button::new(
                                RichText::new("Save")
                                    .font(bold(12.))
                                    .color(Color32::from_rgb(12, 48, 44)),
                            )
                            .fill(Color32::from_rgb(88, 209, 187))
                            .stroke(Stroke::NONE)
                            .min_size(vec2(45., 29.)),
                        )
                        .on_hover_text(format!(
                            "Save working copy · {}",
                            key_hint(ui.ctx(), Modifiers::COMMAND, Key::S)
                        ))
                        .clicked()
                        || (ui.is_enabled()
                            && !self.confirm
                            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)));
                } else if doc.working_path() != WorkingPath::Unavailable {
                    let label = if doc.exists() {
                        "Edit working copy"
                    } else {
                        "Create working copy"
                    };
                    if ui
                        .add(
                            Button::new(RichText::new(label).size(12.).color(TEAL))
                                .stroke((1., Color32::from_rgb(65, 103, 95)))
                                .min_size(vec2(0., 29.)),
                        )
                        .clicked()
                    {
                        let source = doc.clone();
                        self.disk = None;
                        let repo = self.repo.clone();
                        self.load = Some(Job::spawn(ui.ctx(), move || source.edit(&repo)));
                    }
                }
            }
            if !compact {
                let w = ui
                    .painter()
                    .layout_job(label.clone())
                    .size()
                    .x
                    .ceil()
                    .min((ui.available_width() - 145.).clamp(85., 230.));
                ui.add_sized(
                    vec2(w, 24.),
                    Label::new(label.clone()).truncate().halign(Align::Max),
                )
                .on_hover_text(&revision);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(17.), Sense::hover());
                icons::paint(ui, "Changes", icon.center(), 17., BLUE);
                let path = self.path.display().to_string().replace('\\', "/");
                ui.add(Label::new(RichText::new(&path).font(bold(14.)).color(INK)).truncate())
                    .on_hover_text(path);
            });
        });
        if compact {
            let meta = rect.with_min_y(row.bottom());
            pane(ui, meta, "file revision")
                .add(Label::new(label.clone()).truncate())
                .on_hover_text(revision);
        }
        if save {
            self.write(ui.ctx(), false);
        }
        close
    }

    fn editor(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        compact: bool,
        marks: Option<&Marks>,
        target: Option<crate::document_find::Hit>,
    ) -> ((usize, usize), Pos2, Arc<Galley>, Rect) {
        let doc = self.document.as_ref().unwrap();
        let editable = doc.editable();
        let saving = self.saving();
        let id = Id::new(("file-text", &self.repo.root, &self.path, editable));
        let font = FontId::monospace(if compact { 14. } else { 15.5 });
        let line_height = if compact { 22. } else { 23. };
        // egui places a font at the top of an explicitly taller line box.
        let leading = ((line_height - ui.fonts_mut(|f| f.row_height(&font))) * 0.5)
            .round()
            .max(0.) as i8;
        let gutter_width = if compact { 37. } else { 52. };
        let gutter = rect.with_max_x(rect.left() + gutter_width);
        let inner = rect.with_min_x(gutter.right());
        let pad = if compact { 9 } else { 15 };
        let mut code = pane(ui, inner, "viewer code");
        let background = code.painter().add(Shape::Noop);
        let mut highlights = Vec::new();
        code.spacing_mut().interact_size.y = line_height;
        code.style_mut().visuals.selection.bg_fill = Color32::from_rgb(39, 70, 100);
        let shown = ScrollArea::both()
            .id_salt(id)
            .auto_shrink(false)
            .show(&mut code, |ui| {
                ui.shrink_clip_rect(inner);
                let mut fixed;
                let input = if editable && !saving {
                    TextEdit::multiline(&mut self.draft)
                } else {
                    fixed = self.draft.as_str();
                    TextEdit::multiline(&mut fixed)
                };
                let mut layout = |ui: &Ui, text: &dyn TextBuffer, _: f32| {
                    let mut job = color::layout(text.as_str(), &font);
                    for span in &mut job.sections {
                        span.format.line_height = Some(line_height);
                        span.format.valign = Align::Center;
                    }
                    ui.painter().layout_job(job)
                };
                let out = input
                    .id(id)
                    .code_editor()
                    .frame(false)
                    .layouter(&mut layout)
                    .margin(Margin {
                        left: pad,
                        right: pad,
                        top: 12 + leading,
                        bottom: 12 - leading,
                    })
                    .desired_rows(1)
                    .desired_width((inner.width() - f32::from(pad) * 2.).max(60.))
                    .min_size(inner.size())
                    .show(ui);
                if let Some(hit) = target {
                    let rect = out
                        .galley
                        .pos_from_cursor(text::CCursor::new(hit.start))
                        .translate(out.galley_pos.to_vec2());
                    ui.scroll_to_rect(rect, Some(Align::Center));
                }
                if self.focus && !self.confirm && ui.is_enabled() {
                    out.response.request_focus();
                    self.focus = false;
                }
                let primary = out
                    .cursor_range
                    .or_else(|| out.state.cursor.range(&out.galley))
                    .map(|r| r.primary)
                    .unwrap_or_default();
                let cursor = out.galley.layout_from_cursor(primary);
                if out.response.changed() {
                    self.saved = false;
                    self.recovery.clear_notice();
                    self.changed = changed_lines(doc.text(), &self.draft);
                }
                (cursor.row, cursor.column, out.galley_pos, out.galley)
            });
        let (row, col, pos, galley) = shown.inner;
        let y = pos.y - f32::from(leading);
        let marks = marks.filter(|_| !self.dirty());
        let p = ui.painter().with_clip_rect(gutter);
        p.rect_filled(gutter, 0, GUTTER);
        // Follow the actual rounded baselines even at fractional display scales.
        let first = galley
            .rows
            .partition_point(|r| r.max_y() + y < gutter.top());
        for (i, placed) in galley.rows.iter().enumerate().skip(first) {
            if placed.min_y() + y > gutter.bottom() {
                break;
            }
            let line = gutter
                .with_min_y(y + placed.min_y())
                .with_max_y(y + placed.max_y());
            if row == i {
                p.rect_filled(line, 0, Color32::from_rgb(37, 49, 65));
            }
            if let Some(marks) = marks {
                let last = i + 1 == galley.rows.len();
                let deleted = marks.deleted_file && !(last && doc.text().ends_with('\n'));
                if deleted || marks.added.binary_search(&i).is_ok() {
                    let (ink, fill) = if deleted {
                        (CORAL, Color32::from_rgb(54, 39, 47))
                    } else {
                        (GREEN, Color32::from_rgb(27, 52, 48))
                    };
                    p.rect_filled(line.with_max_x(line.left() + 3.), 0, ink);
                    highlights.push(Shape::rect_filled(
                        Rect::from_x_y_ranges(inner.x_range(), line.y_range()),
                        0,
                        fill,
                    ));
                }
                if !deleted && marks.removed_before.binary_search(&i).is_ok() {
                    p.hline(line.left()..=line.left() + 12., line.top(), (3., CORAL));
                }
                if last && marks.removed_before.binary_search(&(i + 1)).is_ok() {
                    p.hline(line.left()..=line.left() + 12., line.bottom(), (3., CORAL));
                }
            } else if editable && (!doc.exists() || self.changed.get(i) == Some(&true)) {
                p.rect_filled(line.with_max_x(line.left() + 3.), 0, GREEN);
            }
            let large = i >= 9999;
            p.text(
                line.right_center() - vec2(if compact || large { 4. } else { 12. }, 0.),
                Align2::RIGHT_CENTER,
                (i + 1).to_string(),
                FontId::monospace(if compact && large { 9. } else { 13. }),
                if row == i {
                    INK
                } else {
                    Color32::from_rgb(132, 147, 166)
                },
            );
        }
        code.painter().set(background, Shape::Vec(highlights));
        p.vline(gutter.right() - 0.5, gutter.y_range(), (1., LINE));
        ((row, col), pos, galley, inner)
    }

    fn status(&self, ui: &mut Ui, rect: Rect, (row, col): (usize, usize)) {
        let doc = self.document.as_ref().unwrap();
        let kind = match self
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "rs" => "Rust",
            "css" => "CSS",
            "toml" => "TOML",
            "md" => "Markdown",
            _ => "Text",
        };
        let (state, color) = if let Some(message) = self
            .recovery
            .busy()
            .or_else(|| self.recovery.notice(ui.ctx()))
        {
            (message, TEAL)
        } else if self.saving() {
            ("Saving…", TEAL)
        } else if self.dirty() {
            ("Unsaved edits", AMBER)
        } else if self.saved {
            ("Saved to disk", GREEN)
        } else if doc.editable() {
            ("Working copy", TEAL)
        } else if doc.working_path() == WorkingPath::Unavailable {
            ("Read only · Path unavailable", AMBER)
        } else {
            ("Read only", TEAL)
        };
        ui.painter().rect_filled(rect, 0, PANEL);
        ui.painter()
            .hline(rect.x_range(), rect.top() + 0.5, (1., LINE));
        let compact = rect.width() < 410.;
        let mut bar = pane(
            ui,
            rect.shrink2(vec2(if compact { 9. } else { 13. }, 0.)),
            "file status",
        );
        bar.spacing_mut().item_spacing.x = if compact { 6. } else { 13. };
        bar.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let label = |s: &str| RichText::new(s).size(12.).color(MUTED);
            if rect.width() > 285. {
                ui.label(label(kind));
            }
            if !compact {
                ui.label(label(if doc.crlf() {
                    "UTF-8 · CRLF"
                } else {
                    "UTF-8 · LF"
                }));
            }
            ui.label(label(&format!("Ln {}, Col {}", row + 1, col + 1)));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(state).size(12.).color(color)).truncate())
                    .on_hover_text(state);
            });
        });
    }
}

/// Keep the unchanged suffix aligned after inserting or removing a line.
/// Calculated only on edits; scrolling never re-splits the document.
fn changed_lines(saved: &str, draft: &str) -> Vec<bool> {
    let old: Vec<_> = saved.split('\n').collect();
    let new: Vec<_> = draft.split('\n').collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let mut changed = vec![false; new.len()];
    for i in prefix..new.len() - suffix {
        changed[i] = old.get(i) != Some(&new[i]);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inserted_and_replaced_lines_keep_trailing_context_clean() {
        assert_eq!(
            changed_lines("a\nb\n", "a\n雪\nb\n"),
            [false, true, false, false]
        );
        assert_eq!(changed_lines("a\nb\nc", "a\nC\nc"), [false, true, false]);
        assert_eq!(changed_lines("a\nb\nc", "a\nc"), [false, false]);
    }
}
