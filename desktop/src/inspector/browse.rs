//! A read-only stack over the inspector. Opening an older path or a blame
//! patch preserves its caller's revision, filter, selection and scroll state.
use super::*;
use luxogit_core::explore::{Attribution, FileHistory, FileRevision, TreeEntry};

#[cfg(test)]
pub(crate) type HistoryReader = dyn Fn(
        &Repository,
        &str,
        &std::path::Path,
        &std::sync::atomic::AtomicBool,
    ) -> io::Result<FileHistory>
    + Send
    + Sync;

#[derive(Clone)]
struct File {
    id: String,
    path: PathBuf,
}

impl Inspector {
    pub(crate) fn take_browser(&mut self, ctx: &Context) -> Option<Browser> {
        if !std::mem::take(&mut self.browse) {
            return None;
        }
        let repo = self.view.repo.clone();
        let id = self.commit.id.clone();
        let current = match (&self.view.files, &self.view.patch) {
            (Read::Ready(Ok(files)), Some(patch)) => {
                let change = &files[patch.index];
                let rev = if change.status == 'D' {
                    self.commit.parents.get(self.parent)
                } else {
                    Some(&id)
                };
                rev.map(|rev| File {
                    id: rev.clone(),
                    path: change.path.clone(),
                })
            }
            _ => None,
        };
        let revision = id.clone();
        Some(Browser {
            revision,
            current,
            reads: self.view.reads.clone(),
            files: Read::Loading(Job::spawn(ctx, move || repo.tracked_files(&id))),
            needle: String::new(),
            rows: None,
            stack: vec![],
        })
    }
}

pub(crate) struct Browser {
    revision: String,
    current: Option<File>,
    reads: Reads,
    files: Read<Vec<TreeEntry>>,
    needle: String,
    rows: Option<Vec<usize>>,
    stack: Vec<Page>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Snapshot,
    History,
    Blame,
    Patch,
}

enum Content {
    Text(Vec<String>),
    Picture(TextureHandle),
    Binary(usize),
}

struct Blame {
    rows: Vec<String>,
    runs: Vec<Attribution>,
    shallow: bool,
}

struct Page {
    find: crate::document_find::Find,
    file: File,
    tab: Tab,
    snapshot: Option<Read<Content>>,
    history: Option<Read<FileHistory>>,
    blame: Option<Read<Blame>>,
    selected_line: Option<usize>,
    comparison: Option<Read<(Diff, Change)>>,
    patch: Option<Box<Patch>>,
    structural: bool,
}

