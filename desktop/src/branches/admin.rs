//! Context actions share the checkout worker. A review keeps the original
//! named ref even when several labels point to the same commit.
use super::*;
use crate::{Session, accounts::Accounts};
use luxogit_core::{
    WorktreeInUse,
    branch_admin::{Candidate, DeletionReview, RemoteAccess},
    sync::{Destination, Routes},
};
use std::{collections::HashSet, io};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Rename,
    Set,
    Unset,
    Delete,
    Bulk,
    Push,
    Prune,
    DeleteRemote,
}

use Action::*;

impl Action {
    fn title(self) -> &'static str {
        match self {
            Rename => "Rename branch",
            Set => "Set upstream",
            Unset => "Unset upstream",
            Delete => "Delete local branch",
            Bulk => "Bulk branch cleanup",
            Push => "Push branch",
            Prune => "Prune stale branches",
            DeleteRemote => "Delete remote branch",
        }
    }
}

enum Write {
    Rename(String),
    Track(Option<Ref>),
    Delete(Ref),
    Bulk(Ref, Vec<Ref>, Vec<String>),
    Push(Box<Destination>),
    Remote(Box<RemoteAccess>, Vec<Ref>),
}

pub(crate) struct Command {
    action: Action,
    source: Ref,
    write: Write,
    results: Vec<(String, Option<String>)>,
}

impl Command {
    #[cfg(test)]
    pub(crate) fn completed_push(source: Ref, route: Destination, receipt: Option<String>) -> Self {
        Self {
            action: Push,
            source,
            write: Write::Push(Box::new(route)),
            results: receipt.into_iter().map(|message| (message, None)).collect(),
        }
    }

    pub fn label(&self) -> String {
        format!("{}…", self.action.title())
    }

    pub fn perform(&mut self, repo: &Repository) -> io::Result<()> {
        let branch = &self.source;
        let mut record = |text, tip| self.results.push((text, tip));
        match &self.write {
            Write::Rename(name) => {
                repo.rename_branch(branch, name)?;
                record(format!("Renamed {} → {name}", branch.short()), None);
            }
            Write::Track(upstream) => {
                repo.change_upstream(branch, upstream.as_ref())?;
                let name = upstream.as_ref().map_or("none", Ref::short);
                record(format!("{} · Upstream {name}", branch.short()), None);
            }
            Write::Delete(target) => {
                repo.delete_branch(branch, target)?;
                record(
                    format!("Deleted local branch {}", branch.short()),
                    Some(branch.tip.clone()),
                );
            }
            Write::Bulk(target, selected, skipped) => {
                for (r, result) in selected.iter().zip(repo.delete_branches(selected, target)) {
                    match result {
                        Ok(()) => record(format!("Deleted {}", r.short()), Some(r.tip.clone())),
                        Err(e) => record(format!("Skipped {} · {e}", r.short()), None),
                    }
                }
                for message in skipped {
                    record(message.clone(), None);
                }
            }
            Write::Push(route) => record(route.push(repo)?, None),
            Write::Remote(access, selected) if self.action == Prune => {
                access.prune(repo, selected)?;
                for r in selected {
                    record(format!("Pruned {}", r.short()), Some(r.tip.clone()));
                }
            }
            Write::Remote(access, _) => {
                access.delete_remote(repo, branch)?;
                record(
                    format!(
                        "Deleted remote branch {} · Local branches kept",
                        branch.short()
                    ),
                    Some(branch.tip.clone()),
                );
            }
        }
        Ok(())
    }

    pub fn follow_rename(&self, session: &mut Session) {
        if let Write::Rename(name) = &self.write
            && session.find.scope.as_ref() == Some(&self.source.name)
        {
            session.find.scope = Some(format!("refs/heads/{name}"));
        }
    }

    pub fn apply(mut self, session: &mut Session, result: io::Result<()>) {
        if let Err(error) = result {
            if let Write::Delete(target) = &self.write {
                let current = |old: &Ref| {
                    session
                        .repo
                        .refs
                        .iter()
                        .find(|r| r.name == old.name)
                        .cloned()
                        .map(Revision::Named)
                };
                if let (Some(source), Some(target)) = (current(&self.source), current(target)) {
                    session.branches.admin = Some(Dialog::Report(
                        vec![(error.to_string(), None)],
                        Some(Pair { source, target }),
                    ));
                    return;
                }
            }
            session.warning = Some(error.to_string());
        } else if matches!(self.action, Delete | Bulk | DeleteRemote | Prune) {
            session.branches.admin = Some(Dialog::Report(self.results, None));
        } else {
            if let Write::Push(route) = &self.write {
                session.branches.pushed(route);
            }
            session.branches.receipt = self.results.pop().map(|(text, _)| text);
        }
    }
}

