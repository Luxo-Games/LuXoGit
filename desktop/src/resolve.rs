//! Synchronized source comparison and an independently editable result.
//! A source line owns a position only while its exact text survives.
mod bars;
mod choice;
mod recovery;
mod rename;
use recovery::Command;
mod sources;
mod toolbar;
use crate::{session::Job, theme::*};
use eframe::egui::*;
use luxogit_core::{ConflictChoice, FileConflict, Repository, Resolution};
use std::{
    io::{Error, Result},
    ops::Range,
    path::PathBuf,
    sync::Arc,
};
use toolbar::Toolbar;

pub enum Action {
    Stay,
    Close,
    Saved(PathBuf),
}

enum Opened {
    Text(Box<Document>),
    File(Box<choice::Chooser>),
    Rename(Box<luxogit_core::RenameConflict>),
    External { reason: String, stages: String },
}

struct Opening {
    job: Job<(PathBuf, Opened)>,
    // Dropping the editor also stops the search between files.
    _lifetime: Arc<()>,
}

pub struct Editor {
    path: PathBuf,
    repo: Arc<Repository>,
    load: Option<Opening>,
    document: Option<Document>,
    choice: Option<choice::Chooser>,
    rename: Option<rename::Review>,
    external_stages: String,
    save: Option<Job<()>>,
    warning: Option<String>,
    recovery: recovery::Recovery,
    confirm: bool,
    base: bool,
}

struct Document {
    input: Arc<Resolution>,
    default_choices: Option<String>,
    comparison: Comparison,
    toolbar: Option<Toolbar>,
    draft: Draft,
    undo: Vec<Draft>,
    redo: Vec<Draft>,
    files: bars::Files,
    sources: sources::Sources,
    result_height: Option<f32>,
}

#[derive(Clone, Debug)]
struct Draft {
    text: String,
    origins: Vec<Origin>,
    // Toggling the only selected line off temporarily empties the draft.
    // Keep its ending policy until the user actually edits the text.
    final_newline: bool,
    crlf: bool,
    chosen: Option<ConflictChoice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Manual,
    Line(usize),
    Combined(usize, usize),
}

impl Origin {
    fn rank(self) -> Option<usize> {
        match self {
            Self::Manual => None,
            Self::Line(i) | Self::Combined(i, _) => Some(i),
        }
    }
}

#[derive(Default)]
struct Comparison {
    lines: Vec<String>,
    rows: Vec<[Option<usize>; 2]>,
    // Differences between the two sources, not Git resolution state.
    blocks: Vec<Hunk>,
}

struct Hunk {
    row: usize,
    // Contiguous source IDs in Current, then Incoming order.
    sides: [Range<usize>; 2],
}