impl Browser {
    /// Returns true while the modal stays open.
    pub(crate) fn show(&mut self, ctx: &Context, repo: &Arc<Repository>) -> bool {
        let id = Id::new(("snapshot browser", &repo.root, &self.revision));
        let result = Modal::new(id)
            .frame(crate::branches::visuals::menu_frame().inner_margin(15))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 64.).clamp(240., 1050.));
                ui.set_height((ctx.content_rect().height() - 80.).clamp(165., 730.));
                ui.horizontal(|ui| {
                    if !self.stack.is_empty() && ui.button("‹ Back").clicked() {
                        self.stack.pop();
                    }
                    let rev = self.stack.last().map_or(&self.revision, |p| &p.file.id);
                    ui.label(RichText::new("Repository").font(bold(17.)));
                    ui.monospace(&rev[..8]).on_hover_text(rev);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Done").clicked() {
                            ui.close();
                        }
                    });
                });
                ui.separator();
                let page_id = self
                    .stack
                    .last()
                    .map(|p| ui.id().with((&p.file.id, &p.file.path)));
                let next = ui
                    .push_id((self.stack.len(), page_id), |ui| {
                        if let Some(page) = self.stack.last_mut() {
                            page.show(ui, repo, &self.reads)
                        } else {
                            self.tree(ui)
                        }
                    })
                    .inner;
                if let Some((file, tab)) = next {
                    self.stack.push(Page::new(file, tab));
                }
            });
        !result.should_close()
    }

    fn tree(&mut self, ui: &mut Ui) -> Option<(File, Tab)> {
        let mut next = None;
        if let Some(file) = &self.current {
            ui.horizontal_wrapped(|ui| {
                if ui.button("File history").clicked() {
                    next = Some((file.clone(), Tab::History));
                }
                if ui.button("Blame").clicked() {
                    next = Some((file.clone(), Tab::Blame));
                }
                ui.add(
                    Label::new(format!("{}   {}", &file.id[..8], file.path.display())).truncate(),
                );
            });
        }
        let changed = ui
            .add(
                TextEdit::singleline(&mut self.needle)
                    .desired_width(f32::INFINITY)
                    .hint_text("Filter all tracked paths"),
            )
            .changed();
        let Some(files) = self.files.show(ui) else {
            return next;
        };
        if self.rows.is_none() || changed {
            let query = self.needle.to_lowercase().replace('\\', "/");
            self.rows = Some(
                files
                    .iter()
                    .enumerate()
                    .filter_map(|(i, file)| {
                        (query.is_empty()
                            || file.path.to_string_lossy().to_lowercase().contains(&query))
                        .then_some(i)
                    })
                    .collect(),
            );
        }
        let rows = self.rows.as_ref().unwrap();
        ui.colored_label(
            MUTED,
            format!(
                "{} of {} tracked {}",
                rows.len(),
                files.len(),
                if files.len() == 1 { "path" } else { "paths" }
            ),
        );
        ScrollArea::vertical().id_salt("tracked paths").show_rows(
            ui,
            24.,
            rows.len(),
            |ui, range| {
                for i in range {
                    let entry = &files[rows[i]];
                    let path = entry.path.display().to_string();
                    let metadata = match entry.size {
                        Some(n) => format!("{n} bytes"),
                        None if entry.is_submodule() => "Submodule".into(),
                        None => "Unavailable locally".into(),
                    };
                    let hover = format!("{path}\n{metadata} · {}\n{}", entry.mode, entry.id);
                    let label = if entry.size.is_none() {
                        format!("{metadata} · {path}")
                    } else {
                        path
                    };
                    let hit = ui
                        .add_sized(
                            [ui.available_width(), 24.],
                            Label::new(label)
                                .truncate()
                                .halign(Align::Min)
                                .sense(Sense::click()),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(hover);
                    if hit.clicked() {
                        next = Some((
                            File {
                                id: self.revision.clone(),
                                path: entry.path.clone(),
                            },
                            if entry.is_submodule() {
                                Tab::History
                            } else {
                                Tab::Snapshot
                            },
                        ));
                    }
                }
            },
        );
        next
    }
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

impl Page {
    fn new(file: File, tab: Tab) -> Self {
        Self {
            file,
            tab,
            snapshot: None,
            history: None,
            blame: None,
            comparison: None,
            patch: None,
            selected_line: None,
            structural: false,
            find: Default::default(),
        }
    }

    fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>, reads: &Reads) -> Option<(File, Tab)> {
        let path = self.file.path.display().to_string();
        ui.add(Label::new(RichText::new(&path).color(TEAL)).truncate())
            .on_hover_text(path);
        if self.tab == Tab::Patch {
            self.show_patch(ui, repo);
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Snapshot, "Snapshot");
            ui.selectable_value(&mut self.tab, Tab::History, "File history");
            ui.selectable_value(&mut self.tab, Tab::Blame, "Blame");
        });
        let file = &self.file;
        match self.tab {
            Tab::Snapshot => {
                let snapshot = self.snapshot.get_or_insert_with(|| {
                    let (file, repo, ctx) = (file.clone(), repo.clone(), ui.ctx().clone());
                    Read::Loading(Job::spawn(ui.ctx(), move || {
                        let bytes = repo.snapshot_bytes(&file.id, &file.path)?;
                        if let Some(texture) = images::decode(&ctx, &bytes) {
                            Ok(Content::Picture(texture))
                        } else if let Ok(text) = std::str::from_utf8(&bytes)
                            && !text.contains('\0')
                        {
                            if bytes.len() > 512 * 1024 {
                                return Err(io::Error::other(
                                    "This text exceeds the 512 KiB viewer limit.",
                                ));
                            }
                            Ok(Content::Text(lines(text)))
                        } else {
                            Ok(Content::Binary(bytes.len()))
                        }
                    }))
                });
                match snapshot.show(ui)? {
                    Content::Text(rows) => {
                        if rows.is_empty() {
                            ui.colored_label(MUTED, "Empty file");
                        }
                        ScrollArea::both().id_salt("snapshot").show_rows(
                            ui,
                            20.,
                            rows.len(),
                            |ui, range| {
                                for i in range {
                                    ui.add_sized(
                                        [0., 20.],
                                        Label::new(
                                            RichText::new(format!("{:>5}   {}", i + 1, rows[i]))
                                                .monospace(),
                                        )
                                        .extend(),
                                    );
                                }
                            },
                        );
                    }
                    Content::Picture(texture) => {
                        let [w, h] = texture.size();
                        ui.colored_label(MUTED, format!("{w} × {h}"));
                        ScrollArea::both().show(ui, |ui| {
                            ui.image(texture);
                        });
                    }
                    Content::Binary(size) => {
                        ui.colored_label(MUTED, format!("Binary or non-UTF-8 file · {size} bytes"));
                    }
                }
                None
            }
            Tab::History => {
                let history = self.history.get_or_insert_with(|| {
                    let (file, repo) = (file.clone(), repo.clone());
                    #[cfg(test)]
                    let reader = reads.history_reader.clone();
                    // The page owns cancellation. Keep its result while a
                    // nested snapshot or patch is on top of it in the stack.
                    Read::Loading(reads.history.submit(ui.ctx(), move |cancel| {
                        #[cfg(test)]
                        if let Some(reader) = reader {
                            return reader(&repo, &file.id, &file.path, cancel);
                        }
                        repo.file_history_cancellable(&file.id, &file.path, cancel)
                    }))
                });
                let history = history.show(ui)?;
                if let Some(reason) = &history.warning {
                    ui.colored_label(AMBER, reason);
                }
                revisions(ui, &history.revisions)
            }
            Tab::Blame => {
                let blame = self.blame.get_or_insert_with(|| {
                    let (file, repo) = (file.clone(), repo.clone());
                    Read::Loading(Job::spawn(ui.ctx(), move || {
                        let (text, runs) = repo.file_blame(&file.id, &file.path)?;
                        Ok(Blame {
                            rows: lines(&text),
                            shallow: runs.iter().any(|r| r.shallow),
                            runs,
                        })
                    }))
                });
                let data = blame.show(ui)?;
                attribution(ui, data, &mut self.selected_line)
            }
            Tab::Patch => unreachable!(),
        }
    }

    fn show_patch(&mut self, ui: &mut Ui, repo: &Arc<Repository>) {
        self.find.shortcuts(ui.ctx(), true);
        let comparison = self.comparison.get_or_insert_with(|| {
            let (file, repo) = (self.file.clone(), repo.clone());
            Read::Loading(Job::spawn(ui.ctx(), move || {
                repo.file_diff(&file.id, &file.path)
            }))
        });
        let Some((diff, change)) = comparison.show(ui) else {
            return;
        };
        let id = ui.id().with(diff);
        let patch = self.patch.get_or_insert_with(|| {
            Box::new(Patch::load(
                ui.ctx(),
                repo,
                diff,
                0,
                change,
                id,
                &Reads::default(),
            ))
        });
        patch.show(
            ui,
            change,
            id,
            PatchOptions {
                expanded: true,
                can_open: false,
                structural: &mut self.structural,
                find: &mut self.find,
            },
        );
    }
}