pub(super) enum Dialog {
    Review(Box<Editor>),
    Report(Vec<(String, Option<String>)>, Option<Pair>),
}

pub(super) struct Editor {
    action: Action,
    source: Ref,
    origin: Id,
    text: String,
    target: Option<Ref>,
    selected: HashSet<String>,
    deletion: Option<Read<DeletionReview>>,
    bulk: Option<Read<Vec<Candidate>>>,
    routes: Option<Read<Routes>>,
    remote: String,
    prune: Option<(RemoteAccess, Read<Vec<Ref>>)>,
}

enum Reply {
    Apply(Box<Command>),
    Compare(Pair),
    Open(WorktreeInUse),
}

impl Branches {
    pub(crate) fn manage(
        &mut self,
        ctx: &Context,
        repo: &Arc<Repository>,
        action: Action,
        source: Ref,
        origin: Id,
    ) {
        let target = match action {
            // Repository snapshots sort the checked-out local branch first.
            Delete | Bulk => repo
                .refs
                .iter()
                .find(|r| r.kind == RefKind::Local && (action == Bulk || r.name != source.name)),
            Set => repo
                .refs
                .iter()
                .find(|r| r.kind == RefKind::Remote && Some(&r.name) != source.upstream.as_ref())
                .or_else(|| repo.refs.iter().find(|r| r.kind == RefKind::Remote)),
            _ => None,
        }
        .cloned();
        let routes = matches!(action, Prune | DeleteRemote | Push).then(|| {
            let repo = repo.clone();
            Read::Loading(Job::spawn(ctx, move || Routes::read(&repo)))
        });
        let text = source.short().to_owned();
        self.admin = Some(Dialog::Review(Box::new(Editor {
            action,
            source,
            origin,
            text,
            target,
            routes,
            remote: String::new(),
            deletion: None,
            bulk: None,
            prune: None,
            selected: HashSet::new(),
        })));
        ctx.request_repaint();
    }

    pub fn admin_dialog(&mut self, ctx: &Context, repo: &Arc<Repository>, accounts: &Accounts) {
        let Some(mut dialog) = self.admin.take() else {
            return;
        };
        let result = Modal::new(Id::new(("branch management", &repo.root)))
            .frame(visuals::menu_frame().inner_margin(18))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 70.).clamp(240., 495.));
                ui.set_max_height((ctx.content_rect().height() - 60.).max(240.));
                let title = match &dialog {
                    Dialog::Review(edit) => match edit.action {
                        Delete => "Review local deletion",
                        DeleteRemote => "Review remote deletion",
                        Rename => "Rename local branch",
                        Set | Unset => "Review upstream",
                        Push => "Review branch push",
                        Bulk | Prune => edit.action.title(),
                    },
                    Dialog::Report(_, _) => "Branch results",
                };
                ui.label(RichText::new(title).font(bold(18.)).color(INK));
                ui.separator();
                let reply = ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 165.).max(130.))
                    .show(ui, |ui| match &mut dialog {
                        Dialog::Review(edit) => edit.show(ui, repo, accounts),
                        Dialog::Report(rows, compare) => {
                            for (message, tip) in rows {
                                ui.label(message.as_str());
                                if let Some(tip) = tip {
                                    ui.monospace(tip.as_str());
                                    if ui.small_button("Copy commit ID").clicked() {
                                        ctx.copy_text(tip.clone());
                                    }
                                }
                                ui.separator();
                            }
                            compare
                                .as_ref()
                                .filter(|_| ui.button("Compare refreshed branches").clicked())
                                .cloned()
                                .map(Reply::Compare)
                        }
                    })
                    .inner;
                let cancel = if matches!(dialog, Dialog::Review(_)) {
                    "Cancel"
                } else {
                    "Done"
                };
                if ui.button(cancel).clicked() {
                    ui.close();
                }
                reply
            });
        if result.should_close() {
            if let Dialog::Review(edit) = dialog {
                self.restore_focus = Some(edit.origin);
            }
        } else {
            match result.inner {
                Some(Reply::Compare(pair)) => {
                    self.review = Some(ReviewView::new(ctx, repo, pair, Mode::Compare))
                }
                Some(Reply::Open(owner)) => self.worktree = Some(owner),
                Some(Reply::Apply(cmd)) => self.request = Some(Request::BranchAdmin(cmd)),
                None => {
                    self.admin = Some(dialog);
                    return;
                }
            }
        }
        ctx.request_repaint();
    }
}

