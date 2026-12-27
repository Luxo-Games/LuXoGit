//! Text selection for virtualized patches. Keep endpoints in logical rows so
//! scrolling and soft wrapping don't affect what goes to the clipboard.
use eframe::egui::*;

type Point = (usize, usize);

#[derive(Default)]
pub(crate) struct Selection {
    range: Option<(Point, Point)>,
    pointer: Option<Pos2>,
}

impl Selection {
    /// Register the drag surface before individual staging buttons. A click
    /// still belongs to the button, while a drag belongs to the text.
    pub fn begin<'a>(
        &mut self,
        ui: &Ui,
        area: Rect,
        id: Id,
        count: usize,
        line: impl Fn(usize) -> Option<&'a str>,
    ) {
        let hit = ui
            .interact(area, id, Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Text);
        if hit.clicked() {
            hit.request_focus();
        }
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        if pressed && !hit.context_menu_opened() {
            self.range = None;
        }
        let dragging =
            hit.dragged_by(PointerButton::Primary) || hit.drag_stopped_by(PointerButton::Primary);
        self.pointer = None;
        if ui.is_enabled()
            && !hit.context_menu_opened()
            && area.width() > 2.
            && area.height() > 2.
            && ((pressed && hit.contains_pointer()) || dragging)
            && let Some(pos) = ui.ctx().pointer_interact_pos()
        {
            if dragging {
                hit.request_focus();
                ui.ctx().set_cursor_icon(CursorIcon::Text);
                if !area.contains(pos) {
                    ui.scroll_to_rect(Rect::from_center_size(pos, Vec2::splat(8.)), None);
                }
            }
            let bottom = ui.min_rect().bottom().clamp(area.top() + 2., area.bottom());
            self.pointer = Some(area.with_max_y(bottom).shrink(1.).clamp(pos));
        }
        let all = ((0, 0), (count.saturating_sub(1), usize::MAX));
        let mut copy = None;
        if hit.has_focus() && ui.is_enabled() {
            if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
                self.range = Some(all);
            }
            if ui.input(|i| i.events.contains(&Event::Copy)) {
                copy = self.range;
            }
        }
        let mut menu = Popup::context_menu(&hit);
        // The staging control also occupies the text row. Right-clicks there
        // should offer the same clipboard actions as the rest of the patch.
        if hit.enabled() && hit.contains_pointer() && ui.input(|i| i.pointer.secondary_clicked()) {
            menu = menu.open_memory(Some(true.into()));
        }
        menu.show(|ui| {
            if ui
                .add_enabled(
                    self.range.is_some_and(|(a, b)| a != b),
                    Button::new("Copy selection"),
                )
                .clicked()
            {
                copy = self.range;
                ui.close();
            }
            if ui.button("Copy diff").clicked() {
                copy = Some(all);
                ui.close();
            }
        });
        if let Some((a, b)) = copy
            && a != b
        {
            let (start, end) = (a.min(b), a.max(b));
            let mut text = String::new();
            let mut first = true;
            for row in start.0..=end.0.min(count.saturating_sub(1)) {
                let Some(value) = line(row) else { continue };
                if !first {
                    text.push('\n');
                }
                first = false;
                let from = if row == start.0 { start.1 } else { 0 };
                let to = if row == end.0 { end.1 } else { usize::MAX };
                text.extend(value.chars().take(to).skip(from));
            }
            ui.ctx().copy_text(text);
        }
    }

    /// A wrapped row may have several separately painted galleys.
    pub fn paint(
        &mut self,
        p: &Painter,
        row: usize,
        offset: usize,
        rect: Rect,
        pos: Pos2,
        galley: &Galley,
    ) {
        if let Some(pointer) = self.pointer
            && rect.y_range().contains(pointer.y)
        {
            let column = galley
                .cursor_from_pos(vec2(pointer.x - pos.x, galley.size().y * 0.5))
                .index;
            let cursor = (row, offset + column);
            self.range.get_or_insert((cursor, cursor)).1 = cursor;
            p.ctx().request_repaint();
        }
        let Some((a, b)) = self.range else { return };
        let (start, end) = (a.min(b), a.max(b));
        if row < start.0 || row > end.0 {
            return;
        }
        let length = galley.end().index;
        let from = if row == start.0 {
            start.1.saturating_sub(offset).min(length)
        } else {
            0
        };
        let to = if row == end.0 {
            end.1.saturating_sub(offset).min(length)
        } else {
            length
        };
        if from < to {
            let x = |n| pos.x + galley.pos_from_cursor(text::CCursor::new(n)).left();
            p.rect_filled(
                Rect::from_x_y_ranges(x(from)..=x(to), rect.y_range()),
                0,
                Color32::from_rgb(49, 85, 125),
            );
        }
    }
}
