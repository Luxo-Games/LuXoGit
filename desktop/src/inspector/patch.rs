use super::*;
// Preferred pixel offsets belong to this patch. A larger viewport may
// temporarily clamp one axis. Keep the preferred position until the reader
// actually scrolls away from the clamped edge.
#[derive(Default)]
pub(super) struct DiffPosition(pub(super) Vec2);

pub(super) fn patch_focus(id: Id, focused: Id) -> bool {
    focused == id || (0..=1).any(|column| focused == id.with(("selection", column)))
}

impl DiffPosition {
    pub(super) fn scroll(
        &mut self,
        ui: &mut Ui,
        id: Id,
        salt: Id,
        content: Vec2,
        paint: impl FnOnce(&mut Ui, Rect, Rect),
    ) {
        let area = ui.available_rect_before_wrap();
        let limit = (content - area.size()).max(Vec2::ZERO);
        ui.interact(area, id, Sense::focusable_noninteractive());
        let focused = ui.memory(|m| m.focused()).filter(|f| patch_focus(id, *f));
        let mut offset = self.visible(limit);
        if let Some(focus) = focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    focus,
                    EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            ui.input_mut(|input| {
                for (key, step) in [
                    (Key::ArrowUp, -HEIGHT),
                    (Key::ArrowDown, HEIGHT),
                    (Key::PageUp, -(area.height() / HEIGHT).floor() * HEIGHT),
                    (Key::PageDown, (area.height() / HEIGHT).floor() * HEIGHT),
                    (Key::Home, -limit.y),
                    (Key::End, limit.y),
                ] {
                    if input.consume_key(Modifiers::NONE, key) {
                        offset.y = (offset.y + step).clamp(0.0, limit.y);
                    }
                }
            });
        }
        // Unwrapped rows keep a fixed line height in every placement. Set
        // the extent for the entire patch even when its longest line is offscreen.
        let output = ScrollArea::both()
            .id_salt((id, salt))
            .auto_shrink(false)
            .min_scrolled_height(0.0)
            .scroll_offset(offset)
            .show_viewport(ui, |ui, viewport| {
                ui.set_min_size(content);
                paint(ui, area, viewport);
            });
        self.record(
            output.state.offset,
            (output.content_size - output.inner_rect.size()).max(Vec2::ZERO),
        );
        if focused.is_some() {
            ui.painter()
                .rect_stroke(output.inner_rect, 2, (1.0, TEAL), StrokeKind::Inside);
        }
    }

    pub(super) fn visible(&self, limit: Vec2) -> Vec2 {
        self.0.min(limit)
    }

    pub(super) fn record(&mut self, actual: Vec2, limit: Vec2) {
        for axis in 0..2 {
            if actual[axis] < limit[axis] || self.0[axis] <= limit[axis] {
                self.0[axis] = actual[axis];
            }
        }
    }
}

pub(super) const HEIGHT: f32 = 30.0;

pub(super) struct PatchLines {
    pub(super) rows: Vec<(String, Color32)>,
    pub(super) numbers: Vec<[Option<usize>; 2]>,
    columns: usize,
    pub(super) added: usize,
    pub(super) removed: usize,
    digits: usize,
    pub(super) binary_size: Option<u64>,
    images: Option<images::Images>,
    pub(super) mode_changed: bool,
    pub(super) marks: crate::viewer::Marks,
}

fn starts(line: &str) -> Option<[usize; 2]> {
    let mut fields = line.strip_prefix("@@ ")?.split_ascii_whitespace();
    let mut parse = |sign: char| {
        fields
            .next()?
            .strip_prefix(sign)?
            .split(',')
            .next()?
            .parse()
            .ok()
    };
    Some([parse('-')?, parse('+')?])
}