fn select(
    ui: &mut Ui,
    repo: &Repository,
    label: &str,
    kind: RefKind,
    selected: &mut Option<Ref>,
) -> bool {
    let mut changed = false;
    ui.colored_label(MUTED, label);
    ComboBox::from_id_salt(label)
        .width(ui.available_width())
        .selected_text(selected.as_ref().map_or("Choose a branch", Ref::short))
        .show_ui(ui, |ui| {
            for r in repo.refs.iter().filter(|r| r.kind == kind) {
                let same = selected.as_ref().is_some_and(|s| s.name == r.name);
                if ui.selectable_label(same, r.short()).clicked() && !same {
                    *selected = Some(r.clone());
                    changed = true;
                }
            }
        });
    changed
}

fn check(ui: &mut Ui, selected: &mut HashSet<String>, r: &Ref, blocked: Option<&str>) {
    let mut picked = selected.contains(&r.name);
    let mut text = format!("{}   {}", r.short(), &r.tip[..8]);
    if let Some(reason) = blocked {
        text.push_str(&format!(" · {reason}"));
    }
    if ui
        .add_enabled(blocked.is_none(), Checkbox::new(&mut picked, text))
        .changed()
    {
        if picked {
            selected.insert(r.name.clone());
        } else {
            selected.remove(&r.name);
        }
    }
}

fn confirm(ui: &mut Ui, label: &str, danger: bool, enabled: bool) -> bool {
    ui.add_space(5.);
    let color = if danger { CORAL } else { TEAL };
    ui.add_enabled(
        enabled,
        Button::new(RichText::new(label).strong().color(CANVAS)).fill(color),
    )
    .clicked()
}

