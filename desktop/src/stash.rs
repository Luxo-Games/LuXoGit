//! Stash preview is local to this tab. The selected ID and worktree snapshot
//! travel to the serialized writer together, even if the stash order changes.
use crate::{Job, Session, accounts::sheet, icons, inspector::Read, theme::*};
use eframe::egui::*;
use luxogit_core::{
    Repository,
    stash::{Action, Entry, Part, Review, SavedPatch, Target},
};
use std::{collections::HashMap, ffi::OsString, io, path::PathBuf, sync::Arc};

pub enum Scope {
    All(bool),
    Selected(Vec<PathBuf>),
}

pub enum Command {
    Save(Arc<Review>, String, Scope),
    Restore(Arc<Review>, usize, Action),
}

impl Command {
    pub fn label(&self) -> String {
        match self {
            Self::Save(..) => "Stashing changes…",
            Self::Restore(_, _, Action::Apply) => "Applying stash…",
            Self::Restore(_, _, Action::Pop) => "Popping stash…",
            Self::Restore(_, _, Action::Drop) => "Dropping saved copy…",
        }
        .into()
    }

    pub fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        match self {
            Self::Save(review, message, Scope::All(include)) => {
                review.save(repo, message, *include)
            }
            Self::Save(review, message, Scope::Selected(paths)) => {
                review.save_selected(repo, message, paths)
            }
            Self::Restore(review, i, action) => review.restore(repo, *i, *action),
        }
    }

    pub fn apply(self, session: &mut Session, result: io::Result<()>) {
        if matches!(self, Self::Restore(_, _, Action::Apply | Action::Pop)) {
            session.changes.open_conflict();
        }
        match result {
            Err(error) => {
                if let Self::Save(_, message, _) = self {
                    session.stash.message = message;
                }
                session.warning = Some(error.to_string());
            }
            Ok(()) => {
                let text = match self {
                    Self::Save(..) => {
                        session.reveal_stash();
                        "Changes stashed"
                    }
                    Self::Restore(_, _, Action::Apply) => "Applied changes · stash retained",
                    Self::Restore(_, _, Action::Pop) => "Applied changes and removed the stash",
                    Self::Restore(_, _, Action::Drop) => "Dropped the saved copy",
                };
                session.branches.receipt = Some(text.into());
            }
        }
    }
}

#[derive(Default)]
pub struct StashView {
    review: Option<Read<Arc<Review>>>,
    listing: Option<Read<Vec<Entry>>>,
    pinned: Option<String>,
    picker: bool,
    message: String,
    choices: Option<Vec<bool>>,
    pending_selection: Option<HashMap<OsString, Target>>,
    selected: usize,
    paths: Option<Read<Vec<PathBuf>>>,
    patch: Option<PatchView>,
    confirm: bool,
}

impl StashView {
    pub fn busy(&self) -> bool {
        self.review.is_some()
    }

    pub fn load(&mut self, ctx: &Context, repo: &Arc<Repository>, picker: bool) {
        self.pinned = None;
        self.listing = None;
        self.picker = picker;
        self.choices = None;
        self.pending_selection = None;
        self.selected = 0;
        self.paths = None;
        self.patch = None;
        self.confirm = false;
        let repo = repo.clone();
        self.review = Some(Read::Loading(Job::spawn(ctx, move || {
            if picker {
                repo.stash_picker()
            } else {
                repo.stash_review()
            }
            .map(Arc::new)
        })));
    }

    pub fn review_entry(&mut self, ctx: &Context, repo: &Arc<Repository>, id: String) {
        self.load(ctx, repo, true);
        self.pinned = Some(id);
    }