impl PatchLines {
    pub(super) fn new(patch: &str) -> Self {
        let mut in_hunk = false;
        let mut next = [0, 0];
        let mut digits = 1;
        let mut rows = Vec::new();
        let mut numbers = Vec::new();
        let mut added = 0;
        let mut removed = 0;
        let mut columns = 0;
        for line in patch.lines() {
            if line.starts_with("diff --git ") {
                in_hunk = false;
                continue;
            }
            let mut ids = [None; 2];
            let color = if let Some(location) = starts(line) {
                in_hunk = true;
                next = location;
                if rows.is_empty() && next.iter().all(|n| *n <= 1) {
                    continue;
                }
                BLUE
            } else if !in_hunk {
                if ["index ", "--- ", "+++ "]
                    .iter()
                    .any(|prefix| line.starts_with(prefix))
                    || line.starts_with("new file mode ")
                    || line.starts_with("deleted file mode ")
                {
                    continue;
                }
                MUTED
            } else if line.starts_with('+') {
                ids[1] = Some(next[1]);
                next[1] += 1;
                added += 1;
                GREEN
            } else if line.starts_with('-') {
                ids[0] = Some(next[0]);
                next[0] += 1;
                removed += 1;
                CORAL
            } else if line.starts_with(' ') || line.is_empty() {
                // diff.suppressBlankEmpty omits the space on blank context rows.
                ids = next.map(Some);
                next[0] += 1;
                next[1] += 1;
                TEXT
            } else {
                MUTED
            };
            let max = next[0].max(next[1]).max(1);
            digits = digits.max(max.ilog10() as usize + 1);
            columns = columns.max(line.chars().map(|ch| if ch == '\t' { 4 } else { 1 }).sum());
            rows.push((line.to_owned(), color));
            numbers.push(ids);
        }
        Self {
            rows,
            numbers,
            columns,
            added,
            removed,
            digits,
            binary_size: None,
            images: None,
            mode_changed: patch.lines().any(|line| line.starts_with("old mode ")),
            marks: crate::viewer::Marks::new(patch.lines(), false),
        }
    }
}

pub(super) struct Patch {
    pub(super) index: usize,
    pub(super) file_id: Id,
    pub(super) data: Read<PatchLines>,
    pub(super) position: DiffPosition,
    selection: crate::diff_selection::Selection,
    structural: structural::Preview,
    zoom: Option<f32>,
}

pub(super) struct PatchOptions<'a> {
    pub expanded: bool,
    pub can_open: bool,
    pub structural: &'a mut bool,
    pub find: &'a mut crate::document_find::Find,
}

impl Patch {
    pub(super) fn pause(&mut self) {
        self.structural.pause();
    }