impl Editor {
    fn transfer(
        &mut self,
        ui: &mut Ui,
        repo: &Arc<Repository>,
        accounts: &Accounts,
    ) -> Option<Reply> {
        let routes = self.routes.as_mut()?.show(ui)?;
        if self.remote.is_empty() {
            let tracking = if self.action == Push {
                self.source.upstream.as_deref()
            } else {
                Some(self.source.name.as_str())
            };
            if let Some((name, branch)) = routes.remotes.iter().find_map(|r| {
                Some((
                    &r.name,
                    tracking?.strip_prefix(&format!("refs/remotes/{}/", r.name))?,
                ))
            }) {
                self.remote = name.clone();
                self.text = branch.to_owned();
            } else if self.action == Push {
                self.remote = routes.preferred.clone().unwrap_or_default();
            }
        }
        if self.action == Push {
            ui.label("Destination remote");
            ComboBox::from_id_salt("push destination")
                .width(ui.available_width())
                .selected_text(if self.remote.is_empty() {
                    "Choose…"
                } else {
                    &self.remote
                })
                .show_ui(ui, |ui| {
                    for r in &routes.remotes {
                        ui.selectable_value(&mut self.remote, r.name.clone(), &r.name);
                    }
                });
            ui.label("Remote branch");
            ui.add(TextEdit::singleline(&mut self.text).desired_width(f32::INFINITY));
        }
        let Some(remote) = routes.remote(&self.remote) else {
            ui.colored_label(
                AMBER,
                "Choose a configured remote. Refresh if the remote changed.",
            );
            return None;
        };
        ui.label(RichText::new(format!("{} · {}", remote.name, remote.endpoint())).strong());
        let (account, required) = remote
            .host()
            .map(|_| accounts.selection(&repo.root, remote.endpoint()))
            .unwrap_or_default();
        let connection = accounts.connection(remote.endpoint(), account.as_deref());
        if let Some(host) = remote.host() {
            let login = account.as_deref().map_or_else(
                || "Identity unknown".into(),
                |user| format!("Expected @{user}"),
            );
            ui.label(format!("{host} · {login}"));
            if account.is_none() && (required || matches!(host, "github.com" | "gitlab.com")) {
                ui.colored_label(
                    AMBER,
                    "Choose a repository account for this host before continuing.",
                );
                return None;
            }
        }
        ui.colored_label(
            MUTED,
            if connection.is_some() {
                "The linked HTTPS identity will be verified before transfer."
            } else {
                remote.method()
            },
        );
        if self.action == Push {
            let route = match routes.branch_destination(
                repo,
                &self.source,
                &self.remote,
                &self.text,
                account,
            ) {
                Ok(route) => route.with_connection(connection.as_ref()),
                Err(e) => {
                    ui.colored_label(AMBER, e.to_string());
                    return None;
                }
            };
            ui.label(route.label());
            ui.label("Publish this tip only. Keep the current checkout and tracking settings.");
            return confirm(ui, "Push branch", false, true)
                .then(|| self.apply(Write::Push(Box::new(route))));
        }
        let access = match RemoteAccess::new(routes, &self.remote, account, connection) {
            Ok(access) => access,
            Err(e) => {
                ui.colored_label(AMBER, e.to_string());
                return None;
            }
        };
        if self.action == DeleteRemote {
            ui.colored_label(
                CORAL,
                format!(
                    "Remove refs/heads/{} on {} only if the server still has the tip shown above.",
                    self.text, self.remote
                ),
            );
            ui.label("Local branches will remain. Their upstream may become unavailable.");
            return confirm(ui, "Delete remote branch", true, true)
                .then(|| self.apply(Write::Remote(Box::new(access), Vec::new())));
        }
        ui.label("Remove selected local tracking records only. Server branches, local branches and tags stay in place.");
        if self
            .prune
            .as_ref()
            .is_some_and(|(previous, _)| previous != &access)
        {
            self.prune = None;
            self.selected.clear();
        }
        if ui.button("Preview stale branches").clicked() {
            self.selected.clear();
            let (repo, remote) = (repo.clone(), access.clone());
            self.prune = Some((
                access.clone(),
                Read::Loading(Job::spawn(ui.ctx(), move || remote.preview_prune(&repo))),
            ));
        }
        let rows = self.prune.as_mut()?.1.show(ui)?;
        if rows.is_empty() {
            ui.colored_label(TEAL, "No stale tracking records.");
            return None;
        }
        for r in rows {
            check(ui, &mut self.selected, r, None);
        }
        if confirm(
            ui,
            "Prune selected records",
            true,
            !self.selected.is_empty(),
        ) {
            let selected = rows
                .iter()
                .filter(|r| self.selected.contains(&r.name))
                .cloned()
                .collect();
            return Some(self.apply(Write::Remote(Box::new(access), selected)));
        }
        None
    }

    fn apply(&self, write: Write) -> Reply {
        Reply::Apply(Box::new(Command {
            action: self.action,
            source: self.source.clone(),
            write,
            results: Vec::new(),
        }))
    }

    fn show(&mut self, ui: &mut Ui, repo: &Arc<Repository>, accounts: &Accounts) -> Option<Reply> {
        let source = &self.source;
        if !matches!(self.action, Prune | Bulk) {
            ui.label(RichText::new(&source.name).strong().color(BLUE));
            ui.monospace(&source.tip);
            if source.kind == RefKind::Local {
                ui.label(format!(
                    "Upstream · {}",
                    source.upstream.as_deref().unwrap_or("none")
                ));
            }
        }
        let title = self.action.title();
        match self.action {
            Rename => {
                ui.label("New local branch name");
                ui.add(TextEdit::singleline(&mut self.text).desired_width(f32::INFINITY));
                ui.label("The tip, upstream, working files and server name stay unchanged.");
                if self.text == source.short() {
                    ui.colored_label(MUTED, "Enter a new branch name.");
                    return None;
                }
                if let Err(e) = repo.check_new_branch(&self.text) {
                    ui.colored_label(AMBER, e.to_string());
                    return None;
                }
                ui.label(format!("{} → {}", source.short(), self.text));
                confirm(ui, title, false, true)
                    .then(|| self.apply(Write::Rename(self.text.clone())))
            }
            Set | Unset => {
                if self.action == Set {
                    select(ui, repo, "New upstream", RefKind::Remote, &mut self.target);
                    let Some(upstream) = &self.target else {
                        ui.colored_label(AMBER, "Fetch a remote branch first.");
                        return None;
                    };
                    ui.label(format!("{} → {}", source.short(), upstream.name));
                    if Some(&upstream.name) == source.upstream.as_ref() {
                        ui.colored_label(MUTED, "Already tracking this branch.");
                        return None;
                    }
                }
                ui.label("Only local tracking settings change. No commits will be pushed.");
                confirm(ui, title, false, true)
                    .then(|| self.apply(Write::Track(self.target.clone())))
            }
            Delete | Bulk => self.cleanup(ui, repo),
            _ => self.transfer(ui, repo, accounts),
        }
    }

