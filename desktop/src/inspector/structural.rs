//! Optional syntax-aware view of the selected immutable comparison.
use super::*;
use luxogit_core::structural::{Line, StructuralDiff};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) fn selector(ui: &mut Ui, bar: Rect, active: &mut bool) -> Rect {
    let compact = bar.width() < 395.;
    let reserve = if compact { 112. } else { 173. };
    let (header, controls) = bar.split_left_right_at_x(bar.right() - reserve);
    let mut row = pane(ui, controls, "diff mode");
    let hint = "Highlight syntax changes with Difftastic. Formatting changes may be hidden.";
    row.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        let selected = if *active { "Structural" } else { "Unified" };
        let mut options = |ui: &mut Ui| {
            ui.selectable_value(active, false, "Unified")
                .on_hover_text("Show the complete Git patch");
            ui.selectable_value(active, true, "Structural")
                .on_hover_text(hint);
        };
        if compact {
            ComboBox::from_id_salt("diff mode")
                .width(103.)
                .selected_text(selected)
                .show_ui(ui, options);
        } else {
            options(ui);
        }
    });
    header
}

pub(super) struct Preview {
    repo: Arc<Repository>,
    range: Diff,
    data: Option<Read<Layout>>,
    cancel: Arc<AtomicBool>,
    position: DiffPosition,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Preview {
    pub(super) fn new(repo: Arc<Repository>, range: Diff) -> Self {
        Self {
            repo,
            range,
            data: None,
            cancel: Arc::default(),
            position: DiffPosition::default(),
        }
    }

    /// Keep a successful result on this patch across toggles. A different
    /// path, parent or comparison replaces the patch and cancels its job.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        change: &Change,
        patch: &PatchLines,
        active: bool,
        find: &mut crate::document_find::Find,
    ) -> bool {
        if !active {
            if matches!(self.data, Some(Read::Loading(_) | Read::Ready(Err(_)))) {
                self.cancel.store(true, Ordering::Relaxed);
                self.data = None;
            }
            return false;
        }
        if !matches!(change.status, 'M' | 'R')
            || patch.mode_changed
            || patch.added + patch.removed == 0
        {
            notice(ui, "Unified · This change needs the Git patch.", MUTED);
            return false;
        }
        if self.data.is_none() {
            let repo = self.repo.clone();
            let range = self.range.clone();
            let file = change.clone();
            self.cancel = Arc::default();
            let cancel = self.cancel.clone();
            self.data = Some(Read::Loading(Job::spawn(ui.ctx(), move || {
                range
                    .structural_diff(&repo, &file, &cancel)
                    .map(Layout::new)
            })));
        }
        if let Some(Read::Loading(job)) = &mut self.data
            && let Some(result) = job.poll()
        {
            self.data = Some(Read::Ready(result));
        }
        match &mut self.data {
            Some(Read::Ready(Ok(layout))) => {
                layout.show(ui, id, &mut self.position, change, find);
                return true;
            }
            Some(Read::Ready(Err(e))) => {
                if e.get_ref().is_some_and(|inner| {
                    inner.is::<luxogit_core::structural::DifftasticUnavailable>()
                }) {
                    ui.horizontal_wrapped(|ui| {
                        crate::setup::button(ui);
                        notice(ui, &format!("Unified · {e}"), AMBER);
                    });
                } else {
                    notice(ui, &format!("Unified · {e}"), AMBER);
                }
            }
            _ => notice(ui, "Unified · Loading structural comparison…", TEAL),
        }
        false
    }
}

fn notice(ui: &mut Ui, message: &str, color: Color32) {
    ui.add_sized(
        vec2(ui.available_width(), 22.),
        Label::new(RichText::new(message).color(color).size(12.)).truncate(),
    )
    .on_hover_text(message);
}

struct Layout {
    diff: StructuralDiff,
    selections: [crate::diff_selection::Selection; 3],
    // Source row and side for compact panes. A replacement expands into
    // two lines, while a matched context line is shown only once.
    inline: Vec<(usize, usize)>,
    columns: usize,
    digits: usize,
}