fn revisions(ui: &mut Ui, rows: &[FileRevision]) -> Option<(File, Tab)> {
    let mut next = None;
    let noun = if rows.len() == 1 { "change" } else { "changes" };
    ui.colored_label(MUTED, format!("{} {noun} · following renames", rows.len()));
    ScrollArea::vertical()
        .id_salt("file history")
        .show_rows(ui, 32., rows.len(), |ui, range| {
            for i in range {
                let r = &rows[i];
                let change = &r.change;
                let file = || File {
                    id: r.id.clone(),
                    path: change.path.clone(),
                };
                ui.horizontal(|ui| {
                    ui.set_min_height(32.);
                    if ui.button("Patch").clicked() {
                        next = Some((file(), Tab::Patch));
                    }
                    if change.status != 'D' && ui.button("Open").clicked() {
                        next = Some((file(), Tab::Snapshot));
                    }
                    let from = change
                        .from
                        .as_ref()
                        .map(|p| format!("{} → ", p.display()))
                        .unwrap_or_default();
                    let summary = format!(
                        "{}   {}   {}   {from}{}   ·   {}   ·   {}",
                        &r.id[..8],
                        r.date.get(..10).unwrap_or(&r.date),
                        change.status,
                        change.path.display(),
                        r.author,
                        r.subject
                    );
                    ui.add(Label::new(&summary).truncate())
                        .on_hover_text(format!("{summary}\n{}", r.id));
                });
            }
        });
    next
}