    fn refresh(&mut self, ctx: &Context, repo: &Arc<Repository>) {
        if !self.picker {
            // Row numbers belong to a single review. Keep exact Git names
            // across reordering and repeated refreshes while a read is pending.
            let selected = match &self.review {
                Some(Read::Ready(Ok(review))) => Some(
                    review
                        .changes
                        .files
                        .iter()
                        .zip(self.choices.take().unwrap_or_default())
                        .filter(|(_, chosen)| *chosen)
                        .map(|(file, _)| (file.path.as_os_str().to_owned(), file.stash_target()))
                        .collect(),
                ),
                _ => self.pending_selection.take(),
            };
            self.load(ctx, repo, false);
            self.pending_selection = selected;
            return;
        }
        // The stash number may now name a different object. Keep the ID
        // through a second refresh even while the first read is pending.
        if let Some(id) = self.pinned.take().or_else(|| {
            let Some(Read::Ready(Ok(review))) = &self.review else {
                return None;
            };
            review
                .entries
                .get(self.selected)
                .map(|entry| entry.id().to_owned())
        }) {
            self.review_entry(ctx, repo, id);
        } else {
            self.load(ctx, repo, true);
        }
    }

    pub fn sidebar(&mut self, ui: &mut Ui, repo: &Arc<Repository>) {
        let listing = self.listing.get_or_insert_with(|| {
            let repo = repo.clone();
            Read::Loading(Job::spawn(ui.ctx(), move || repo.stashes()))
        });
        let Some(entries) = listing.show(ui) else {
            return;
        };
        if entries.is_empty() {
            ui.label(
                RichText::new("      No saved stashes")
                    .size(12.)
                    .color(MUTED),
            );
            return;
        }
        const PITCH: f32 = 34.;
        let (_, block) =
            ui.allocate_space(vec2(ui.available_width(), PITCH * entries.len() as f32));
        let clip = ui.clip_rect();
        let first = ((clip.top() - block.top()) / PITCH).floor() as usize;
        let last = ((clip.bottom() - block.top()) / PITCH).ceil() as usize;
        let mut clicked = None;
        for (i, entry) in entries.iter().enumerate().take(last).skip(first) {
            let (title, _) = subject(&entry.message);
            let rect = Rect::from_min_size(
                block.min + vec2(0., i as f32 * PITCH),
                vec2(block.width(), PITCH - 2.),
            );
            let hit = ui.interact(rect, ui.id().with(("stash", entry.id(), i)), Sense::click());
            let tip = format!("stash@{{{i}}} · {}\n{}", entry.message, entry.id());
            hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, hit.enabled(), &tip));
            if hit.hovered() || hit.has_focus() {
                ui.painter().rect_filled(rect, 4, LINE);
            }
            icons::paint(ui, "Stash", rect.left_center() + vec2(17., 0.), 17., MUTED);
            text(
                ui.painter(),
                rect.left() + 32.,
                rect.center().y,
                rect.width() - 36.,
                title,
                FontId::proportional(13.),
                TEXT,
            );
            if hit
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(tip)
                .clicked()
            {
                clicked = Some(entry.id().to_owned());
            }
        }
        if let Some(id) = clicked {
            self.review_entry(ui.ctx(), repo, id);
        }
    }

    pub fn toolbar(&mut self, ui: &mut Ui, repo: &Arc<Repository>) {
        if crate::icons::tool(ui, "Stash", "Stash", false, true)
            .on_hover_text("Review changes to set aside")
            .clicked()
        {
            self.load(ui.ctx(), repo, false);
        }
        if crate::icons::tool(ui, "Pop", "Pop", true, true)
            .on_hover_text("Choose a saved stash")
            .clicked()
        {
            self.load(ui.ctx(), repo, true);
        }
    }

    pub fn dialogs(&mut self, ctx: &Context, repo: &Arc<Repository>) -> Option<Command> {
        self.review.as_ref()?;
        let branch = repo
            .branch
            .as_deref()
            .map(|b| b.trim_start_matches("refs/heads/"))
            .unwrap_or("detached HEAD");
        let verb = if self.picker {
            "Pop onto"
        } else {
            "Stash changes on"
        };
        let title = format!("{verb} {branch}");
        let mut command = None;
        let dismissed = sheet::show(ctx, "stash review", "Local changes", &title, |ui| {
            ui.horizontal(|ui| {
                let tip = repo.head.as_deref().map_or_else(
                    || "No commit".to_owned(),
                    |h| format!("Current commit · {}", &h[..8]),
                );
                ui.add(Label::new(RichText::new(tip).size(12.).color(MUTED)).truncate())
                    .on_hover_text(&title);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(Button::new(RichText::new("Refresh").color(TEAL)).frame(false))
                        .clicked()
                    {
                        self.refresh(ctx, repo);
                    }
                });
            });
            if branch.chars().count() > 24 {
                sheet::path(ui, branch);
            }
            let Some(review) = self.review.as_mut().and_then(|r| r.show(ui)).cloned() else {
                return;
            };
            // Even a new tracked edit starts on Keep. A staged pointer
            // and an ordinary file with the same name are distinct choices.
            if let Some(paths) = self.pending_selection.take() {
                self.choices = Some(
                    review
                        .changes
                        .files
                        .iter()
                        .map(|file| paths.get(file.path.as_os_str()) == Some(&file.stash_target()))
                        .collect(),
                );
            }
            // The reflog may have moved since the list was drawn. Never
            // substitute the newest stash for the one the user selected.
            if let Some(id) = self.pinned.as_deref() {
                let mut matches = review
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| entry.id() == id);
                match (matches.next(), matches.next()) {
                    (Some((index, _)), None) => {
                        self.select(index);
                        self.pinned = None;
                    }
                    _ => {
                        ui.colored_label(
                            AMBER,
                            "The stash list changed. Refresh and choose a stash again.",
                        );
                        if ui.button("Choose another stash").clicked() {
                            self.load(ctx, repo, true);
                        }
                        if sheet::footer(ui, "Close", true, false) == sheet::Reply::Accept {
                            ui.close();
                        }
                        return;
                    }
                }
            }
            let blocked = review.blocker();
            if let Some(reason) = &blocked {
                ui.colored_label(AMBER, reason);
            }
            if repo.head.is_none() {
                ui.label("Create a first commit before using stashes.");
            } else if self.picker && review.entries.is_empty() {
                ui.label("No saved stashes");
            } else if !self.picker && review.changes.files.is_empty() {
                ui.label("No local changes to stash.");
            } else {
                command = if self.picker {
                    self.restore(ui, repo, review, blocked.is_none())
                } else {
                    self.save(ui, review, blocked.is_none())
                };
                return;
            }
            if sheet::footer(ui, "Close", true, false) == sheet::Reply::Accept {
                ui.close();
            }
        });
        if dismissed || command.is_some() {
            self.review = None;
            self.choices = None;
            self.pending_selection = None;
            self.paths = None;
            self.patch = None;
        }
        command
    }

    fn save(&mut self, ui: &mut Ui, review: Arc<Review>, allowed: bool) -> Option<Command> {
        let files = &review.changes.files;
        ui.colored_label(MUTED, "Message");
        sheet::input(ui, &mut self.message, "Optional stash message");
        let tracked = |i: usize| files[i].unstaged != Some('?') || files[i].staged.is_some();
        let selectable = |i: usize| files[i].stash_target().selectable();
        let choices = self.choices.get_or_insert_with(|| {
            (0..files.len())
                .map(|i| selectable(i) && tracked(i))
                .collect()
        });
        ui.horizontal_wrapped(|ui| {
            for (group, label) in [(true, "Tracked"), (false, "Include untracked files")] {
                let indices = || (0..files.len()).filter(|&i| selectable(i) && tracked(i) == group);
                let total = indices().count();
                if total == 0 {
                    continue;
                }
                let n = indices().filter(|&i| choices[i]).count();
                let mut all = n == total;
                if ui
                    .add(
                        Checkbox::new(&mut all, format!("{label} ({total})"))
                            .indeterminate(n != 0 && n < total),
                    )
                    .changed()
                {
                    for i in indices() {
                        choices[i] = all;
                    }
                }
            }
        });
        let count = choices.iter().filter(|&&b| b).count();
        ui.add_space(4.);
        sheet::heading(
            ui,
            &format!("Set aside {count} · Leave {} on disk", files.len() - count),
        );
        ScrollArea::vertical()
            .id_salt("save")
            .max_height(202.)
            .show_rows(ui, 26., files.len(), |ui, range| {
                for i in range {
                    let (badge, color) = if choices[i] {
                        ("Stash", TEAL)
                    } else {
                        ("Keep", MUTED)
                    };
                    ui.horizontal(|ui| {
                        let name = files[i].path.display().to_string();
                        let target = files[i].stash_target();
                        if !target.selectable() {
                            ui.disable();
                        }
                        let hit = ui.add_sized(
                            vec2(66., 26.),
                            Checkbox::new(
                                &mut choices[i],
                                RichText::new(badge).font(bold(12.)).color(color),
                            ),
                        );
                        hit.widget_info(|| {
                            WidgetInfo::selected(
                                WidgetType::Checkbox,
                                hit.enabled(),
                                choices[i],
                                &name,
                            )
                        });
                        let hint = match target {
                            Target::File => None,
                            Target::StagedPointer => Some("Staged pointer only"),
                            Target::Keep(reason) => Some(reason),
                        };
                        if let Some(hint) = hint {
                            ui.add(
                                Label::new(RichText::new(hint).size(12.).color(AMBER)).truncate(),
                            )
                            .on_hover_text(hint);
                        }
                        if ui
                            .add(
                                Label::new(RichText::new(&name).monospace().size(12.).color(TEXT))
                                    .sense(Sense::click())
                                    .truncate(),
                            )
                            .on_hover_text(name)
                            .clicked()
                            && target.selectable()
                        {
                            choices[i] = !choices[i];
                        }
                    });
                }
            });
        if files.iter().any(|file| file.stash_target() != Target::File) {
            sheet::note(
                ui,
                "Child checkouts and edits stay on disk. Stash child edits inside each repository.",
            );
        } else {
            sheet::note(
                ui,
                "Includes staged and unstaged edits. Ignored files stay on disk.",
            );
        }
        match sheet::footer(ui, "Stash changes", allowed && count > 0, true) {
            sheet::Reply::Accept => {
                let scope = if choices.iter().all(|&b| b) {
                    Scope::All((0..files.len()).any(|i| !tracked(i)))
                } else if (0..files.len()).all(|i| choices[i] == tracked(i)) {
                    Scope::All(false)
                } else {
                    Scope::Selected(
                        files
                            .iter()
                            .zip(choices)
                            .filter(|(_, chosen)| **chosen)
                            .map(|(f, _)| f.path.clone())
                            .collect(),
                    )
                };
                return Some(Command::Save(review, self.message.clone(), scope));
            }
            sheet::Reply::Cancel => ui.close(),
            sheet::Reply::Wait => (),
        }
        None
    }

    fn select(&mut self, index: usize) {
        if self.selected != index {
            self.selected = index;
            self.paths = None;
            self.patch = None;
            self.confirm = false;
        }
    }

    fn restore(
        &mut self,
        ui: &mut Ui,
        repo: &Arc<Repository>,
        review: Arc<Review>,
        allowed: bool,
    ) -> Option<Command> {
        let entries = &review.entries;
        let previous = self.selected;
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
            self.select(previous.saturating_sub(1));
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
            self.select((previous + 1).min(entries.len() - 1));
        }
        let mut scroll = ScrollArea::vertical().id_salt("entries").max_height(200.);
        if previous != self.selected || self.paths.is_none() {
            scroll = scroll.vertical_scroll_offset(self.selected as f32 * 67.);
        }
        scroll.show_rows(ui, 61., entries.len(), |ui, range| {
            for i in range {
                let entry = &entries[i];
                let selected = i == self.selected;
                let count = match &self.paths {
                    Some(Read::Ready(Ok(files))) if selected => Some(files.len()),
                    _ => None,
                };
                if entry_row(ui, i, &entry.message, entry.id(), selected, count).clicked() {
                    self.select(i);
                }
            }
        });
        let entry = &entries[self.selected];
        ui.add_space(3.);
        ui.separator();
        let files = self
            .paths
            .get_or_insert_with(|| {
                let repo = repo.clone();
                let entry = entry.clone();
                Read::Loading(Job::spawn(ui.ctx(), move || entry.files(&repo)))
            })
            .show(ui)?;
        ui.horizontal(|ui| {
            let label = if files.len() == 1 {
                "1 affected path".to_owned()
            } else {
                format!("{} affected paths", files.len())
            };
            sheet::heading(ui, &label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, "Copy", "Copy stash object ID", false).clicked() {
                    ui.ctx().copy_text(entry.id().into());
                }
                ui.add(
                    Label::new(
                        RichText::new(&entry.id()[..10])
                            .monospace()
                            .size(12.)
                            .color(MUTED),
                    )
                    .truncate(),
                )
                .on_hover_text(entry.id());
            });
        });
        ScrollArea::vertical()
            .id_salt(("paths", entry.id()))
            .max_height(116.)
            .show_rows(ui, 26., files.len(), |ui, range| {
                for file in &files[range] {
                    let name = file.display().to_string();
                    let selected = self.patch.as_ref().is_some_and(|p| p.path == *file);
                    if ui
                        .add(
                            Button::selectable(
                                selected,
                                RichText::new(&name).monospace().size(12.),
                            )
                            .truncate(),
                        )
                        .on_hover_text(format!("Preview saved changes to {name}"))
                        .clicked()
                    {
                        self.confirm = false;
                        let repo = repo.clone();
                        let entry = entry.clone();
                        let path = file.clone();
                        self.patch = Some(PatchView {
                            path: file.clone(),
                            rows: Read::Loading(Job::spawn(ui.ctx(), move || {
                                entry.preview(&repo, &path).map(patch_rows)
                            })),
                        });
                    }
                }
            });
        if let Some(patch) = &mut self.patch {
            patch.show(ui, entry.id());
        } else {
            sheet::note(ui, "Select a file to preview the saved patch.");
        }
        ui.add_space(5.);
        let retained = review.retained.as_deref() == Some(entry.id());
        let clean = review.changes.files.is_empty();
        if retained {
            ui.colored_label(
                AMBER,
                "This stash was applied with conflicts. Review the resolution in Changes.",
            );
        } else {
            if !clean {
                ui.colored_label(
                    AMBER,
                    format!(
                        "{} local files changed. Commit or stash them before restoring.",
                        review.changes.files.len()
                    ),
                );
            }
            sheet::note(
                ui,
                "Apply keeps a copy. Pop removes the stash after a successful apply.",
            );
        }
        if self.confirm {
            ui.colored_label(CORAL, format!("Delete stash {} without applying it? This removes the saved copy. Your index and files stay as they are.", &entry.id()[..10]));
        }
        ui.separator();
        let mut action = None;
        let compact = ui.available_width() < 290.;
        ui.horizontal(|ui| {
            ui.set_height(36.);
            if compact {
                ui.spacing_mut().button_padding.x = 4.;
                ui.spacing_mut().item_spacing.x = 4.;
            }
            if ui.add(Button::new("Cancel").frame(false)).clicked() {
                ui.close();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if retained || self.confirm {
                    let label = if self.confirm {
                        "Confirm drop"
                    } else {
                        "Drop saved copy…"
                    };
                    if ui
                        .add_enabled(allowed, Button::new(RichText::new(label).color(CORAL)))
                        .clicked()
                    {
                        if self.confirm {
                            action = Some(Action::Drop);
                        } else {
                            self.confirm = true;
                        }
                    }
                } else {
                    let pop = Button::new(RichText::new("Pop stash").font(bold(14.)).color(CANVAS))
                        .fill(TEAL)
                        .stroke(Stroke::NONE)
                        .corner_radius(5)
                        .min_size(vec2(if compact { 78. } else { 110. }, 36.));
                    if ui.add_enabled(allowed && clean, pop).clicked() {
                        action = Some(Action::Pop);
                    }
                    let apply = Button::new("Apply")
                        .frame(false)
                        .min_size(vec2(if compact { 45. } else { 78. }, 36.));
                    if ui.add_enabled(allowed && clean, apply).clicked() {
                        action = Some(Action::Apply);
                    }
                    if ui
                        .add_enabled(
                            allowed,
                            Button::new(RichText::new("Delete stash…").color(CORAL)),
                        )
                        .clicked()
                    {
                        self.confirm = true;
                    }
                }
            });
        });
        action.map(|a| Command::Restore(review, self.selected, a))
    }
}