// A bounded longest-common-subsequence alignment gives repeated lines stable
// positions, without matching everything with identical spelling at once.
pub(crate) fn alignment(a: &[&str], b: &[&str]) -> Result<Vec<(usize, usize)>> {
    let n = b.len() + 1;
    let size = (a.len() + 1).saturating_mul(n);
    if size > 6_000_000 || a.len().max(b.len()) > 10_000 {
        return Err(Error::other(
            "This comparison is too large for line choices. Resolve externally.",
        ));
    }
    let mut scores = vec![0u16; size];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let at = i * n + j;
            scores[at] = if a[i] == b[j] {
                1 + scores[at + n + 1]
            } else {
                scores[at + n].max(scores[at + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut pairs = Vec::new();
    while i < a.len() && j < b.len() {
        let at = i * n + j;
        if a[i] == b[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if scores[at + n] >= scores[at + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Ok(pairs)
}

impl Comparison {
    fn new(current: &str, incoming: &str) -> Result<Self> {
        let a = current.lines().collect::<Vec<_>>();
        let b = incoming.lines().collect::<Vec<_>>();
        let mut result = Self::default();
        let (mut i, mut j) = (0, 0);
        for (x, y) in alignment(&a, &b)?.into_iter().chain([(a.len(), b.len())]) {
            // Reserve source IDs in current-then-incoming order even when
            // two changed lines are displayed beside one another.
            let first = result.lines.len();
            result
                .lines
                .extend(a[i..x].iter().chain(&b[j..y]).map(|s| s.to_string()));
            if i != x || j != y {
                let middle = first + (x - i);
                result.blocks.push(Hunk {
                    row: result.rows.len(),
                    sides: [first..middle, middle..result.lines.len()],
                });
            }
            for k in 0..(x - i).max(y - j) {
                result.rows.push([
                    (i + k < x).then_some(first + k),
                    (j + k < y).then_some(first + x - i + k),
                ]);
            }
            if x < a.len() {
                result.rows.push([Some(result.lines.len()); 2]);
                result.lines.push(a[x].to_string());
            }
            i = x + 1;
            j = y + 1;
        }
        Ok(result)
    }

    fn draft(&self, text: String) -> Result<Draft> {
        let result = text.lines().collect::<Vec<_>>();
        let source = self.lines.iter().map(String::as_str).collect::<Vec<_>>();
        let mut origins = vec![Origin::Manual; result.len()];
        for (id, index) in alignment(&source, &result)? {
            origins[index] = Origin::Line(id);
        }
        Ok(Draft {
            crlf: false,
            chosen: None,
            final_newline: text.ends_with('\n'),
            text,
            origins,
        })
    }
}

impl Draft {
    fn edited(&mut self, before: &Self) {
        self.chosen = None;
        self.final_newline = self.text.ends_with('\n');
        let previous = before.text.lines().collect::<Vec<_>>();
        let current = self.text.lines().collect::<Vec<_>>();
        let prefix = previous
            .iter()
            .zip(&current)
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = previous[prefix..]
            .iter()
            .rev()
            .zip(current[prefix..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        self.origins = vec![Origin::Manual; current.len()];
        if let Ok(pairs) = alignment(
            &previous[prefix..previous.len() - suffix],
            &current[prefix..current.len() - suffix],
        ) {
            for (i, j) in pairs {
                self.origins[prefix + j] = before.origins[prefix + i];
            }
        }
        self.origins[..prefix].copy_from_slice(&before.origins[..prefix]);
        self.origins[current.len() - suffix..]
            .copy_from_slice(&before.origins[previous.len() - suffix..]);
    }

    fn toggle(&mut self, source: &Comparison, id: usize) -> usize {
        self.chosen = None;
        let mut lines = self.text.lines().collect::<Vec<_>>();
        let changed = if let Some((at, other)) =
            self.origins
                .iter()
                .enumerate()
                .find_map(|(i, &origin)| match origin {
                    Origin::Combined(a, b) if a == id => Some((i, b)),
                    Origin::Combined(a, b) if b == id => Some((i, a)),
                    _ => None,
                }) {
            self.origins[at] = Origin::Line(other);
            lines[at] = &source.lines[other];
            at
        } else if let Some(at) = self.origins.iter().position(|v| *v == Origin::Line(id)) {
            self.origins.remove(at);
            lines.remove(at);
            at
        } else {
            let at = self
                .origins
                .iter()
                .position(|v| v.rank().is_some_and(|other| other > id))
                .unwrap_or(lines.len());
            self.origins.insert(at, Origin::Line(id));
            lines.insert(at, &source.lines[id]);
            at
        };
        self.text = self.join(&lines);
        changed
    }

    fn join(&self, lines: &[&str]) -> String {
        let mut text = lines.join("\n");
        if !lines.is_empty() && (self.final_newline || lines.last() == Some(&"")) {
            text.push('\n');
        }
        text
    }

    fn choose_hunk(&mut self, source: &Comparison, hunk: &Hunk, side: usize) -> Option<usize> {
        let ids = hunk.sides[0].start..hunk.sides[1].end;
        let chosen = hunk.sides[side].clone();
        let belongs = |origin: &Origin| origin.rank().is_some_and(|id| ids.contains(&id));
        if self
            .origins
            .iter()
            .copied()
            .filter(belongs)
            .eq(chosen.clone().map(Origin::Line))
        {
            return None;
        }

        // Anchor at the first affected source, or the next source if the
        // block is empty. Manual lines never belong to a source selection.
        let at = self
            .origins
            .iter()
            .position(|o| o.rank().is_some_and(|id| id >= ids.start))
            .unwrap_or(self.origins.len());
        let mut rows = self
            .origins
            .iter()
            .copied()
            .zip(self.text.lines())
            .filter(|(origin, _)| !belongs(origin))
            .collect::<Vec<_>>();
        rows.splice(
            at..at,
            chosen.map(|id| (Origin::Line(id), source.lines[id].as_str())),
        );
        let (origins, lines): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        self.text = self.join(&lines);
        self.origins = origins;
        self.chosen = None;
        Some(at)
    }
}

impl Document {
    fn new(input: Resolution, files: bars::Files) -> Result<Self> {
        let crlf = input.draft.contains("\r\n");
        let text = input.draft.replace("\r\n", "\n");
        if text.contains('\r')
            || (crlf && input.draft.matches('\n').count() != input.draft.matches("\r\n").count())
        {
            return Err(Error::other(
                "Mixed line endings. Resolve this file externally.",
            ));
        }
        let comparison = Comparison::new(&input.current, &input.incoming)?;
        let mut draft = comparison.draft(text)?;
        let from_markers = input.base.is_some() && input.disk_text() != input.draft;
        if from_markers && draft.text.is_empty() {
            // Git can normalize the staged blob and insert a newline before
            // the closing marker. Only the blob tells us how the file ends.
            draft.crlf = input.disk_text().contains("\r\n");
            draft.final_newline = input.incoming.ends_with('\n');
        } else {
            draft.crlf = crlf;
        }
        let toolbar = input
            .base
            .as_deref()
            .and_then(|base| Toolbar::new(&comparison, base, &input.current, &input.incoming));
        if let Some(toolbar) = &toolbar {
            toolbar.restore(&mut draft);
        }
        // Only a draft built from markers has implicit choices. An unmarked
        // file may already contain the user's resolution, and add/add has
        // explicit choice controls. Keep the hint through edits as other
        // conflicts in the same file may still have the defaults.
        let default_choices = from_markers.then(|| {
            let [current, incoming] = bars::captions(input.operation);
            format!(
                "The draft starts with {current} in each conflict. Review {incoming} before saving."
            )
        });
        Ok(Self {
            input: Arc::new(input),
            default_choices,
            comparison,
            toolbar,
            draft,
            undo: Vec::new(),
            redo: Vec::new(),
            files,
            sources: Default::default(),
            result_height: None,
        })
    }

    fn result(&self) -> String {
        if self.draft.crlf {
            self.draft.text.replace('\n', "\r\n")
        } else {
            self.draft.text.clone()
        }
    }

    fn remember(&mut self, before: Draft) {
        if self.undo.len() >= 64 {
            self.undo.remove(0);
        }
        self.undo.push(before);
        self.redo.clear();
    }

    fn history(&mut self, redo: bool) {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if let Some(draft) = from.pop() {
            to.push(std::mem::replace(&mut self.draft, draft));
        }
    }

    fn saved(&self) -> bool {
        self.files.saved && self.result() == self.input.draft
    }

    fn choose_addition(&mut self, side: ConflictChoice) {
        let incoming = side == ConflictChoice::Incoming;
        let source = if incoming {
            &self.input.incoming
        } else {
            &self.input.current
        };
        let next = Draft {
            text: source.replace("\r\n", "\n"),
            final_newline: source.ends_with('\n'),
            crlf: self.draft.crlf,
            origins: self
                .comparison
                .rows
                .iter()
                .filter_map(|row| row[usize::from(incoming)].map(Origin::Line))
                .collect(),
            chosen: Some(side),
        };
        let before = std::mem::replace(&mut self.draft, next);
        self.remember(before);
    }

    fn blocker(&self) -> Option<&'static str> {
        if self.input.base.is_none()
            && !self.files.saved
            && self.draft.chosen.is_none()
            && self.result() == self.input.draft
        {
            return Some("Both sides added this file. Choose a version or edit the result.");
        }
        if self
            .toolbar
            .as_ref()
            .is_some_and(|t| t.duplicate(&self.draft))
        {
            return Some("Two items keys. Combine them or edit the toolbar before saving.");
        }
        if self.input.has_conflict_markers(&self.draft.text) {
            return Some("Remove conflict markers before saving.");
        }
        None
    }

    fn panes(
        &mut self,
        ui: &mut Ui,
        path: &std::path::Path,
        base: &mut bool,
        warning: Option<&str>,
        notice: Option<&str>,
    ) -> Command {
        use crate::workspace::{Side, split};
        let area = bars::rail(ui, ui.max_rect(), self, path);
        let short = area.height() < 465.;
        let (header, rest) = area.split_top_bottom_at_y(area.top() + if short { 38. } else { 50. });
        bars::header(ui, header, path, self, base);
        let (mut center, footer) =
            rest.split_top_bottom_at_y(rest.bottom() - if short { 43. } else { 54. });
        if let Some(message) = warning.or(self.default_choices.as_deref()) {
            let height = ui
                .painter()
                .layout(
                    message.into(),
                    FontId::proportional(13.),
                    AMBER,
                    (area.width() - 32.).max(60.),
                )
                .size()
                .y
                + 14.;
            let (banner, rest) =
                center.split_top_bottom_at_y(center.top() + height.min(center.height() * 0.22));
            let mut notice =
                crate::workspace::pane(ui, banner.shrink2(vec2(12., 3.)), "resolution notice");
            ScrollArea::vertical()
                .min_scrolled_height(0.)
                .show(&mut notice, |ui| {
                    ui.add(Label::new(RichText::new(message).size(13.).color(AMBER)).wrap());
                });
            center = rest;
        }
        if *base {
            let count = self
                .input
                .base
                .as_deref()
                .map_or(1, |s| s.lines().count())
                .clamp(1, 6);
            let height = (count as f32 * 23. + 16.).min(center.height() * 0.25);
            let (ancestor, rest) = center.split_top_bottom_at_y(center.top() + height);
            sources::ancestor(ui, ancestor, self.input.base.as_deref());
            center = rest;
        }
        let title = if area.width() < 632. {
            44.
        } else if short {
            31.
        } else {
            40.
        };
        let (labels, pair) = center.split_top_bottom_at_y(center.top() + title);
        bars::sides(ui, labels, self);
        let strip = if short { 37. } else { 45. };
        let available = (pair.height() - strip).max(0.);
        // The split reserves one point between the source and result panes.
        let wanted =
            (sources::wanted_height(&self.comparison, pair.width()) + 1.).min(available * 0.55);
        let mut size = self.result_height.unwrap_or(available - wanted + strip);
        let before = size;
        let (sources, merged) = split(
            ui,
            "Merged file height",
            pair,
            Side::Bottom,
            &mut size,
            strip + available.min(160.) * 0.5,
            available.min(160.) * 0.5,
        );
        if size != before {
            self.result_height = Some(size);
        }
        let selected = sources::inputs(ui, sources, self);
        let (actions, result) = merged.split_top_bottom_at_y(merged.top() + strip);
        bars::actions(ui, actions, self, selected);
        if result.is_positive() {
            sources::result(ui, result, self);
        }
        bars::footer(ui, footer, self, notice)
    }
}

// Consume shortcut events before TextEdit handles them, so typed edits and
// source choices always share one history (including while the box has focus).
fn history_keys(input: &mut InputState) -> (bool, bool) {
    for modifier in [Modifiers::COMMAND, Modifiers::CTRL] {
        if input.consume_key(modifier | Modifiers::SHIFT, Key::Z)
            || input.consume_key(modifier, Key::Y)
        {
            return (false, true);
        }
        if input.consume_key(modifier, Key::Z) {
            return (true, false);
        }
    }
    (false, false)
}

impl Editor {
    pub fn new(ctx: &Context, repo: &Arc<Repository>, path: PathBuf) -> Self {
        Self::first(ctx, repo, vec![path]).expect("one conflict path")
    }

    /// Probe actual unmerged paths in Git order with the same checks as a
    /// manual open. A binary or deleted first file needn't block text work.
    pub fn first(ctx: &Context, repo: &Arc<Repository>, paths: Vec<PathBuf>) -> Option<Self> {
        let path = paths.first()?.clone();
        let worker = repo.clone();
        let lifetime = Arc::new(());
        let alive = Arc::downgrade(&lifetime);
        let job = Job::spawn(ctx, move || {
            let first = paths[0].clone();
            let count = paths.len();
            let mut first_error = None;
            let mut whole = None;
            for file in paths {
                if alive.upgrade().is_none() {
                    return Err(Error::other("Editor closed."));
                }
                let loaded = worker
                    .resolution(&file)
                    .and_then(|input| Document::new(input, bars::Files::read(&worker, &file)));
                match loaded {
                    Ok(doc) => return Ok((file, Opened::Text(Box::new(doc)))),
                    Err(_) if whole.is_some() => continue,
                    Err(error) => match worker.file_conflict(&file) {
                        Ok(input) => {
                            let chooser = choice::Chooser::new(input, &file);
                            whole = Some((file, Opened::File(Box::new(chooser))));
                        }
                        Err(reason) => {
                            if let Ok(input) = worker.rename_conflict(&file) {
                                whole = Some((file, Opened::Rename(Box::new(input))));
                                continue;
                            }
                            first_error.get_or_insert_with(|| {
                                if error.to_string() == reason.to_string() {
                                    error.to_string()
                                } else {
                                    format!("{error}\n{reason}")
                                }
                            });
                        }
                    },
                }
            }
            if let Some(result) = whole {
                return Ok(result);
            }
            let error = first_error.expect("at least one conflict");
            let reason = if count == 1 {
                error
            } else {
                format!(
                    "These {count} conflicts need external resolution. The first file could not be opened.\n{error}"
                )
            };
            let stages = worker.unmerged_details().unwrap_or_default();
            Ok((first, Opened::External { reason, stages }))
        });
        Some(Self {
            path,
            repo: repo.clone(),
            load: Some(Opening {
                job,
                _lifetime: lifetime,
            }),
            document: None,
            choice: None,
            rename: None,
            external_stages: String::new(),
            save: None,
            warning: None,
            recovery: Default::default(),
            confirm: false,
            base: false,
        })
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn dirty(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|doc| doc.result() != doc.input.draft)
    }

    pub fn saving(&self) -> bool {
        self.save.is_some()
            || self.recovery.busy().is_some()
            || self.choice.as_ref().is_some_and(choice::Chooser::exporting)
    }

    pub fn show(&mut self, ui: &mut Ui) -> Action {
        if let Some(result) = self.load.as_ref().and_then(|load| load.job.poll()) {
            self.load = None;
            match result {
                Ok((path, opened)) => {
                    self.path = path;
                    match opened {
                        Opened::External { reason, stages } => {
                            self.warning = Some(reason);
                            self.external_stages = stages;
                        }
                        Opened::Text(doc) => self.document = Some(*doc),
                        Opened::File(chooser) => self.choice = Some(*chooser),
                        Opened::Rename(input) => self.rename = Some(rename::Review::new(*input)),
                    }
                }
                Err(error) => self.warning = Some(error.to_string()),
            }
        }
        if let Some(result) = self.save.as_ref().and_then(Job::poll) {
            self.save = None;
            match result {
                Ok(()) => {
                    if let Some(review) = &self.rename {
                        return Action::Saved(review.destination().to_owned());
                    }
                    return Action::Saved(self.path.clone());
                }
                Err(error) => {
                    self.warning = Some(if self.choice.is_some() || self.rename.is_some() {
                        format!("Save failed. Your selection is still here. {error}")
                    } else {
                        format!("Save failed. Your draft is still open. {error}")
                    })
                }
            }
        }
        self.recovery.poll(&mut self.warning);
        if let Some(chooser) = &mut self.choice {
            chooser.poll();
            if chooser.exporting() {
                ui.spinner();
                ui.label("Exporting version…");
                return Action::Stay;
            }
        }
        if self.saving() {
            ui.spinner();
            ui.label(self.recovery.busy().unwrap_or("Saving result…"));
            return Action::Stay;
        }
        let mut close = !self.recovery.reviewing()
            && !Popup::is_any_open(ui.ctx())
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        if let Some(review) = &mut self.rename {
            return match review.show(ui, self.warning.as_deref(), close) {
                rename::Command::Stay => Action::Stay,
                rename::Command::Close => Action::Close,
                rename::Command::Reload => {
                    *self = Self::new(ui.ctx(), &self.repo, self.path.clone());
                    Action::Stay
                }
                rename::Command::Save(target, content) => {
                    let repo = self.repo.clone();
                    let input = review.input.clone();
                    self.save = Some(Job::spawn(ui.ctx(), move || {
                        repo.save_rename_conflict(&input, target, content)
                    }));
                    Action::Stay
                }
            };
        }
        if let Some(chooser) = &mut self.choice {
            return chooser.show(
                ui,
                &self.repo,
                &self.path,
                close,
                self.warning.as_deref(),
                &mut self.save,
            );
        }
        let Some(doc) = &mut self.document else {
            let area = ui.available_rect_before_wrap().shrink(16.);
            let mut panel = crate::workspace::pane(ui, area, "conflict opening");
            ScrollArea::vertical().show(&mut panel, |ui| {
                ui.set_max_width(580.);
                ui.spacing_mut().item_spacing.y = 10.;
                ui.horizontal_wrapped(|ui| {
                    close |= ui.button("Back to Changes").clicked();
                    if self.load.is_some() {
                        ui.spinner();
                        ui.label("Opening conflict…");
                    } else if let Some(full) = self.repo.root.join(&self.path).to_str()
                        && ui.button("Copy path")
                            .on_hover_text("Copy full working file path")
                            .clicked()
                    {
                        ui.ctx().copy_text(full.to_owned());
                    }
                });
                if let Some(error) = &self.warning {
                    ui.separator();
                    ui.label(RichText::new("Could not safely open this conflict").font(bold(17.)));
                    ui.monospace(self.path.to_string_lossy().as_ref());
                    ui.colored_label(AMBER, error);
                    ui.label("Resolve and stage this path in an external tool. Refresh Changes to review the result or choose another conflict.");
                    if !self.external_stages.is_empty(){
                        ui.separator();
                        ui.horizontal_wrapped(|ui|{
                            ui.label(RichText::new("Unmerged paths at opening").font(bold(14.)));
                            if ui.button("Copy details").clicked(){
                                ui.ctx().copy_text(self.external_stages.clone());
                            }
                        });
                        ui.add(Label::new(RichText::new(self.external_stages.lines().take(30).collect::<Vec<_>>().join("\n")).monospace().size(12.)).wrap().selectable(true));
                        if self.external_stages.lines().nth(30).is_some(){
                            ui.colored_label(MUTED,"Showing the first 30 lines. Copy details includes every unmerged path.");
                        }
                    }
                }
            });
            return if close { Action::Close } else { Action::Stay };
        };
        let mut surface = ui.new_child(
            UiBuilder::new()
                .id_salt(("resolve", &self.repo.root, &self.path))
                .max_rect(ui.available_rect_before_wrap()),
        );
        if self.confirm || self.recovery.reviewing() {
            surface.disable();
        }
        let command = doc.panes(
            &mut surface,
            &self.path,
            &mut self.base,
            self.warning.as_deref(),
            self.recovery.notice(ui.ctx()),
        );
        if self.recovery.confirm(ui, doc, &mut self.warning) {
            return Action::Stay;
        }
        if self.confirm && close {
            self.confirm = false;
            return Action::Stay;
        }
        if matches!(command, Command::Back) || close {
            if doc.result() == doc.input.draft {
                return Action::Close;
            }
            self.confirm = true;
        }
        if self.confirm {
            let response = Modal::new(surface.id().with("discard")).show(ui.ctx(), |ui| {
                ui.set_width(320.);
                ui.heading("Discard unsaved edits?");
                ui.label("The working copy and staged files will stay as they are.");
                ui.horizontal(|ui| {
                    if ui.button("Keep editing").clicked() {
                        ui.close();
                    }
                    ui.button(RichText::new("Discard edits").color(CORAL))
                        .clicked()
                })
                .inner
            });
            if response.inner {
                return Action::Close;
            }
            if response.should_close() {
                self.confirm = false;
            }
            return Action::Stay;
        }
        if matches!(command, Command::Save) && doc.blocker().is_none() {
            self.recovery.notice = None;
            self.warning = None;
            let repo = self.repo.clone();
            let input = doc.input.clone();
            let draft = doc.result();
            self.save = Some(Job::spawn(ui.ctx(), move || {
                repo.save_resolution(&input, &draft)
            }));
            ui.ctx().request_repaint();
        } else {
            self.recovery
                .request(ui.ctx(), command, doc, &self.repo, &self.path);
        }
        Action::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_consumes_ctrl_z_and_redo_before_text_edit() {
        for (modifiers, key, expected) in [
            (Modifiers::CTRL, Key::Z, (true, false)),
            (Modifiers::COMMAND, Key::Z, (true, false)),
            (
                Modifiers::COMMAND | Modifiers::MAC_CMD,
                Key::Z,
                (true, false),
            ),
            (
                Modifiers::COMMAND | Modifiers::MAC_CMD | Modifiers::SHIFT,
                Key::Z,
                (false, true),
            ),
            (Modifiers::CTRL | Modifiers::SHIFT, Key::Z, (false, true)),
            (Modifiers::CTRL, Key::Y, (false, true)),
        ] {
            let ctx = Context::default();
            let input = RawInput {
                events: vec![Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                assert_eq!(ctx.input_mut(history_keys), expected);
                assert_eq!(ctx.input_mut(history_keys), (false, false));
            });
        }
    }

    #[test]
    fn replacing_the_only_line_preserves_the_final_newline_choice() {
        for (suffix, incoming_suffix) in [("", ""), ("\n", "\n"), ("", "\n"), ("\n", "")] {
            let left = format!("ours{suffix}");
            let right = format!("theirs{incoming_suffix}");
            let compare = Comparison::new(&left, &right).unwrap();
            let mut draft = compare.draft(left).unwrap();
            draft.toggle(&compare, 0);
            assert!(draft.text.is_empty());
            draft.toggle(&compare, 1);
            assert_eq!(draft.text, format!("theirs{suffix}"));
            let before = draft.clone();
            draft.text = "custom".to_string();
            draft.edited(&before);
            draft.toggle(&compare, 0);
            assert_eq!(draft.text, "custom\nours");
        }
    }

    #[test]
    fn hunk_replaces_only_its_source_lines_and_can_be_refined() {
        let current = "a\na\ncommon\nkeep this\n";
        let source = Comparison::new(current, "b\nb\nb\ncommon\nkeep that\n").unwrap();
        let hunk = &source.blocks[0];
        let mut draft = source.draft("a\na\ncommon\nkeep that\n".into()).unwrap();
        let before = draft.clone();
        draft.text = "a\nmanual\na\ncommon\nkeep that\n".into();
        draft.edited(&before);
        assert_eq!(draft.choose_hunk(&source, hunk, 0), None);
        assert_eq!(draft.text, "a\nmanual\na\ncommon\nkeep that\n");
        assert_eq!(draft.choose_hunk(&source, hunk, 1), Some(0));
        assert_eq!(draft.text, "b\nb\nb\nmanual\ncommon\nkeep that\n");
        draft.toggle(&source, 3);
        assert_eq!(draft.text, "b\nb\nmanual\ncommon\nkeep that\n");
        draft.toggle(&source, 0);
        assert_eq!(draft.text, "a\nb\nb\nmanual\ncommon\nkeep that\n");
        draft.choose_hunk(&source, hunk, 0);
        assert_eq!(draft.text, "a\na\nmanual\ncommon\nkeep that\n");
    }

    #[test]
    fn hunk_can_take_an_empty_side_and_restore_at_the_original_boundary() {
        for suffix in ["", "\n"] {
            let current = format!("head\nold\nold\nend{suffix}");
            let incoming = format!("head\nend{suffix}");
            for (left, right, remove) in [(&current, &incoming, 1), (&incoming, &current, 0)] {
                let source = Comparison::new(left, right).unwrap();
                let hunk = &source.blocks[0];
                let mut draft = source.draft(current.clone()).unwrap();
                assert_eq!(draft.choose_hunk(&source, hunk, remove), Some(1));
                assert_eq!(draft.text, incoming);
                assert_eq!(draft.choose_hunk(&source, hunk, remove), None);
                assert_eq!(draft.choose_hunk(&source, hunk, 1 - remove), Some(1));
                assert_eq!(draft.text, current);
            }
        }
    }

    #[test]
    fn line_choices_keep_manual_edits_and_blank_lines() {
        let compare = Comparison::new(
            "header\nPrint\n\ncompact = false\n",
            "header\nShare\n\ncompact = false\n",
        )
        .unwrap();
        let mut draft = compare
            .draft("header\nPrint\n\ncompact = false\n".into())
            .unwrap();
        draft.toggle(&compare, 2);
        assert_eq!(draft.text, "header\nPrint\nShare\n\ncompact = false\n");
        let before = draft.clone();
        draft.text = "header\nCustom\nShare\n\ncompact = true\n".into();
        draft.edited(&before);
        assert!(!draft.origins.contains(&Origin::Line(1)));
        draft.toggle(&compare, 1);
        assert_eq!(
            draft.text,
            "header\nCustom\nPrint\nShare\n\ncompact = true\n"
        );
    }
}
