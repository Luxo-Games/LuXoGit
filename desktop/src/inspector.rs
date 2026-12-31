mod browse;
pub(crate) use browse::Browser;
pub(crate) mod images;
mod list;
mod message;
mod patch;
mod progress;
mod structural;
use crate::icons;
use crate::workspace::{Preferences, Side, View, pane, split};
use crate::{
    session::{Job, Latest},
    theme::*,
};
use eframe::egui::*;
use list::{List, ListState, path_id};
use luxogit_core::{Change, Commit, Diff, Repository};
use patch::*;
use std::{collections::HashSet, io, path::PathBuf, sync::Arc};

pub enum Read<T> {
    Loading(Job<T>),
    Ready(io::Result<T>),
}

impl<T: Send + 'static> Read<T> {
    fn poll(&mut self) {
        if let Self::Loading(job) = self
            && let Some(result) = job.poll()
        {
            *self = Self::Ready(result);
        }
    }
    pub fn show(&mut self, ui: &mut Ui) -> Option<&T> {
        self.poll();
        match self {
            Self::Ready(Ok(data)) => Some(data),
            Self::Ready(Err(e)) => {
                ui.colored_label(AMBER, e.to_string());
                None
            }
            Self::Loading(_) => {
                ui.spinner();
                None
            }
        }
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Inspection {
    parent: usize,
    pub(super) file: Option<(PathBuf, [f32; 2])>,
    filter: String,
    status: Option<char>,
}

pub struct Inspector {
    commit: Commit,
    description: Option<Read<String>>,
    parent: usize,
    view: FileView,
    menu: Option<(Id, Pos2)>,
    jump: Option<String>,
    browse: bool,
}

// Keep follow-up work independent: expensive counts or image decoding
// must never put the latest commit's file list behind a patch.
#[derive(Clone, Default)]
pub(crate) struct Reads {
    files: Latest,
    history: Latest,
    counts: Latest,
    patch: Latest,
    message: Latest,
    structural: Latest,
    #[cfg(test)]
    reader: Option<Arc<TestReader>>,
    #[cfg(test)]
    pub(crate) history_reader: Option<Arc<browse::HistoryReader>>,
}

#[cfg(test)]
type TestReader = dyn Fn(&Diff, &Repository, &std::sync::atomic::AtomicBool) -> io::Result<Vec<Change>>
    + Send
    + Sync;

pub struct FileView {
    reads: Reads,
    find: crate::document_find::Find,
    repo: Arc<Repository>,
    range: Diff,
    conflicts: HashSet<PathBuf>,
    files: Read<Vec<Change>>,
    patch: Option<Patch>,
    open_file: Option<usize>,
    resume_file: Option<(PathBuf, [f32; 2])>,
    filter: String,
    status: Option<char>,
    enter: bool,
    list: ListState,
    is_commit: bool,
    preview_history: bool,
    preview_width: Option<f32>,
    progress: Option<progress::Progress>,
}

impl Inspector {
    pub(crate) fn search(&mut self) -> &mut crate::document_find::Find {
        &mut self.view.find
    }

    pub(crate) fn search_shortcuts(&mut self, ctx: &Context, viewer: bool) {
        self.view.search_shortcuts(ctx, viewer);
    }

    #[cfg(feature = "g4")]
    pub fn loaded_for(&self, id: &str) -> bool {
        self.commit_id() == id && matches!(self.view.files, Read::Ready(Ok(_)))
    }

    pub(super) fn commit_id(&self) -> &str {
        &self.commit.id
    }

    pub(super) fn inspection(&self) -> Inspection {
        let file = match (&self.view.files, &self.view.patch) {
            (Read::Ready(Ok(files)), Some(patch)) => {
                Some((files[patch.index].path.clone(), patch.position.0.into()))
            }
            _ => self.view.resume_file.clone(),
        };
        Inspection {
            parent: self.parent,
            file,
            filter: self.view.filter.clone(),
            status: self.view.status,
        }
    }

    pub(super) fn resume(
        ctx: &Context,
        repo: Arc<Repository>,
        commit: &Commit,
        saved: Inspection,
        reads: &Reads,
    ) -> Self {
        let parent = if saved.parent < commit.parents.len() {
            saved.parent
        } else {
            0
        };
        Self {
            commit: commit.clone(),
            description: None,
            parent,
            view: FileView {
                is_commit: true,
                resume_file: saved.file,
                filter: saved.filter,
                status: saved.status,
                ..FileView::with_reads(
                    ctx,
                    repo,
                    Diff::for_commit(commit, parent).unwrap(),
                    reads.clone(),
                )
            },
            menu: None,
            jump: None,
            browse: false,
        }
    }

    // Hidden inspectors keep completed results, but abandon outstanding
    // work. Closing the tab instead saves inspection() and drops the view.
    pub(super) fn pause(&mut self) {
        if let Read::Loading(job) = &self.view.files {
            job.cancel_read();
        }
        if matches!(self.description, Some(Read::Loading(_))) {
            self.description = None;
        }
        self.view.list.pause();
        if let Some(patch) = &mut self.view.patch {
            if matches!(patch.data, Read::Loading(_)) {
                self.view.resume_file = self.inspection().file;
                self.view.patch = None;
            } else {
                patch.pause();
            }
        }
    }

    pub(super) fn reopen(&mut self, ctx: &Context) {
        let view = &mut self.view;
        if matches!(&view.files, Read::Loading(job) if job.cancelled()) {
            view.files = FileView::load(ctx, view.repo.clone(), view.range.clone(), &view.reads);
        }
    }

    pub fn has_file(&self) -> bool {
        self.view.patch.is_some() || matches!(self.view.files, Read::Loading(_))
    }

    pub fn take_file(&mut self) -> Option<(String, PathBuf)> {
        let index = self.view.open_file.take()?;
        if let Some(patch) = &self.view.patch
            && patch.index == index
            && let Read::Ready(Ok(lines)) = &patch.data
            && lines.binary_size.is_some()
        {
            return None;
        }
        let Read::Ready(Ok(files)) = &self.view.files else {
            return None;
        };
        let file = files.get(index)?;
        let revision = if file.status == 'D' {
            self.commit.parents.get(self.parent)?
        } else {
            &self.commit.id
        };
        Some((revision.clone(), file.path.clone()))
    }

    pub fn open_index(&mut self, ctx: &Context, index: usize) {
        let view = &mut self.view;
        if let Read::Ready(Ok(files)) = &view.files
            && let Some(file) = files.get(index)
        {
            view.patch = Some(Patch::load(
                ctx,
                &view.repo,
                &view.range,
                index,
                file,
                view.id(),
                &view.reads,
            ));
            view.open_file = Some(index);
        }
    }

    pub fn show_patch(&mut self, ui: &mut Ui, structural: &mut bool) {
        let id = self.view.id();
        if let Some(patch) = &mut self.view.patch
            && let Read::Ready(Ok(files)) = &self.view.files
        {
            patch.show(
                ui,
                &files[patch.index],
                id.with("diff"),
                PatchOptions {
                    expanded: true,
                    can_open: false,
                    structural,
                    find: &mut self.view.find,
                },
            );
        } else {
            ui.spinner();
        }
    }

    pub fn marks(&mut self) -> Option<&crate::viewer::Marks> {
        let patch = self.view.patch.as_mut()?;
        patch.data.poll();
        match &patch.data {
            Read::Ready(Ok(lines)) => Some(&lines.marks),
            _ => None,
        }
    }

    pub fn enter(&mut self) {
        self.view.enter = true;
    }

    pub fn can_return(&self, focused: Option<Id>) -> bool {
        let Some(focused) = focused else { return true };
        let comparison = self.view.id();
        if patch_focus(comparison.with("diff"), focused) {
            return true;
        }
        match &self.view.files {
            Read::Ready(Ok(files)) => files
                .iter()
                .any(|file| path_id(comparison, file) == focused),
            _ => false,
        }
    }

    pub fn take_actions(
        &mut self,
        ctx: &Context,
        branches: &mut crate::branches::Branches,
    ) -> Option<String> {
        if let Some((id, pos)) = self.menu.take() {
            branches.commit_menu(ctx, &self.commit, &self.view.repo, id, Some(pos));
        }
        self.jump.take()
    }

    fn header(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        compact: bool,
        expanded: bool,
        beside: bool,
    ) -> (Option<View>, f32) {
        let mut action = None;
        let mut extra_height = 0.0;
        let padding = if area.width() > 350.0 { 18.0 } else { 12.0 };
        let mut ui = pane(ui, area.shrink2(vec2(padding, 0.0)), "metadata");
        let commit = &self.commit;
        let wide = beside && area.width() >= 345. && area.height() >= 580.;
        let top = area.top()
            + if compact {
                4.0
            } else if wide {
                20.
            } else {
                15.
            };
        let mut row = Rect::from_min_size(
            pos2(ui.min_rect().left(), top),
            vec2(ui.available_width(), 30.0),
        );
        let mut bar = pane(&mut ui, row, "heading");
        bar.spacing_mut().item_spacing.x = 6.0;
        bar.horizontal_centered(|ui| {
            if expanded
                && ui
                    .button("‹ History")
                    .on_hover_text("Restore the graph   Esc")
                    .clicked()
            {
                action = Some(View::Details);
            }
            if !expanded && row.width() >= 320. {
                ui.colored_label(MUTED, "Commit");
            }
            let current = commit.id.as_str();
            let id = ui
                .add(
                    Label::new(RichText::new(&current[..8]).monospace().color(MUTED))
                        .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("{current}\nCopy short ID"));
            if id.clicked() {
                ui.ctx().copy_text(current[..8].to_owned());
            }
            if icons::button(ui, "Copy", "Copy full commit ID", false).clicked() {
                ui.ctx().copy_text(current.to_owned());
            }
            let hint = "Browse this snapshot, follow a file’s history or see line blame";
            let browse = if ui.available_width() >= 145. {
                ui.button("Browse").on_hover_text(hint)
            } else {
                icons::button(ui, "Folder", hint, false)
            };
            if browse.clicked() {
                self.browse = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::button(ui, "Close", "Hide details   Esc", false).clicked() {
                    action = Some(View::History);
                }
                let more = icons::button(ui, "More", "Commit actions", false);
                if more.clicked() {
                    self.menu = Some((more.id, more.rect.left_bottom()));
                }
                if compact {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(
                            Label::new(RichText::new(&commit.subject).font(bold(16.0)).color(INK))
                                .truncate(),
                        )
                        .on_hover_text(&commit.subject);
                    });
                }
            });
        });
        row = row.translate(vec2(0.0, if compact { 31.0 } else { 43.0 }));
        if !compact {
            let size = if wide {
                21.
            } else if area.width() >= 345.0 {
                20.0
            } else {
                17.0
            };
            let mut job =
                text::LayoutJob::simple(commit.subject.clone(), bold(size), INK, row.width());
            if beside {
                job.wrap.max_rows = 2;
            } else {
                job.wrap = text::TextWrapping::truncate_at_width(row.width());
            }
            let subject = ui.painter().layout_job(job);
            // Reserve only the measured second row. Short subjects retain the
            // original 30 px title and the same author and parent positions.
            if let Some(second) = subject.rows.get(1) {
                extra_height = second.rect().height().ceil();
            }
            let mut title = row;
            title.max.y += extra_height;
            let mut line = pane(&mut ui, title, "title");
            line.horizontal_centered(|ui| {
                ui.add(Label::new(subject).show_tooltip_when_elided(false))
                    .on_hover_text(&commit.subject);
            });
            row = row.translate(vec2(0.0, 32.0 + extra_height));
        }
        let message = self.description_row(&mut ui, row);
        extra_height += message;
        row = row.translate(vec2(0., message));
        let previous = self.parent;
        let details = if compact {
            let (author, mut comparison) =
                row.split_left_right_at_x(row.left() + (row.width() * 0.55).min(348.0));
            comparison.min.x += 18.0;
            (author, comparison)
        } else {
            (row, row.translate(vec2(0.0, 30.0)))
        };
        let mut byline = pane(&mut ui, details.0, "author");
        byline.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            avatar(ui, r.center(), 18.0, &commit.author);
            let time = chrono::DateTime::parse_from_rfc3339(&commit.committed)
                .map(|date| {
                    date.with_timezone(&chrono::Utc)
                        .format("%Y-%m-%d %H:%M:%S UTC")
                        .to_string()
                })
                .unwrap_or_else(|_| commit.committed.clone());
            let size = if wide {
                13.5
            } else if details.0.width() < 300.0 {
                12.0
            } else {
                13.0
            };
            let width = ui
                .painter()
                .layout_no_wrap(time.clone(), FontId::proportional(size), MUTED)
                .size()
                .x;
            let name_width = (ui.available_width() - width - 8.0).max(0.0);
            let info = format!(
                "Authored by {}  {}\nCommitted by {}  {}",
                commit.author, commit.authored, commit.committer, commit.committed
            );
            let (author_rect, author) =
                ui.allocate_exact_size(vec2(name_width, 20.0), Sense::hover());
            text(
                &ui.painter().with_clip_rect(author_rect),
                author_rect.left(),
                author_rect.center().y,
                name_width,
                &commit.author,
                FontId::proportional(size),
                TEXT,
            );
            author.on_hover_text(&info);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(time).size(size).color(MUTED)).truncate())
                    .on_hover_text(info);
            });
        });
        let mut compare = pane(&mut ui, details.1, "parents");
        compare.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            if expanded
                && let Some(branch) = self
                    .view
                    .repo
                    .refs
                    .iter()
                    .find(|r| r.tip == commit.id && r.kind == luxogit_core::RefKind::Local)
            {
                let width = (ui.available_width() - 222.0).clamp(0.0, 140.0);
                if width >= 60.0 {
                    let (r, hit) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
                    text(
                        ui.painter(),
                        r.left(),
                        r.center().y,
                        width,
                        branch.short(),
                        bold(13.0),
                        TEAL,
                    );
                    hit.on_hover_text(&branch.name);
                }
            }
            if commit.parents.is_empty() {
                ui.colored_label(MUTED, "Initial files")
                    .on_hover_text("The first commit is compared with an empty tree");
                return;
            }
            if commit.parents.len() > 1 {
                if ui.available_width() >= 345. {
                    ui.colored_label(MUTED, "Compared with");
                }
                let label = format!("Parent {}", self.parent + 1);
                let font = FontId::proportional(14.0);
                let width = ui
                    .painter()
                    .layout_no_wrap(label.clone(), font.clone(), MUTED)
                    .size()
                    .x;
                let (r, hit) = ui.allocate_exact_size(vec2(width + 21.0, 26.0), Sense::click());
                hit.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, &label));
                if hit.hovered() || hit.has_focus() {
                    ui.painter().rect_filled(r, 4, LINE);
                }
                ui.painter()
                    .text(r.left_center(), Align2::LEFT_CENTER, label, font, MUTED);
                icons::paint(ui, "Down", r.right_center() - vec2(10.0, 0.0), 13.0, MUTED);
                Popup::menu(&hit).show(|ui| {
                    for (i, id) in commit.parents.iter().enumerate() {
                        if ui
                            .selectable_value(
                                &mut self.parent,
                                i,
                                format!("Parent {}   {}", i + 1, &id[..8]),
                            )
                            .on_hover_text(id)
                            .clicked()
                        {
                            ui.close();
                        }
                    }
                });
                hit.on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Compare with another parent");
            } else if !expanded && ui.available_width() >= 127. {
                ui.colored_label(MUTED, "Parent");
            }
            let id = &commit.parents[self.parent];
            if ui
                .add(
                    Label::new(
                        RichText::new(&id[..8])
                            .monospace()
                            .color(Color32::from_rgb(185, 218, 244)),
                    )
                    .sense(Sense::click()),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("Open parent in history\n{id}"))
                .clicked()
            {
                self.jump = Some(id.clone());
            }
            if ui.available_width() > 90.0 {
                ui.colored_label(MUTED, "→");
                ui.monospace(&commit.id[..8]).on_hover_text(&commit.id);
            }
        });
        if self.parent != previous {
            self.view
                .change(ui.ctx(), Diff::for_commit(commit, self.parent).unwrap());
        }
        (action, extra_height)
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        beside: bool,
        view: View,
        viewer: Option<&mut crate::viewer::Viewer>,
    ) -> Option<View> {
        let area = ui.available_rect_before_wrap();
        self.poll_description(ui.ctx());
        let expanded = view == View::Files;
        let columns = !expanded && !beside && area.width() >= 900.0;
        let compact = !beside && !columns;
        let mut meta = area;
        let mut files = area;
        if columns {
            let x = (area.left() + area.width() * 0.31).round();
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(x, area.top()), vec2(1.0, area.height())),
                0,
                LINE,
            );
            (meta, files) = area.split_left_right_at_x(x);
        }
        let mut metadata = pane(ui, meta, "commit header");
        if viewer.as_ref().is_some_and(|v| v.busy()) {
            metadata.disable();
        }
        let (action, extra_height) = self.header(&mut metadata, meta, compact, expanded, beside);
        if !columns {
            let y = area.top()
                + extra_height
                + if compact {
                    70.0
                } else if area.height() >= 580.0 {
                    181.0
                } else {
                    155.0
                };
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), 1.0)),
                0,
                LINE,
            );
            files.min.y = y;
        }
        let mut content = pane(ui, files, "changes");
        if viewer.is_some() {
            return self
                .view
                .sections(&mut content, prefs, view, files, None, viewer)
                .or(action);
        }
        self.view.show(&mut content, prefs, beside, view).or(action)
    }
}
impl FileView {
    pub(crate) fn search_shortcuts(&mut self, ctx: &Context, viewer: bool) {
        let Some(patch) = &self.patch else { return };
        let focused = ctx.memory(|m| m.focused());
        let active = viewer
            || (!self.is_commit && !self.preview_history)
            || focused
                .is_some_and(|f| patch_focus(self.id().with("diff"), f) || patch.file_id == f);
        self.find.shortcuts(ctx, active);
    }

