use super::*;
use tools::{OpenRequest, REQUESTS_PER_PAGE};

#[cfg(not(test))]
pub(super) use luxogit_core::tools::Access as Provider;

// Keep drafts for the lifetime of the tools form, including when its
// current page, repository account or selected request changes.
#[derive(Default)]
pub(super) struct Comments(Vec<(Access, u64, String)>);

impl Comments {
    pub(super) fn edit(&mut self, ui: &mut Ui, account: &Access, number: u64) -> &str {
        let index = self
            .0
            .iter()
            .position(|(access, id, _)| access == account && *id == number)
            .unwrap_or(self.0.len());
        let id = ui.make_persistent_id(("request comment", index));
        if index == self.0.len() {
            self.0.push((account.clone(), number, String::new()));
            // egui remembers undo stacks after a window closes.
            text_edit::TextEditState::default().store(ui.ctx(), id);
        }
        let message = &mut self.0[index].2;
        ui.label(RichText::new("Review comment").size(12.).color(MUTED));
        ui.add(
            TextEdit::multiline(message)
                .id(id)
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .font(TextStyle::Monospace),
        );
        message
    }
}

/// Owned by one worktree's form. Changing the remote or account drops the
/// old job's receiver before the next poll, even if its result is ready.
#[derive(Default)]
pub(super) struct Browser {
    bound: Option<Access>,
    job: Option<Job<Vec<OpenRequest>>>,
    result: Option<io::Result<Vec<OpenRequest>>>,
    page: u32,
    expanded: bool,
}

impl Browser {
    pub(super) fn bind(&mut self, current: Option<&Access>) -> bool {
        if self.bound.as_ref() == current {
            return false;
        }
        *self = Self {
            bound: current.cloned(),
            ..Default::default()
        };
        true
    }

    fn load(&mut self, ui: &Ui, session: &Session, access: &Access, page: u32) {
        let repo = Arc::clone(&session.repo);
        let access = access.clone();
        self.page = page;
        self.result = None;
        self.job = Some(Job::spawn(ui.ctx(), move || {
            Provider::open_requests(&access, &repo, page)
        }));
    }

    pub(super) fn show(&mut self, ui: &mut Ui, session: &Session, access: &Access) -> Option<u64> {
        let mut selected = None;
        if let Some(done) = self.job.as_ref().and_then(Job::poll) {
            self.job = None;
            self.result = Some(done);
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.expanded {
                    "Hide requests"
                } else {
                    "Browse open requests"
                })
                .clicked()
            {
                self.expanded = !self.expanded;
                if self.expanded && self.page == 0 {
                    self.load(ui, session, access, 1);
                }
            }
            if let Some(user) = &access.user {
                ui.weak(user);
            }
        });
        if !self.expanded {
            return None;
        }
        if self.job.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading open requests…");
            });
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Page {}", self.page));
            let more = self
                .result
                .as_ref()
                .is_some_and(|r| r.as_ref().is_ok_and(|rows| rows.len() == REQUESTS_PER_PAGE));
            if ui
                .add_enabled(self.page > 1, Button::new("Previous"))
                .clicked()
            {
                self.load(ui, session, access, self.page - 1);
            } else if ui.add_enabled(more, Button::new("Next")).clicked() {
                self.load(ui, session, access, self.page + 1);
            } else if ui
                .button(if matches!(self.result, Some(Err(_))) {
                    "Retry"
                } else {
                    "Refresh"
                })
                .clicked()
            {
                self.load(ui, session, access, self.page);
            }
        });
        match self.result.as_ref()? {
            Err(error) => {
                ui.colored_label(CORAL, error.to_string());
            }
            Ok(rows) if rows.is_empty() => {
                ui.label(if self.page == 1 {
                    "No open requests."
                } else {
                    "No more open requests."
                });
            }
            Ok(rows) => {
                ScrollArea::vertical()
                    .id_salt(("open requests", self.page))
                    .max_height(190.)
                    .show(ui, |ui| {
                        for row in rows {
                            let label = format!(
                                "#{}   {}\n{}   ·   {} → {}",
                                row.number, row.title, row.author, row.source, row.target
                            );
                            if ui
                                .add_sized([ui.available_width(), 0.], Button::new(label).wrap())
                                .clicked()
                            {
                                selected = Some(row.number);
                                self.expanded = false;
                            }
                        }
                    });
            }
        }
        selected
    }
}

// The desktop tests exercise real jobs and UI events without using a
// credential manager or network. Core tests cover both provider APIs.
#[cfg(test)]
pub(super) struct Provider;
#[cfg(test)]
impl Provider {
    pub(super) fn published_requests(
        access: &Access,
        _: &Repository,
        source: &str,
    ) -> io::Result<tools::PublishedRequests> {
        assert_eq!(access.endpoint, "https://git.example/studio/Folio.git");
        assert_eq!(access.user.as_deref(), Some("sam"));
        assert_eq!(source, "published/topic");
        Ok(tools::PublishedRequests {
            default_branch: Some("trunk".into()),
            requests: vec![OpenRequest {
                number: 16,
                title: "Changes".into(),
                author: "dev".into(),
                source: source.into(),
                target: "trunk".into(),
            }],
        })
    }

    fn open_requests(access: &Access, _: &Repository, page: u32) -> io::Result<Vec<OpenRequest>> {
        assert_eq!(access.endpoint, "https://git.example/studio/Folio.git");
        let numbers = match page {
            1 => 1..=REQUESTS_PER_PAGE,
            2 => 21..=21,
            _ => panic!("unexpected page {page}"),
        };
        Ok(numbers
            .map(|n| OpenRequest {
                number: n as u64,
                title: format!("Change {n}"),
                author: "dev".into(),
                source: "work".into(),
                target: "main".into(),
            })
            .collect())
    }

    pub(super) fn inspect_request(
        access: &Access,
        _: &Repository,
        number: u64,
    ) -> io::Result<String> {
        assert_eq!(access.endpoint, "https://git.example/studio/Folio.git");
        Ok(format!(
            "+diff for {} #{number}",
            access.user.as_deref().unwrap()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxogit_core::hosting::Connection;

    #[test]
    fn changing_project_or_identity_discards_pending_and_loaded_pages() {
        let first = Access {
            name: "origin".into(),
            endpoint: "https://github.com/studio/Folio".into(),
            user: Some("sam".into()),
            connection: Some(Connection::from_profile("https://github.com", "sam", 7).unwrap()),
        };
        for next in [
            Access {
                endpoint: "https://github.com/studio/Other".into(),
                ..first.clone()
            },
            Access {
                connection: Some(Connection::from_profile("https://github.com", "sam", 8).unwrap()),
                ..first.clone()
            },
        ] {
            let mut list = Browser::default();
            assert!(list.bind(Some(&first)));
            list.page = 3;
            list.expanded = true;
            list.job = Some(Job::start(None, || Ok(Vec::new())));
            assert!(!list.bind(Some(&first)));
            assert!(list.job.is_some());
            assert!(list.bind(Some(&next)));
            assert!(list.job.is_none() && !list.expanded && list.page == 0);
            list.result = Some(Ok(Vec::new()));
            assert!(list.bind(None));
            assert!(list.result.is_none());
        }
    }
}