    pub(super) fn load(
        ctx: &Context,
        repo: &Arc<Repository>,
        range: &Diff,
        index: usize,
        file: &Change,
        id: Id,
        reads: &Reads,
    ) -> Self {
        let file_id = path_id(id, file);
        let (repo, range, file) = (repo.clone(), range.clone(), file.clone());
        let textures = ctx.clone();
        Self {
            index,
            zoom: None,
            file_id,
            position: DiffPosition::default(),
            selection: Default::default(),
            structural: structural::Preview::new(
                repo.clone(),
                range.clone(),
                reads.structural.clone(),
            ),
            data: Read::Loading(reads.patch.submit(ctx, move |cancel| {
                let (patch, binary_size) = range.inspect_patch_cancellable(&repo, &file, cancel)?;
                let mut lines = PatchLines::new(&patch);
                lines.marks.deleted_file = file.status == 'D';
                lines.binary_size = binary_size;
                if binary_size.is_some() {
                    lines.images = images::Images::load(&textures, &repo, &range, &file, cancel);
                }
                Ok(lines)
            })),
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        change: &Change,
        id: Id,
        options: PatchOptions<'_>,
    ) -> bool {
        let PatchOptions {
            expanded,
            can_open,
            structural,
            find,
        } = options;
        let path = change.path.to_string_lossy();
        ui.spacing_mut().item_spacing.y = 0.0;
        let tall = ui.available_height() > 180.0;
        let (bar, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), if tall { 48.0 } else { 34.0 }),
            Sense::hover(),
        );
        let header = structural::selector(ui, bar, structural);
        let hit = ui.interact(header, id.with("path"), Sense::click());
        let lines = self.data.show(ui);
        let p = ui.painter();
        let mut right = header.right() - 12.0;
        if let Some(lines) = lines
            && header.width() >= 170.
            && (lines.added > 0 || lines.removed > 0)
        {
            for (prefix, n, color) in [("-", lines.removed, CORAL), ("+", lines.added, GREEN)] {
                let r = p.text(
                    pos2(right, header.center().y),
                    Align2::RIGHT_CENTER,
                    format!("{prefix}{n}"),
                    bold(13.0),
                    color,
                );
                right = r.left() - 9.0;
            }
        }
        text(
            p,
            header.left() + 12.0,
            header.center().y,
            right - header.left() - 16.0,
            &path,
            bold(13.5),
            INK,
        );
        let can_open = can_open && !lines.is_some_and(|p| p.binary_size.is_some());
        let mut open = can_open && crate::theme::file_double_click(&hit);
        hit.context_menu(|ui| {
            if ui.button("Copy path").clicked() {
                ui.ctx().copy_text(path.to_string());
                ui.close();
            }
            if can_open && ui.button("Open large viewer").clicked() {
                open = true;
                ui.close();
            }
        });
        hit.on_hover_text(path.as_ref());
        let Some(lines) = lines else {
            return open;
        };
        if let Some(size) = lines.binary_size {
            if let Some(images) = &lines.images {
                images.show(ui, self.file_id, &mut self.zoom);
                return false;
            }
            let kind = change
                .path
                .extension()
                .and_then(|s| s.to_str())
                .filter(|s| {
                    !s.is_empty() && s.len() <= 12 && s.chars().all(|c| c.is_ascii_alphanumeric())
                })
                .map(|s| format!("Binary file · {}", s.to_ascii_uppercase()))
                .unwrap_or_else(|| "Binary file".into());
            let version = if change.status == 'D' {
                "Before deletion"
            } else {
                "File size"
            };
            ui.vertical_centered(|ui| {
                ui.add_space(6.);
                ui.label(RichText::new(kind).font(bold(14.)).color(INK));
                ui.colored_label(
                    MUTED,
                    format!(
                        "{version} · {size} {}",
                        if size == 1 { "byte" } else { "bytes" }
                    ),
                );
            });
            return false;
        }
        if lines.rows.is_empty() {
            ui.colored_label(MUTED, "No text changes.");
            return open;
        }
        if self
            .structural
            .show(ui, id, change, lines, *structural, find)
        {
            return open;
        }
        fn visible((line, color): &(String, Color32)) -> &str {
            if *color == TEXT {
                line.strip_prefix(' ').unwrap_or(line)
            } else {
                line.as_str()
            }
        }
        let target = find.bar(
            ui,
            self.file_id,
            "Find in diff",
            lines.rows.iter().map(visible),
        );
        let font = FontId::monospace(if ui.available_width() > 390.0 {
            14.0
        } else {
            13.0
        });
        let glyph = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
        let both = expanded && ui.available_width() >= 555.0;
        let number_width = (glyph * lines.digits as f32 + 15.0).max(if both { 38.0 } else { 30.0 });
        let gutter = if both {
            2.0 * number_width + 10.0
        } else {
            number_width
        };
        let width = glyph * lines.columns as f32 + gutter + 25.0;
        let content = vec2(width, HEIGHT * lines.rows.len() as f32);
        if let Some(hit) = target {
            let prefix: String = visible(&lines.rows[hit.row])
                .chars()
                .take(hit.start)
                .collect();
            let x = ui
                .painter()
                .layout_no_wrap(prefix, font.clone(), TEXT)
                .size()
                .x;
            self.position.0 = vec2(
                x - (ui.available_width() - gutter) * 0.4,
                hit.row as f32 * HEIGHT - ui.available_height() * 0.4,
            )
            .max(Vec2::ZERO);
        }
        self.position
            .scroll(ui, id, self.file_id, content, |ui, area, viewport| {
                self.selection
                    .begin(ui, area, id.with(("selection", 0)), lines.rows.len(), |i| {
                        let (line, color) = &lines.rows[i];
                        Some(if *color == TEXT {
                            line.strip_prefix(' ').unwrap_or(line)
                        } else {
                            line
                        })
                    });
                let top = ui.min_rect().min;
                let start = (viewport.top() / HEIGHT).floor() as usize;
                let end = ((viewport.bottom() / HEIGHT).ceil() as usize).min(lines.rows.len());
                for (index, (line, color)) in lines.rows.iter().enumerate().take(end).skip(start) {
                    let color = *color;
                    let p = ui.painter();
                    let left = area.left();
                    let y = top.y + (index as f32 + 0.5) * HEIGHT;
                    let rect = Rect::from_min_size(
                        pos2(left, y - HEIGHT * 0.5),
                        vec2(area.width(), HEIGHT),
                    );
                    let bg = match color {
                        GREEN => Color32::from_rgb(27, 52, 48),
                        CORAL => Color32::from_rgb(54, 39, 47),
                        BLUE => Color32::from_rgb(30, 41, 54),
                        _ => PANEL,
                    };
                    p.rect_filled(rect, 0, bg);
                    let ids = lines.numbers[index];
                    if let Some(n) = ids[1].or(ids[0]) {
                        let number = |x, n: usize| {
                            p.text(
                                pos2(x, y),
                                Align2::RIGHT_CENTER,
                                n,
                                FontId::monospace(12.0),
                                MUTED,
                            )
                        };
                        if both {
                            for (i, n) in ids.iter().enumerate() {
                                if let Some(n) = n {
                                    number(left + (i + 1) as f32 * number_width - 6.0, *n);
                                }
                            }
                            p.vline(left + gutter - 4.0, rect.y_range(), (1.0, LINE));
                        } else if color == TEXT {
                            number(left + gutter - 8.0, n);
                        }
                    }
                    let right = if both { left + gutter } else { left };
                    let clip = Rect::from_min_max(pos2(right, rect.top()), rect.max);
                    let p = p.with_clip_rect(clip);
                    let (p, x, galley) = if color == GREEN || color == CORAL {
                        let mut job = text::LayoutJob::default();
                        let style = TextFormat {
                            font_id: font.clone(),
                            color,
                            ..Default::default()
                        };
                        job.append(&line[..1], 0.0, style.clone());
                        job.append(
                            &line[1..],
                            if both { 9.0 } else { gutter - glyph - 10.0 },
                            style,
                        );
                        let galley = p.layout_job(job);
                        let start = top.x + if both { gutter + 1.0 } else { 10.0 };
                        (p, start, galley)
                    } else {
                        let x = top.x
                            + if color == TEXT {
                                gutter + if both { glyph + 10.0 } else { 0.0 }
                            } else {
                                12.0
                            };
                        let visible = if color == TEXT {
                            line.strip_prefix(' ').unwrap_or(line)
                        } else {
                            line
                        };
                        let p = p.with_clip_rect(Rect::from_min_max(
                            pos2(
                                if color == TEXT { left + gutter } else { right },
                                rect.top(),
                            ),
                            rect.max,
                        ));
                        let galley = p.layout_no_wrap(visible.into(), font.clone(), color);
                        (p, x, galley)
                    };
                    let pos = pos2(x, y - galley.size().y * 0.5);
                    find.paint(&p, index, 0, pos, &galley);
                    self.selection.paint(&p, index, 0, rect, pos, &galley);
                    p.galley(pos, galley, color);
                }
            });
        open
    }
}