    pub fn new(ctx: &Context, repo: Arc<Repository>, range: Diff) -> Self {
        Self::with_reads(ctx, repo, range, Reads::default())
    }

    fn with_reads(ctx: &Context, repo: Arc<Repository>, range: Diff, reads: Reads) -> Self {
        Self {
            find: Default::default(),
            files: Self::load(ctx, repo.clone(), range.clone(), &reads),
            reads,
            repo,
            range,
            conflicts: HashSet::new(),
            patch: None,
            open_file: None,
            resume_file: None,
            filter: String::new(),
            status: None,
            enter: false,
            list: ListState::default(),
            is_commit: false,
            preview_history: true,
            preview_width: None,
            progress: None,
        }
    }

    pub fn mark_conflicts(&mut self, paths: &[PathBuf]) {
        self.conflicts.extend(paths.iter().cloned());
    }

    pub(crate) fn track_review(&mut self, identity: [&str; 6]) {
        self.progress
            .get_or_insert_with(|| progress::Progress::new(identity));
    }

    pub(crate) fn reload_marks(&mut self) {
        if let Some(progress) = &mut self.progress {
            // Recompute lazily, even if the comparison is in another tab.
            // Retain the selected patch, scroll position and current filters.
            progress.marked = None;
            if progress.only {
                self.list.invalidate();
            }
        }
    }