impl Layout {
    fn new(diff: StructuralDiff) -> Self {
        let mut inline = Vec::new();
        let mut columns = 0;
        let mut digits = 1;
        for (i, row) in diff.rows.iter().enumerate() {
            for line in row.iter().flatten() {
                digits = digits.max(line.number.ilog10() as usize + 1);
                columns = columns.max(
                    line.text
                        .chars()
                        .map(|c| if c == '\t' { 4 } else { 1 })
                        .sum(),
                );
            }
            let changed = row
                .each_ref()
                .map(|s| s.as_ref().is_some_and(|l| !l.changes.is_empty()));
            if changed[0] || row[1].is_none() {
                inline.push((i, 0));
            }
            if changed[1] || (!changed[0] && row[1].is_some()) {
                inline.push((i, 1));
            }
        }
        Self {
            diff,
            selections: Default::default(),
            inline,
            columns,
            digits,
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        position: &mut DiffPosition,
        file: &Change,
        find: &mut crate::document_find::Find,
    ) {
        let width = ui.available_width();
        let split = width >= 640.;
        let count = if split {
            self.diff.rows.len()
        } else {
            self.inline.len()
        };
        let font = FontId::monospace(13.);
        let glyph = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
        let gutter = (self.digits as f32 * glyph + 26.).max(46.);
        let column = if split { (width / 2.).floor() } else { width };
        let overflow = (gutter + self.columns as f32 * glyph + 18. - column).max(0.);
        let content = vec2(width + overflow, HEIGHT * count as f32);
        let columns = if split { 2 } else { 1 };
        let line = |index: usize| {
            let (i, side) = if split {
                (index / 2, index % 2)
            } else {
                self.inline[index]
            };
            self.diff.rows[i][side]
                .as_ref()
                .map_or("", |line| line.text.as_str())
        };
        let key = id.with(("structural", &file.path, split));
        if let Some(hit) = find.bar(ui, key, "Find in diff", (0..count * columns).map(line)) {
            let prefix = line(hit.row).chars().take(hit.start).collect::<String>();
            let x = ui
                .painter()
                .layout_no_wrap(prefix, font.clone(), TEXT)
                .size()
                .x;
            position.0 = vec2(
                x - (column - gutter) * 0.4,
                (hit.row / columns) as f32 * HEIGHT - (ui.available_height() - 24.) * 0.4,
            )
            .max(Vec2::ZERO);
        }
        let language = &self.diff.language;
        let (bar, hit) = ui.allocate_exact_size(vec2(width, 24.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(bar, 0, TOOLBAR);
        let y = bar.center().y;
        let before = file
            .from
            .as_ref()
            .map(|p| format!("− Before · {}", p.display()))
            .unwrap_or_else(|| "− Before".into());
        if split {
            text(
                p,
                bar.left() + 10.,
                y,
                column - 20.,
                &before,
                bold(12.),
                CORAL,
            );
            text(
                p,
                bar.left() + column + 10.,
                y,
                column - 120.,
                "+ After",
                bold(12.),
                GREEN,
            );
        } else {
            text(
                p,
                bar.left() + 10.,
                y,
                width - 120.,
                "− Before    + After",
                bold(12.),
                TEXT,
            );
        }
        p.text(
            bar.right_center() - vec2(12., 0.),
            Align2::RIGHT_CENTER,
            language,
            bold(12.),
            MUTED,
        );
        hit.on_hover_text(format!(
            "{before}\n+ After · {}\nDifftastic highlights syntax changes only. Choose Unified to include formatting.",
            file.path.display()
        ));
        position.scroll(ui, id, key, content, |ui, area, viewport| {
            // In split mode each revision has its own text selection.
            let columns = if split {
                &mut self.selections[..2]
            } else {
                &mut self.selections[2..]
            };
            for (col, selection) in columns.iter_mut().enumerate() {
                let x = area.left() + col as f32 * column;
                let bounds = area.with_min_x(x).with_max_x(x + column);
                selection.begin(
                    ui,
                    bounds,
                    id.with(("selection", col as i32)),
                    count,
                    |index| {
                        let (i, side) = if split {
                            (index, col)
                        } else {
                            self.inline[index]
                        };
                        self.diff.rows[i][side]
                            .as_ref()
                            .map(|line| line.text.as_str())
                    },
                );
            }
            let top = ui.min_rect().min;
            let start = (viewport.top() / HEIGHT).floor() as usize;
            let end = ((viewport.bottom() / HEIGHT).ceil() as usize).min(count);
            let p = ui.painter();
            for index in start..end {
                let (i, first) = if split {
                    (index, 0)
                } else {
                    self.inline[index]
                };
                let pair = &self.diff.rows[i];
                let y = top.y + index as f32 * HEIGHT;
                if pair.iter().all(Option::is_none) {
                    let r = Rect::from_min_size(pos2(area.left(), y), vec2(width, HEIGHT));
                    p.rect_filled(r, 0, TOOLBAR);
                    p.text(r.center(), Align2::CENTER_CENTER, "···", bold(14.), MUTED);
                    continue;
                }
                for (col, selection) in columns.iter_mut().enumerate() {
                    let side = first + col;
                    let x = area.left() + col as f32 * column;
                    let rect = Rect::from_min_size(pos2(x, y), vec2(column, HEIGHT));
                    if let Some(line) = &pair[side] {
                        let (pos, galley) =
                            paint(p, rect, line, side, gutter, viewport.left(), &font);
                        let p = p.with_clip_rect(rect.with_min_x(x + gutter + 1.));
                        find.paint(&p, index * if split { 2 } else { 1 } + col, 0, pos, &galley);
                        selection.paint(&p, index, 0, rect, pos, &galley);
                        p.galley(pos, galley, TEXT);
                    }
                }
            }
            if split {
                p.vline(area.left() + column, area.y_range(), (1., LINE));
            }
        });
    }
}

fn paint(
    p: &Painter,
    rect: Rect,
    line: &Line,
    side: usize,
    gutter: f32,
    scroll: f32,
    font: &FontId,
) -> (Pos2, Arc<Galley>) {
    let y = rect.center().y;
    let color = [CORAL, GREEN][side];
    let changed = !line.changes.is_empty();
    if changed {
        p.rect_filled(rect, 0, color.gamma_multiply(0.08));
        p.text(
            pos2(rect.left() + 9., y),
            Align2::CENTER_CENTER,
            ["−", "+"][side],
            font.clone(),
            color,
        );
    }
    let left = rect.left() + gutter;
    p.text(
        pos2(left - 8., y),
        Align2::RIGHT_CENTER,
        line.number,
        FontId::monospace(12.),
        MUTED,
    );
    p.vline(left, rect.y_range(), (1., LINE));
    let mut job = text::LayoutJob::default();
    let normal = TextFormat {
        font_id: font.clone(),
        color: TEXT,
        ..Default::default()
    };
    let accent = TextFormat {
        color,
        background: color.gamma_multiply(0.17),
        ..normal.clone()
    };
    let mut cursor = 0;
    for range in &line.changes {
        job.append(&line.text[cursor..range.start], 0., normal.clone());
        job.append(&line.text[range.clone()], 0., accent.clone());
        cursor = range.end;
    }
    job.append(&line.text[cursor..], 0., normal);
    let galley = p.layout_job(job);
    (pos2(left + 8. - scroll, y - galley.size().y * 0.5), galley)
}

#[test]
fn drag_copies_only_the_selected_revision_in_split_mode() {
    let ctx = Context::default();
    crate::theme::setup(&ctx);
    let line = |number, text: &str| {
        Some(Line {
            number,
            text: text.into(),
            changes: vec![],
        })
    };
    let mut layout = Layout::new(StructuralDiff {
        language: "Text".into(),
        rows: vec![
            [line(1, "old"), line(1, "new")],
            [line(2, "gone"), None],
            [line(3, "left"), line(2, "right")],
        ],
    });
    let mut position = DiffPosition::default();
    let file = Change {
        status: 'M',
        path: "text".into(),
        from: None,
    };
    let mut draw = |events| {
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 400.))),
                events,
                ..Default::default()
            },
            |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    layout.show(
                        ui,
                        Id::new("test patch"),
                        &mut position,
                        &file,
                        &mut Default::default(),
                    )
                });
            },
        )
    };
    draw(vec![]);
    let pointer = |pos, pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    // Drag backwards from the last line to the first in the right column.
    draw(pointer(pos2(620., 110.), true));
    draw(vec![Event::PointerMoved(pos2(500., 50.))]);
    draw(pointer(pos2(500., 50.), false));
    let commands = draw(vec![Event::Copy]).platform_output.commands;
    assert!(matches!(commands.as_slice(), [OutputCommand::CopyText(text)] if text == "new\nright"));
}