struct PatchView {
    path: PathBuf,
    rows: Read<Vec<(Color32, String)>>,
}

impl PatchView {
    fn show(&mut self, ui: &mut Ui, id: &str) {
        let Some(rows) = self.rows.show(ui) else {
            return;
        };
        Frame::new()
            .fill(CANVAS)
            .inner_margin(6)
            .corner_radius(4)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                ScrollArea::both()
                    .id_salt(("stash patch", id, &self.path))
                    .max_height(172.)
                    .auto_shrink([false, true])
                    .show_rows(ui, 17., rows.len(), |ui, range| {
                        for (color, line) in &rows[range] {
                            ui.add(
                                Label::new(RichText::new(line).monospace().size(12.).color(*color))
                                    .extend(),
                            );
                        }
                    });
            });
    }
}

fn patch_rows(patches: Vec<SavedPatch>) -> Vec<(Color32, String)> {
    let mut rows = vec![];
    for patch in patches {
        let side = match patch.part {
            Part::Staged => "Staged · Base → Index",
            Part::Unstaged => "Unstaged · Index → Working copy",
            Part::Untracked => "Untracked",
        };
        let status = match patch.status {
            'A' => "Added",
            'D' => "Deleted",
            _ => "Modified",
        };
        rows.push((INK, format!("{side} · {status}")));
        match patch.text {
            Err(error) => rows.push((AMBER, error.to_string())),
            Ok(text) => {
                for line in text.lines() {
                    let color = match line.as_bytes().first() {
                        Some(b'+') => GREEN,
                        Some(b'-') => CORAL,
                        Some(b'@') => BLUE,
                        Some(b' ') => TEXT,
                        _ => MUTED,
                    };
                    rows.push((color, line.to_owned()));
                }
            }
        }
    }
    rows
}