    fn load(ctx: &Context, repo: Arc<Repository>, range: Diff, reads: &Reads) -> Read<Vec<Change>> {
        #[cfg(test)]
        let reader = reads.reader.clone();
        Read::Loading(reads.files.submit(ctx, move |cancel| {
            #[cfg(test)]
            if let Some(reader) = reader {
                return reader(&range, &repo, cancel);
            }
            range.changes_cancellable(&repo, cancel)
        }))
    }

    fn change(&mut self, ctx: &Context, range: Diff) {
        self.files = Self::load(ctx, self.repo.clone(), range.clone(), &self.reads);
        self.range = range;
        self.patch = None;
        self.open_file = None;
        self.resume_file = None;
        self.list = ListState::default();
    }

    fn id(&self) -> Id {
        Id::new(("comparison", &self.repo.root, &self.range))
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        beside: bool,
        view: View,
    ) -> Option<View> {
        let area = ui.available_rect_before_wrap();
        let beside = beside || area.width() < 530.0;
        let (paths, diff) = if beside {
            split(
                ui,
                "File list height",
                area,
                Side::Top,
                &mut prefs.files_height,
                118.0,
                100.0,
            )
        } else {
            let width = if view == View::Files {
                &mut prefs.expanded_width
            } else {
                &mut prefs.files_width
            };
            split(ui, "File list width", area, Side::Left, width, 252.0, 278.0)
        };
        self.sections(ui, prefs, view, paths, Some((diff, beside)), None)
    }