fn attribution(
    ui: &mut Ui,
    Blame {
        rows,
        runs,
        shallow,
    }: &Blame,
    selected: &mut Option<usize>,
) -> Option<(File, Tab)> {
    if rows.is_empty() {
        ui.colored_label(MUTED, "No lines to annotate.");
        return None;
    }
    if *shallow {
        ui.colored_label(
            AMBER,
            "Blame cannot verify the marked lines in this shallow clone. Run git fetch --deepen=1 and refresh history.",
        );
    }
    let origin = |line: usize| &runs[runs.partition_point(|r| r.first <= line + 1) - 1];
    let mut next = None;
    if let Some(line) = *selected
        && origin(line).shallow
    {
        ui.colored_label(
            MUTED,
            format!("Line {} · Last change unknown at this boundary.", line + 1),
        );
    } else if let Some(line) = *selected {
        let r = origin(line);
        ui.horizontal(|ui| {
            if ui.button("Open patch").clicked() {
                next = Some((
                    File {
                        id: r.id.clone(),
                        path: r.path.clone(),
                    },
                    Tab::Patch,
                ));
            }
            let title = format!(
                "Line {} · {} · {} · {}",
                line + 1,
                r.author,
                &r.id[..8],
                r.summary
            );
            ui.add(Label::new(&title).truncate()).on_hover_text(format!(
                "{title}\n{}\n{}",
                r.id,
                r.path.display()
            ));
        });
    } else {
        ui.colored_label(MUTED, "Select a line to inspect its last change.");
    }
    ScrollArea::both()
        .id_salt("blame")
        .show_rows(ui, 28., rows.len(), |ui, range| {
            for i in range {
                let r = origin(i);
                let (id, author, hover) = if r.shallow {
                    ("Shallow", "Unknown", format!("History stops at {}", r.id))
                } else {
                    (
                        &r.id[..8],
                        r.author.as_str(),
                        format!("{} · {}\n{}", r.author, r.summary, r.id),
                    )
                };
                let line = format!("{:>5}   {id:<8}   {author:<18.18}   {}", i + 1, rows[i]);
                if ui
                    .add(
                        Button::selectable(*selected == Some(i), RichText::new(line).monospace())
                            .wrap_mode(TextWrapMode::Extend)
                            .min_size(vec2(0., 28.)),
                    )
                    .on_hover_text(hover)
                    .clicked()
                {
                    *selected = Some(i);
                }
            }
        });
    next
}