    fn cleanup(&mut self, ui: &mut Ui, repo: &Arc<Repository>) -> Option<Reply> {
        if self.action == Delete && repo.branch.as_ref() == Some(&self.source.name) {
            ui.colored_label(
                AMBER,
                "Checked out here. Switch to another branch before deletion.",
            );
            return None;
        }
        if select(
            ui,
            repo,
            "Integration target",
            RefKind::Local,
            &mut self.target,
        ) {
            self.deletion = None;
            self.bulk = None;
            self.selected.clear();
        }
        let target = self.target.clone()?;
        ui.monospace(&target.tip);
        ui.label("Keep working files, index and server branches. Git can also refuse deletion if an upstream lacks commits.");
        if self.action == Bulk {
            let rows = self
                .bulk
                .get_or_insert_with(|| {
                    let (repo, target) = (repo.clone(), target.clone());
                    Read::Loading(Job::spawn(ui.ctx(), move || {
                        repo.cleanup_candidates(&target)
                    }))
                })
                .show(ui)?;
            for row in rows {
                check(ui, &mut self.selected, &row.branch, row.blocked);
            }
            if confirm(
                ui,
                &format!("Delete {} selected local branches", self.selected.len()),
                true,
                !self.selected.is_empty(),
            ) {
                let selected = rows
                    .iter()
                    .filter(|r| r.blocked.is_none() && self.selected.contains(&r.branch.name))
                    .map(|r| r.branch.clone())
                    .collect();
                let skipped = rows
                    .iter()
                    .filter_map(|r| Some(format!("Skipped {} · {}", r.branch.short(), r.blocked?)))
                    .collect();
                return Some(self.apply(Write::Bulk(target, selected, skipped)));
            }
            return None;
        }
        if target.name == self.source.name {
            ui.colored_label(AMBER, "Choose another integration target.");
            return None;
        }
        if ui.button("Compare").clicked() {
            return Some(Reply::Compare(Pair {
                source: Revision::Named(self.source.clone()),
                target: Revision::Named(target),
            }));
        }
        let review = self
            .deletion
            .get_or_insert_with(|| {
                let (repo, source, target) = (repo.clone(), self.source.clone(), target.clone());
                Read::Loading(Job::spawn(ui.ctx(), move || {
                    repo.review_deletion(&source, &target)
                }))
            })
            .show(ui)?;
        if let Some(owner) = &review.occupied {
            ui.colored_label(AMBER, owner.to_string());
            if ui.button("Open worktree").clicked() {
                return Some(Reply::Open(owner.clone()));
            }
        }
        if review.outside.count > 0 {
            let unit = if review.outside.count == 1 {
                "commit"
            } else {
                "commits"
            };
            ui.colored_label(
                AMBER,
                format!(
                    "{} {unit} outside {} · Compare for details",
                    review.outside.count,
                    target.short()
                ),
            );
            if review.outside.count > review.outside.commits.len() {
                ui.small(format!(
                    "Showing the newest {}",
                    review.outside.commits.len()
                ));
            }
            for (id, subject) in &review.outside.commits {
                ui.label(format!("{}  {subject}", &id[..8]));
            }
            return None;
        }
        ui.colored_label(TEAL, format!("Merged into {}", target.short()));
        confirm(ui, "Delete local branch", true, review.occupied.is_none())
            .then(|| self.apply(Write::Delete(target)))
    }
}