    /// The branch diagram and its selected patch share a pane. Keeping both
    /// in this view preserves the file selection and both scroll positions.
    pub(crate) fn preview(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        heading: &str,
        history: impl FnOnce(&mut Ui),
    ) {
        let area = ui.available_rect_before_wrap();
        let stacked = area.width() < 560.0;
        let (paths, main) = if stacked {
            split(
                ui,
                "File list height",
                area,
                Side::Top,
                &mut prefs.files_height,
                if self.progress.is_some() {
                    180.0
                } else {
                    118.0
                },
                140.0,
            )
        } else {
            // Follow window size until the user drags this divider.
            let initial = self
                .preview_width
                .unwrap_or_else(|| (area.width() * 0.43).round());
            let mut width = initial;
            let (plot, files) = split(
                ui,
                "Preview file list width",
                area,
                Side::Right,
                &mut width,
                254.0,
                285.0,
            );
            if width != initial {
                self.preview_width = Some(width);
            }
            (files, plot)
        };
        let mut panel = pane(ui, main, "history or diff");
        let (header, rest) = main.split_top_bottom_at_y(main.top() + 38.0);
        let mut title = pane(&mut panel, header.shrink2(vec2(4.0, 0.0)), "history title");
        title.horizontal_centered(|ui| {
            if self.preview_history {
                ui.label(RichText::new(heading).font(bold(17.5)).color(INK));
            }
            if self.patch.is_some() {
                let label = if self.preview_history {
                    "Show diff"
                } else {
                    "‹ Back to history diagram"
                };
                if ui.button(RichText::new(label).color(TEAL)).clicked() {
                    self.preview_history = !self.preview_history;
                    ui.ctx().request_repaint();
                }
            }
        });
        if self.preview_history {
            history(&mut pane(&mut panel, rest, "diagram"));
        }
        self.sections(
            ui,
            prefs,
            View::Files,
            paths,
            (!self.preview_history).then_some((rest, stacked)),
            None,
        );
    }

