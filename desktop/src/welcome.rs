//! The empty workspace shares the tab menu's open, clone and settings actions.
use super::*;

impl App {
    pub(super) fn welcome(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let center = area.center();
        // Keep both actions and settings above the fold if an error banner
        // reduces the space left for recent worktrees.
        let count = (1..=self.closed.len().min(3))
            .rev()
            .find(|&n| 248. + 12. + tabs::recent_height(n) <= area.height())
            .unwrap_or_default();
        let history = if count == 0 {
            0.
        } else {
            tabs::recent_height(count) + 12.
        };
        let short = area.height() - history < 370.;
        let (mark, brand) = if short {
            (58., 78.)
        } else if area.height() - history > 610. {
            (100., 184.)
        } else {
            (78., 150.)
        };
        let width = (area.width() - 48.).clamp(480., 596.);
        let gap = 16.;
        let size = vec2((width - gap) / 2., if short { 104. } else { 122. });
        let height = brand + size.y + history + 66.;
        let top = (area.top() + ((area.height() - height) * 0.46).max(0.)).round();

        let p = ui.painter();
        let name = p.layout_no_wrap("LuXoGit".into(), bold(if short { 32. } else { 36. }), INK);
        let (logo, title) = if short {
            let left = center.x - (mark + 12. + name.size().x) / 2.;
            (
                pos2(left + mark / 2., top + mark / 2.),
                pos2(left + mark + 12., top + (mark - name.size().y) / 2.),
            )
        } else {
            (
                pos2(center.x, top + mark / 2.),
                pos2(center.x - name.size().x / 2., top + mark + 4.),
            )
        };
        p.image(
            self.logo.id(),
            Rect::from_center_size(logo, Vec2::splat(mark)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        p.galley(title, name, INK);

        let open = Rect::from_min_size(pos2(center.x - width / 2., top + brand), size);
        let clone = open.translate(vec2(size.x + gap, 0.));
        let dragging = !self.clone.busy()
            && !self.accounts.open
            && ui.input(|i| !i.raw.hovered_files.is_empty());
        if action(ui, open, Action::Open { dragging }).clicked() {
            self.pick(ui.ctx());
        }
        if action(ui, clone, Action::Clone).clicked() {
            self.start_clone();
        }

        if count > 0 {
            let recent = Rect::from_min_size(
                open.left_bottom() + vec2(0., 12.),
                vec2(width, tabs::recent_height(count)),
            );
            self.recent_tabs(ui, recent, count);
        }
        let divider = pos2(center.x, open.bottom() + history + 38.);
        for offset in [-85., 85.] {
            ui.painter().vline(
                divider.x + offset,
                divider.y - 7. ..=divider.y + 7.,
                (1., LINE),
            );
        }
        if settings_link(ui, divider - vec2(171., 0.), "Remote", "Hosting accounts…").clicked() {
            self.manage_accounts(false);
        }
        if settings_link(ui, divider, "Plus", "Create repository…").clicked() {
            self.tools.create();
        }
        if settings_link(ui, divider + vec2(171., 0.), "Tools", "Cloning settings…").clicked() {
            self.clone_settings();
        }
    }
}

fn button(ui: &Ui, rect: Rect, label: &str) -> Response {
    let response = ui.interact(rect, ui.id().with(label), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, response.enabled(), label));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

enum Action {
    Open { dragging: bool },
    Clone,
}

fn action(ui: &Ui, rect: Rect, action: Action) -> Response {
    let (label, icon, color) = match action {
        Action::Open { .. } => ("Open repository…", "Folder", TEAL),
        Action::Clone => ("Clone repository…", "Fetch", BLUE),
    };
    let dragging = matches!(action, Action::Open { dragging: true });
    let response = button(ui, rect, label);
    let active = dragging || response.has_focus() || response.hovered();
    let p = ui.painter();
    let fill = if dragging || response.is_pointer_button_down_on() {
        SELECTED
    } else if active {
        MENU
    } else {
        PANEL
    };
    p.rect_filled(rect, 9, fill);
    let thickness = if response.has_focus() || dragging {
        2.
    } else {
        1.
    };
    let border = if active {
        color
    } else {
        Color32::from_rgb(58, 67, 81)
    };
    p.rect_stroke(rect, 9, (thickness, border), StrokeKind::Inside);

    let arrow = rect.right_center() - vec2(20., 0.);
    let left = rect.left() + 20.;
    let y = rect.bottom() - 49.;
    icons::paint(
        ui,
        icon,
        pos2(left + 13., (rect.top() + y - 15.) / 2.),
        26.,
        color,
    );
    icons::paint(
        ui,
        "Chevron",
        arrow,
        16.,
        if active { color } else { MUTED },
    );
    p.text(pos2(left, y), Align2::LEFT_CENTER, label, bold(17.), INK);
    let at = pos2(left, y + 26.);
    if dragging {
        p.text(
            at,
            Align2::LEFT_CENTER,
            "Drop to open this folder",
            bold(13.),
            color,
        );
    } else if matches!(action, Action::Open { .. }) {
        let keys = ui
            .ctx()
            .format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::O));
        let key = Rect::from_center_size(at + vec2(26., 0.), vec2(52., 21.));
        p.rect_filled(key, 4, INPUT);
        p.rect_stroke(
            key,
            4,
            (1., Color32::from_rgb(61, 73, 88)),
            StrokeKind::Inside,
        );
        p.text(
            key.center(),
            Align2::CENTER_CENTER,
            keys,
            FontId::proportional(12.),
            TEXT,
        );
        p.text(
            at + vec2(60., 0.),
            Align2::LEFT_CENTER,
            "or drop a folder here",
            FontId::proportional(13.),
            MUTED,
        );
    } else {
        p.text(
            at,
            Align2::LEFT_CENTER,
            "Use a URL or a linked account",
            FontId::proportional(13.),
            MUTED,
        );
    }
    response
}

fn settings_link(ui: &Ui, center: Pos2, icon: &str, label: &str) -> Response {
    let rect = Rect::from_center_size(center, vec2(158., 34.));
    let response = button(ui, rect, label);
    let active = response.hovered() || response.has_focus();
    let p = ui.painter();
    if active {
        p.rect_filled(rect, 5, TOOLBAR);
    }
    if response.has_focus() {
        p.rect_stroke(rect, 5, (1., TEAL), StrokeKind::Inside);
    }
    let color = if active { INK } else { MUTED };
    let text = p.layout_no_wrap(label.to_owned(), FontId::proportional(13.), color);
    let left = center.x - (text.size().x + 24.) / 2.;
    icons::paint(
        ui,
        icon,
        pos2(left + 8., center.y),
        16.,
        if active { TEAL } else { MUTED },
    );
    p.galley(pos2(left + 24., center.y - text.size().y / 2.), text, color);
    response
}
