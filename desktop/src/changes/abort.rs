//! Pin the status the user reviewed. Export only through the same bounded
//! readers as the conflict editor and file viewer, never through raw paths.
use super::*;
use std::collections::BTreeSet;
use std::io::{self, Error, Write as _};

#[derive(Default)]
pub(super) struct Review {
    snapshot: Option<Arc<WorkingChanges>>,
    rows: Vec<(PathBuf, &'static str, Color32)>,
    untracked: usize,
    job: Option<Job<PathBuf>>,
    result: Option<io::Result<PathBuf>>,
}

impl Review {
    pub(super) fn poll(&mut self) {
        if let Some(result) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            self.result = Some(result);
        }
    }
}

fn untracked(file: &WorkingFile) -> bool {
    file.staged.is_none() && file.unstaged == Some('?')
}

fn state(file: &WorkingFile, saved: bool) -> (&'static str, Color32) {
    if untracked(file) {
        ("Untracked · excluded", MUTED)
    } else if file.unstaged == Some('?') {
        ("Deletion · new file excluded", AMBER)
    } else if saved && file.unmerged {
        ("Saved · not staged", AMBER)
    } else if file.unmerged {
        ("Unresolved", CORAL)
    } else if file.staged.is_some() && file.unstaged.is_some() {
        (
            if saved {
                "Resolution · partial"
            } else {
                "Staged + disk edits"
            },
            AMBER,
        )
    } else if file.staged.is_some() {
        (if saved { "Staged resolution" } else { "Staged" }, TEAL)
    } else {
        (
            if saved {
                "Unstaged resolution"
            } else {
                "Unstaged"
            },
            AMBER,
        )
    }
}

impl Changes {
    pub fn exporting(&self) -> bool {
        self.abort_review.job.is_some()
    }

    pub(super) fn review_abort(&mut self) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let mut saved: BTreeSet<_> = self.saved.iter().collect();
        let mut rows = vec![];
        let mut excluded = vec![];
        for file in &snapshot.files {
            let (label, color) = state(file, saved.remove(&file.path));
            let group = if untracked(file) {
                &mut excluded
            } else {
                &mut rows
            };
            group.push((file.path.clone(), label, color));
        }
        // A resolution that exactly matches HEAD can drop out of Git status.
        for path in saved {
            rows.push((path.clone(), "Saved · no diff", MUTED));
        }
        let untracked = excluded.len();
        rows.extend(excluded);
        self.abort_review = Review {
            snapshot: Some(snapshot),
            rows,
            untracked,
            ..Default::default()
        };
        self.confirm_abort = true;
    }
}

fn risk_rows(ui: &mut Ui, review: &Review) {
    let count = format!(
        "{} tracked or saved   ·   {} untracked",
        review.rows.len() - review.untracked,
        review.untracked
    );
    ui.label(RichText::new(count).font(bold(13.)).color(INK));
    // Reserve the entire list but paint only the rows inside the modal viewport.
    let height = 28.;
    let (area, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), height * review.rows.len() as f32),
        Sense::hover(),
    );
    let first = ((ui.clip_rect().top() - area.top()) / height).floor() as usize;
    let end = ((ui.clip_rect().bottom() - area.top()) / height).ceil() as usize;
    for (i, (path, label, color)) in review.rows.iter().enumerate().take(end).skip(first) {
        let row = Rect::from_min_size(
            area.min + vec2(0., i as f32 * height),
            vec2(area.width(), height),
        );
        let hit = ui.interact(row, ui.id().with(i), Sense::hover());
        let font = FontId::proportional(13.);
        let state = ui.painter().text(
            row.right_center() - vec2(8., 0.),
            Align2::RIGHT_CENTER,
            label,
            font.clone(),
            *color,
        );
        text(
            ui.painter(),
            row.left(),
            row.center().y,
            state.left() - row.left() - 12.,
            &path.to_string_lossy(),
            font,
            TEXT,
        );
        hit.on_hover_text(path.to_string_lossy());
    }
}

fn choose_file(_ctx: &Context) -> Option<PathBuf> {
    #[cfg(test)]
    {
        _ctx.data(|d| d.get_temp(Id::new("test export work")))
    }
    #[cfg(not(test))]
    {
        rfd::FileDialog::new()
            .set_title("Export work outside the repository")
            .set_file_name("resolution-work.json")
            .add_filter("JSON", &["json"])
            .save_file()
    }
}