    fn sections(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        view: View,
        paths: Rect,
        diff: Option<(Rect, bool)>,
        viewer: Option<&mut crate::viewer::Viewer>,
    ) -> Option<View> {
        let id = self.id();
        let mut list_ui = pane(ui, paths.shrink2(vec2(10.0, 0.0)), "files");
        let first = matches!(self.files, Read::Loading(_));
        let files = self.files.show(&mut list_ui)?;
        if first && self.is_commit {
            // The description read begins on the next pass, even if this
            // commit is empty and no patch will wake the inspector.
            ui.ctx().request_repaint();
        }
        if files.is_empty() {
            list_ui.centered_and_justified(|ui| {
                ui.colored_label(MUTED, "No changes in this comparison.")
            });
            return None;
        }
        let selected = self.patch.as_ref().map(|p| p.index);
        if let Some(progress) = &mut self.progress
            && progress.controls(&mut list_ui, prefs, files, selected)
        {
            self.list.invalidate();
        }
        let mut list = List {
            id,
            files,
            conflicts: &self.conflicts,
            selected,
            progress: self.progress.as_ref(),
            tree: &mut prefs.tree,
            collapse_folders: prefs.collapse_folders,
            order: &mut prefs.file_order,
            filter: &mut self.filter,
            status: &mut self.status,
            expand: view != View::Files,
            can_open: self.is_commit,
            enter: std::mem::take(&mut self.enter),
        };
        if self.is_commit && self.patch.is_none() {
            let (index, offset) = self
                .resume_file
                .take()
                .and_then(|(path, offset)| {
                    let index = files.iter().position(|file| file.path == path)?;
                    Some((index, Vec2::from(offset).max(Vec2::ZERO)))
                })
                .unwrap_or_else(|| (list.first_match(), Vec2::ZERO));
            list.selected = Some(index);
            let mut patch = Patch::load(
                ui.ctx(),
                &self.repo,
                &self.range,
                index,
                &files[index],
                id,
                &self.reads,
            );
            patch.position = DiffPosition(offset);
            self.patch = Some(patch);
            if viewer.is_some() {
                self.open_file = Some(index);
            }
        }
        let result = self.list.show(
            &mut list_ui,
            &mut list,
            &self.repo,
            &self.range,
            &self.reads.counts,
        );
        if result.clear_filter
            && let Some(progress) = &mut self.progress
        {
            progress.only = false;
            self.list.invalidate();
        }
        if let Some(index) = result.clicked {
            if self.preview_history && !self.is_commit {
                self.preview_history = false;
                ui.ctx().request_repaint();
            }
            let changed = self.patch.as_ref().is_none_or(|p| p.index != index);
            if let Some(viewer) = viewer {
                if changed && viewer.defer_switch(crate::viewer::NextFile::History(index)) {
                    ui.ctx().request_repaint();
                    return None;
                }
                if changed {
                    self.open_file = Some(index);
                }
            } else if result.open {
                self.open_file = Some(index);
            }
            if changed {
                self.patch = Some(Patch::load(
                    ui.ctx(),
                    &self.repo,
                    &self.range,
                    index,
                    &files[index],
                    id,
                    &self.reads,
                ));
            }
        }
        let Some((diff, beside)) = diff else {
            return result.expand.then_some(View::Files);
        };
        let mut diff_ui = pane(ui, diff, "patch");
        match &mut self.patch {
            None => file_summary(&mut diff_ui, files),
            Some(_) if result.hidden && result.clicked.is_none() => {
                diff_ui.vertical_centered(|ui| {
                    ui.add_space(14.0);
                    ui.label("The selected file is hidden by the filters.");
                    if ui.button("Clear filters").clicked() {
                        self.filter.clear();
                        self.status = None;
                        if let Some(progress) = &mut self.progress {
                            progress.only = false;
                            self.list.invalidate();
                        }
                    }
                });
            }
            Some(patch) => {
                let change = &files[patch.index];
                if patch.show(
                    &mut diff_ui,
                    change,
                    id.with("diff"),
                    PatchOptions {
                        expanded: view == View::Files && !beside,
                        can_open: self.is_commit,
                        structural: &mut prefs.structural,
                        find: &mut self.find,
                    },
                ) {
                    self.open_file = Some(patch.index);
                }
            }
        }
        result.expand.then_some(View::Files)
    }
}
fn file_summary(ui: &mut Ui, files: &[Change]) {
    let area = ui.available_rect_before_wrap();
    if area.height() < 112.0 {
        ui.colored_label(MUTED, "Select a file to see its diff.");
        return;
    }
    let mut counts = [0; 5];
    for file in files {
        counts[match file.status {
            'A' => 0,
            'M' => 1,
            'D' => 2,
            'R' => 3,
            _ => 4,
        }] += 1;
    }
    let kinds = [
        ("added", GREEN),
        ("modified", AMBER),
        ("deleted", CORAL),
        ("renamed", BLUE),
        ("other", MUTED),
    ];
    let p = ui.painter();
    let center = area.center();
    let width = (area.width() - 24.0).clamp(0.0, 340.0);
    let summary = counts
        .iter()
        .zip(kinds)
        .filter(|(n, _)| **n > 0)
        .map(|(n, (kind, _))| format!("{n} {kind}"))
        .collect::<Vec<_>>()
        .join("   ·   ");
    let title = if files.len() == 1 {
        "1 file changed".into()
    } else {
        format!("{} files changed", files.len())
    };
    p.text(
        center - vec2(0.0, 40.0),
        Align2::CENTER_CENTER,
        title,
        FontId::proportional(18.0),
        TEXT,
    );
    let mut left = center.x - width * 0.5;
    for (count, (_, color)) in counts.into_iter().zip(kinds) {
        if count > 0 {
            let w = width * count as f32 / files.len() as f32;
            let rect =
                Rect::from_min_size(pos2(left, center.y - 17.0), vec2((w - 2.0).max(1.0), 5.0));
            p.rect_filled(rect, 2, color);
            left += w;
        }
    }
    ui.put(
        Rect::from_center_size(center + vec2(0.0, 4.0), vec2(area.width(), 20.0)),
        Label::new(RichText::new(&summary).size(14.0))
            .truncate()
            .halign(Align::Center),
    )
    .on_hover_text(summary);
    ui.painter().text(
        center + vec2(0.0, 39.0),
        Align2::CENTER_CENTER,
        "Select a file to see its diff.",
        FontId::proportional(14.0),
        MUTED,
    );
}

#[cfg(test)]
mod tests;
