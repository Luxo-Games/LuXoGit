use super::*;
use crate::{inspector::Read, operation::Request};
use luxogit_core::{Revision, explore::LogEntry};

pub(super) struct Viewer {
    data: Read<Vec<LogEntry>>,
    search: String,
    matches: Option<Vec<usize>>,
    selected: Option<usize>,
    name: String,
}

impl Viewer {
    pub fn load(ctx: &Context, repo: Arc<Repository>) -> Self {
        Self {
            data: Read::Loading(Job::spawn(ctx, move || repo.head_reflog())),
            search: String::new(),
            matches: None,
            selected: None,
            name: String::new(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, session: &mut Session) -> bool {
        // Keep the list and branch form stationary as the async read
        // finishes, filters change, and an entry is selected.
        let height = (ui.ctx().content_rect().height() - 115.).clamp(310., 580.);
        ui.set_height(height);
        let back = ui
            .horizontal(|ui| {
                let back = ui.button("‹ Find").clicked();
                ui.label(RichText::new("HEAD reflog").font(bold(17.)));
                if ui.button("Reload").clicked() {
                    *self = Self::load(ui.ctx(), session.repo.clone());
                }
                back
            })
            .inner;
        ui.colored_label(MUTED, "Local to this worktree. Expired entries disappear. A pruned commit can no longer be recovered here.");
        let changed = ui
            .add(
                TextEdit::singleline(&mut self.search)
                    .hint_text("Filter by action, subject or commit ID")
                    .desired_width(f32::INFINITY),
            )
            .changed();
        let Some(entries) = self.data.show(ui) else {
            return back;
        };
        if entries.is_empty() {
            ui.label("No local entries. The reflog may be disabled or expired.");
            return back;
        }
        if self.matches.is_none() || changed {
            self.selected = None;
            let query = self.search.trim().to_lowercase();
            self.matches = Some(
                entries
                    .iter()
                    .enumerate()
                    .filter_map(|(i, entry)| {
                        (entry.id.contains(&query)
                            || entry.action.to_lowercase().contains(&query)
                            || entry.subject.to_lowercase().contains(&query))
                        .then_some(i)
                    })
                    .collect(),
            );
        }
        let rows = self.matches.as_ref().unwrap();
        if rows.is_empty() {
            ui.label("No matching entries.");
        }
        ScrollArea::vertical()
            .id_salt("reflog")
            .auto_shrink(false)
            .min_scrolled_height(40.)
            .max_height((height - 295.).max(40.))
            .show_rows(ui, 30., rows.len(), |ui, range| {
                for j in range {
                    let i = rows[j];
                    let entry = &entries[i];
                    let title = format!("HEAD@{{{i}}}   {}   {}", &entry.id[..8], entry.action);
                    if ui
                        .add(
                            Button::selectable(self.selected == Some(i), title)
                                .truncate()
                                .min_size(vec2(0., 30.)),
                        )
                        .on_hover_text(format!(
                            "{}\n{}\n{}",
                            entry.selector, entry.subject, entry.id
                        ))
                        .clicked()
                    {
                        self.selected = Some(i);
                    }
                }
            });
        if let Some(i) = self.selected {
            let entry = &entries[i];
            ui.separator();
            ui.add(Label::new(format!("{}   {}", &entry.id[..8], entry.subject)).truncate())
                .on_hover_text(&entry.id);
            ui.colored_label(MUTED, &entry.selector);
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .hint_text("New local branch name")
                    .desired_width(f32::INFINITY),
            );
            let valid = session.repo.check_new_branch(&self.name);
            if let Err(e) = &valid
                && !self.name.is_empty()
            {
                ui.colored_label(AMBER, e.to_string());
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(valid.is_ok(), Button::new("Create recovery branch"))
                    .clicked()
                {
                    session.branches.request = Some(Request::CreateBranch {
                        name: self.name.clone(),
                        at: Revision::Commit(entry.id.clone()),
                    });
                    ui.close();
                }
                ui.colored_label(MUTED, "Keep current checkout and files.");
            });
        }
        back
    }
}