pub(super) fn show(ui: &Ui, session: &mut Session, action: &str) {
    let changes = &mut session.changes;
    let message = changes.message_draft();
    let review = &mut changes.abort_review;
    let Some(snapshot) = review.snapshot.clone() else {
        return;
    };
    let stale = !changes
        .snapshot
        .as_ref()
        .is_some_and(|s| Arc::ptr_eq(s, &snapshot));
    let ctx = ui.ctx();
    let screen = ctx.content_rect().size();
    let response = crate::accounts::sheet::modal(ctx, ui.id().with("abort")).show(ctx, |ui| {
        ui.set_width((screen.x - 64.).clamp(225., 506.));
        ui.spacing_mut().item_spacing.y = 7.;
        ui.heading(format!("Abort {action}?"));
        let head = session.repo.head.as_deref().unwrap_or("HEAD");
        let incoming = snapshot.transplant_source.as_ref().or_else(|| snapshot.merge_parents.get(1));
        if let Some(id) = incoming {
            ui.label(RichText::new(format!("Target {:.8}   ·   Incoming {:.8}", head, id)).monospace().color(TEAL));
        }
        let busy = review.job.is_some();
        let mut blocked = busy || stale || matches!(review.result, Some(Err(_)));
        let height = (screen.y - if screen.x < 520. { 245. } else { 205. }).max(90.);
        ScrollArea::vertical()
            .id_salt("risks")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.label("Git will try to restore the previous checkout. Staged changes, saved resolutions and newer edits may be lost.");
                if message.is_some() {
                    ui.colored_label(AMBER, "The edited commit message will also be discarded.");
                }
                ui.label(
                    RichText::new("Export work creates a new JSON file with staged and unstaged text and your edited message. It excludes untracked files. Binary files or text over 512 KiB per file prevent export.")
                        .size(13.).color(MUTED),
                );
                if stale {
                    ui.colored_label(AMBER, "Changes refreshed. Close this review and check the new list before aborting.");
                } else if busy {
                    ui.label("Exporting work…");
                } else if let Some(result) = &review.result {
                    match result {
                        Ok(path) => { ui.colored_label(TEAL, format!("Exported to {}", path.display())); }
                        Err(e) => { ui.colored_label(CORAL, format!("Export failed. {e}")); }
                    }
                }
                ui.separator();
                risk_rows(ui, review);
            });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled(!busy, Button::new("Keep resolving")).clicked() {
                ui.close();
            }
            if ui.add_enabled(!busy && !stale, Button::new("Export work…")).clicked()
                && let Some(path) = choose_file(ctx)
            {
                let repo = session.repo.clone();
                let seen = snapshot.clone();
                let saved = ResolutionStatus {
                    saved: changes.saved.clone(),
                    pending: changes.conflicts.pending.clone(),
                };
                review.result = None;
                review.job = Some(Job::spawn(ctx, move || {
                    export(&repo, &seen, &saved, message, &path)?;
                    Ok(path)
                }));
                blocked = true;
            }
            if ui.add_enabled(!blocked, Button::new(RichText::new(format!("Abort {action}")).color(CORAL))).clicked() {
                session.branches.request = Some(Request::Changes(Box::new(Write::Abort(snapshot))));
                ui.close();
            }
        });
    });
    if response.should_close() && !changes.exporting() {
        changes.confirm_abort = false;
        changes.abort_review = Review::default();
    }
}

fn export(
    repo: &Repository,
    seen: &WorkingChanges,
    saved: &ResolutionStatus,
    message: Option<String>,
    destination: &Path,
) -> io::Result<()> {
    let parent = destination
        .parent()
        .ok_or_else(|| Error::other("Choose a destination folder."))?
        .canonicalize()?;
    if parent.starts_with(repo.root.canonicalize()?)
        || parent.iter().any(|name| name.eq_ignore_ascii_case(".git"))
    {
        return Err(Error::other("Choose a new file outside this checkout."));
    }
    let verify = || -> io::Result<()> {
        if repo.working_changes()? != *seen || repo.reviewed_resolutions(seen)? != *saved {
            return Err(Error::other(
                "Changes have moved. Refresh and review the files again.",
            ));
        }
        Ok(())
    };
    verify()?;
    let mut files = vec![];
    let mut bytes = 0;
    for file in seen.files.iter().filter(|f| !untracked(f)) {
        let path = &file.path;
        let describe = |e: Error| Error::other(format!("{} · {e}", path.display()));
        let staged = if file.staged.is_some_and(|s| s != 'D') {
            Some(
                repo.change_file(seen, path, Staged)
                    .map_err(describe)?
                    .text()
                    .to_owned(),
            )
        } else {
            None
        };
        // Git can report both a staged deletion and a new untracked file at
        // the same path. Preserve the deletion without reading the replacement.
        let disk = if file.unstaged == Some('?') {
            None
        } else if file.unmerged {
            Some(
                repo.resolution(path)
                    .map_err(describe)?
                    .disk_text()
                    .to_owned(),
            )
        } else if file.unstaged.is_some_and(|s| s != 'D') {
            let work = repo.change_file(seen, path, Unstaged).map_err(describe)?;
            Some(if work.crlf() {
                work.text().replace('\n', "\r\n")
            } else {
                work.text().to_owned()
            })
        } else {
            None
        };
        bytes += staged.as_ref().map_or(0, String::len) + disk.as_ref().map_or(0, String::len);
        if bytes > 16 * 1024 * 1024 {
            return Err(Error::other(
                "Tracked text exceeds 16 MiB. Copy the files separately.",
            ));
        }
        files.push(serde_json::json!({
            "path": path.to_str().ok_or_else(|| Error::other("A filename is not UTF-8."))?,
            "index_status": file.staged, "working_status": file.unstaged,
            "staged": staged, "working_copy": disk,
        }));
    }
    let payload = serde_json::json!({
        "parents": seen.merge_parents, "source": seen.transplant_source,
        "edited_message": message, "files": files,
    });
    verify()?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let name = destination
        .file_name()
        .filter(|s| !s.to_string_lossy().contains(':') && !s.eq_ignore_ascii_case(".git"))
        .ok_or_else(|| Error::other("Choose a new file name."))?;
    let output = options.open(parent.join(name)).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            Error::other("That file already exists. Choose a new name.")
        } else {
            e
        }
    })?;
    let mut writer = io::BufWriter::new(output);
    serde_json::to_writer_pretty(&mut writer, &payload)?;
    writer.flush()?;
    writer.get_ref().sync_all()
}
