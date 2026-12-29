//! Per-tab replay order. The plan itself is still prepared and applied by
//! Repository tools, with the original branch and HEAD checked again there.
use crate::{accounts::sheet, theme::*};
use eframe::egui::*;
use luxogit_core::{Repository, tools::Sequence};

#[derive(Default)]
pub(crate) struct Picks {
    pub requested: bool,
    destination: Option<(String, String)>,
    items: Vec<(String, String)>,
    error: Option<String>,
}

impl Picks {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    fn moved(&self, repo: &Repository) -> bool {
        self.destination.as_ref().is_some_and(|(branch, head)| {
            repo.branch.as_ref() != Some(branch) || repo.head.as_ref() != Some(head)
        })
    }

    pub(super) fn add(&mut self, repo: &Repository, id: &str, subject: String, merge: bool) {
        self.requested = true;
        self.error = if self.moved(repo) {
            return;
        } else if merge {
            Some(format!(
                "{} is a merge commit. Choose a non-merge commit.",
                &id[..8]
            ))
        } else if self.items.iter().any(|(other, _)| other == id) {
            Some(format!("{} is already in this sequence.", &id[..8]))
        } else if self.items.len() >= Sequence::MAX_PICKS {
            Some(format!(
                "A sequence can contain at most {} commits.",
                Sequence::MAX_PICKS
            ))
        } else if let (Some(branch), Some(head)) = (&repo.branch, &repo.head) {
            self.destination
                .get_or_insert_with(|| (branch.clone(), head.clone()));
            self.items.push((id.into(), subject));
            None
        } else {
            Some("Check out a local branch before collecting commits.".into())
        };
    }

    pub fn show(&mut self, ui: &mut Ui, repo: &Repository) -> Option<Sequence> {
        sheet::heading(ui, "Cherry-pick sequence");
        if let Some((branch, head)) = &self.destination {
            let branch = branch.trim_start_matches("refs/heads/");
            ui.label(format!("Destination · {branch} · {}", &head[..8]));
        }
        let moved = self.moved(repo);
        if moved {
            ui.colored_label(AMBER, "The destination branch or its tip changed. Return to the original checkout or clear this sequence and start again.");
        } else if let Some(error) = &self.error {
            ui.colored_label(AMBER, error);
        }
        sheet::note(
            ui,
            "Replayed from top to bottom. Close to add more commits from graph actions (Shift+F10).",
        );
        let mut remove = None;
        let mut swap = None;
        for (i, (id, subject)) in self.items.iter().enumerate() {
            ui.push_id(id, |ui| {
                ui.horizontal(|ui| {
                    ui.monospace(format!("{}. {}", i + 1, &id[..8]))
                        .on_hover_text(id);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Remove").clicked() {
                            remove = Some(i);
                        }
                        if ui
                            .add_enabled(i + 1 < self.items.len(), Button::new("Down").small())
                            .clicked()
                        {
                            swap = Some((i, i + 1));
                        }
                        if ui.add_enabled(i > 0, Button::new("Up").small()).clicked() {
                            swap = Some((i, i - 1));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(Label::new(subject).truncate())
                                .on_hover_text(subject);
                        });
                    });
                });
            });
        }
        if let Some(i) = remove {
            self.items.remove(i);
            self.error = None;
            if self.items.is_empty() {
                self.destination = None;
            }
        }
        if let Some((a, b)) = swap {
            self.items.swap(a, b);
            self.error = None;
        }
        ui.separator();
        let ready = !moved && (2..=Sequence::MAX_PICKS).contains(&self.items.len());
        let mut review = false;
        ui.horizontal_wrapped(|ui| {
            review = ui
                .add_enabled(
                    ready,
                    Button::new(RichText::new("Review sequence").color(TEAL)),
                )
                .clicked();
            if !self.items.is_empty() && ui.button("Clear sequence").clicked() {
                *self = Self::default();
            }
            ui.weak(format!(
                "{} selected · 2–{} distinct non-merge commits",
                self.items.len(),
                Sequence::MAX_PICKS
            ));
        });
        review.then(|| Sequence::CherryPick(self.items.iter().map(|(id, _)| id.clone()).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_merges_overflow_and_destination_changes_without_losing_the_existing_order() {
        let mut repo = Repository {
            root: Default::default(),
            branch: Some("refs/heads/main".into()),
            head: Some("1".repeat(40)),
            refs: vec![],
        };
        let mut picks = Picks::default();
        picks.add(&repo, &"2".repeat(40), "merge".into(), true);
        assert!(picks.error.as_ref().unwrap().contains("merge commit"));
        assert_eq!(picks.len(), 0);
        for i in 0..Sequence::MAX_PICKS {
            picks.add(&repo, &format!("{i:040x}"), i.to_string(), false);
        }
        let order = picks.items.clone();
        picks.add(&repo, &"3".repeat(40), "overflow".into(), false);
        assert!(picks.error.as_ref().unwrap().contains("at most"));
        repo.head = Some("4".repeat(40));
        assert!(picks.moved(&repo));
        repo.head = Some("1".repeat(40));
        repo.branch = Some("refs/heads/another".into());
        assert!(picks.moved(&repo));
        assert_eq!(picks.items, order);
    }
}