// Git prefixes reflog subjects with the original branch for built-in stash
// commands. Keep custom subjects intact when that prefix isn't present.
fn subject(message: &str) -> (&str, Option<&str>) {
    let parts = message
        .strip_prefix("On ")
        .or_else(|| message.strip_prefix("WIP on "))
        .and_then(|s| s.split_once(": "));
    match parts {
        Some((branch, title)) if !branch.is_empty() && !title.is_empty() => (title, Some(branch)),
        _ => (message, None),
    }
}

fn entry_row(
    ui: &mut Ui,
    index: usize,
    message: &str,
    id: &str,
    selected: bool,
    count: Option<usize>,
) -> Response {
    let (rect, hit) = ui.allocate_exact_size(vec2(ui.available_width(), 61.), Sense::click());
    let reference = format!("stash@{{{index}}}");
    let (title, branch) = subject(message);
    hit.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::RadioButton,
            hit.enabled(),
            selected,
            format!("{reference} {message}"),
        )
    });
    let p = ui.painter();
    if selected || hit.hovered() {
        p.rect_filled(
            rect,
            5,
            if selected {
                Color32::from_rgb(50, 73, 96)
            } else {
                LINE
            },
        );
    }
    if hit.has_focus() {
        p.rect_stroke(rect, 5, (1., BLUE), StrokeKind::Inside);
    }
    let color = if selected {
        Color32::from_rgb(116, 197, 255)
    } else {
        MUTED
    };
    let center = rect.left_center() + vec2(20., 0.);
    p.circle_stroke(center, 7., (1.5, color));
    if selected {
        p.circle_filled(center, 3.8, color);
    }
    let start = rect.left() + 40.;
    let right = rect.right() - 12.;
    let meta = rect.center().y + 10.;
    let y = meta - 21.;
    let mut end = right;
    if let Some(n) = count.filter(|_| rect.width() > 285.) {
        let s = if n == 1 {
            "1 file".into()
        } else {
            format!("{n} files")
        };
        end = p
            .text(
                pos2(right, y),
                Align2::RIGHT_CENTER,
                s,
                FontId::proportional(13.),
                TEXT,
            )
            .left()
            - 10.;
    }
    text(p, start, y, end - start, title, bold(15.), INK);
    let at = p
        .text(
            pos2(start, meta),
            Align2::LEFT_CENTER,
            reference,
            FontId::monospace(13.),
            color,
        )
        .right()
        + 12.;
    if let Some(branch) = branch {
        text(
            p,
            at,
            meta,
            right - at,
            &format!("from {branch}"),
            FontId::proportional(13.),
            if selected { TEXT } else { MUTED },
        );
    }
    hit.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("{message}\n{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keyboard_choice_refreshes_the_preview_and_cancel_preserves_both_stashes() {
        let dir = tempfile::tempdir().unwrap();
        crate::tests::fixture(dir.path());
        let git = |args: &[&str]| {
            let result = std::process::Command::new("git")
                .current_dir(dir.path())
                .args(["-c", "user.name=Folio", "-c", "user.email=test@example.org"])
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        };
        git(&["read-tree", "-mu", "HEAD"]);
        for name in ["first.txt", "second.txt"] {
            std::fs::write(dir.path().join(name), name).unwrap();
            git(&["stash", "push", "-q", "-u", "-m", name]);
        }
        let repo = Arc::new(Repository::open(dir.path()).unwrap());
        let ctx = Context::default();
        setup(&ctx);
        let mut view = StashView::default();
        view.load(&ctx, &repo, true);
        let mut render = |events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(740., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| assert!(view.dialogs(ctx, &repo).is_none()),
            )
        };
        let mut ready = |path: &str, key: Option<Key>| {
            if let Some(key) = key {
                let _ = render(vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }]);
            }
            let start = std::time::Instant::now();
            loop {
                let _ = render(vec![]);
                let out = render(vec![]);
                let label = |s: &str| {
                    out.shapes.iter().find_map(|shape| match &shape.shape {
                        Shape::Text(t) if t.galley.text() == s => {
                            Some(t.pos + t.galley.rect.center().to_vec2())
                        }
                        _ => None,
                    })
                };
                if label(path).is_some() && label("Pop stash").is_some() {
                    assert!(label("1 affected path").is_some());
                    let apply = label("Apply").unwrap();
                    let pop = label("Pop stash").unwrap();
                    assert!(apply.x < pop.x && (apply.y - pop.y).abs() < 3.);
                    return label("Cancel").unwrap();
                }
                assert!(start.elapsed() < std::time::Duration::from_secs(8));
                std::thread::sleep(std::time::Duration::from_millis(6));
            }
        };
        ready("second.txt", None);
        let pos = ready("first.txt", Some(Key::ArrowDown));
        for pressed in [true, false] {
            let _ = render(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        assert_eq!(view.selected, 1);
        assert!(!view.busy());
        assert_eq!(repo.stash_review().unwrap().entries.len(), 2);
    }

    #[test]
    fn original_branch_is_read_only_from_a_git_prefixed_subject() {
        assert_eq!(
            subject("On feature/share: Draft: share"),
            ("Draft: share", Some("feature/share"))
        );
        assert_eq!(
            subject("WIP on main: 123abc Start"),
            ("123abc Start", Some("main"))
        );
        assert_eq!(subject("Fix: custom"), ("Fix: custom", None));
    }
}
