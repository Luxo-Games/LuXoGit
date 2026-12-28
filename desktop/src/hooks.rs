//! One decision per checkout. Only the Git worker waits for the dialog.
use eframe::egui::{Context, Id, Modal, ScrollArea, Ui};
use luxogit_core::{CheckoutHook, HookIdentity};
use std::{
    collections::BTreeMap,
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
    sync::mpsc,
};

pub type Policies = BTreeMap<PathBuf, Policy>;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Policy {
    Block,
    Allow(HookIdentity),
}

pub fn settings(ui: &mut Ui, root: &Path, policies: &mut Policies) {
    ui.add_space(8.);
    crate::accounts::sheet::heading(ui, "Git hooks");
    ui.horizontal_wrapped(|ui| {
        ui.label("post-checkout");
        if ui
            .selectable_label(!policies.contains_key(root), "Ask before running")
            .clicked()
        {
            policies.remove(root);
        }
        if ui
            .selectable_label(matches!(policies.get(root), Some(Policy::Block)), "Block")
            .clicked()
        {
            policies.insert(root.into(), Policy::Block);
        }
    });
    if let Some(Policy::Allow(hook)) = policies.get(root) {
        ui.label(format!("Allowed · {}", hook.path.display()));
    } else {
        crate::accounts::sheet::note(
            ui,
            "Choose Ask to review and allow a hook on your next checkout. Block prevents checkout when a hook is present.",
        );
    }
}

struct Prompt {
    hook: CheckoutHook,
    answer: mpsc::Sender<bool>,
}

pub struct Dialog {
    root: PathBuf,
    receiver: mpsc::Receiver<Prompt>,
    pending: Option<Prompt>,
}

impl Dialog {
    pub fn new(
        ctx: &Context,
        root: &Path,
        policies: &Policies,
    ) -> (Self, impl Fn(CheckoutHook) -> Result<()> + use<>) {
        let (sender, receiver) = mpsc::channel();
        let policy = policies.get(root).cloned();
        let ctx = ctx.clone();
        let authorize = move |hook: CheckoutHook| {
            match &policy {
                Some(Policy::Block) => {
                    return Err(Error::other(
                        "post-checkout is blocked in Settings → Repository → Git hooks.",
                    ));
                }
                Some(Policy::Allow(id)) if *id == hook.identity => return Ok(()),
                _ => {}
            }
            let (answer, response) = mpsc::channel();
            if sender.send(Prompt { hook, answer }).is_ok() {
                ctx.request_repaint();
                if response.recv() == Ok(true) {
                    return Ok(());
                }
            }
            Err(Error::new(ErrorKind::Interrupted, "Checkout cancelled"))
        };
        (
            Self {
                root: root.into(),
                receiver,
                pending: None,
            },
            authorize,
        )
    }

    pub fn show(&mut self, ctx: &Context, policies: &mut Policies) {
        if self.pending.is_none() {
            self.pending = self.receiver.try_recv().ok();
        }
        let Some(prompt) = &self.pending else { return };
        let mut decision = None;
        let modal = Modal::new(Id::new("checkout hook")).show(ctx, |ui| {
            ui.set_width(460.);
            ui.heading("Run post-checkout?");
            ui.label(self.root.display().to_string());
            ui.monospace(prompt.hook.identity.path.display().to_string());
            if policies.contains_key(&self.root) { ui.label("The previously approved hook has changed."); }
            ui.label("Hooks can run arbitrary commands. Approval covers this file. Scripts it calls can change without another prompt.");
            ui.collapsing("View hook", |ui| {
                ScrollArea::both().max_height(240.).show(ui, |ui| {
                    ui.monospace(String::from_utf8_lossy(&prompt.hook.contents).as_ref());
                });
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cancel").clicked() { decision = Some(false); }
                if ui.button("Allow once").clicked() { decision = Some(true); }
                if ui.button("Always allow for this repository").clicked() {
                    policies.insert(self.root.clone(), Policy::Allow(prompt.hook.identity.clone()));
                    decision = Some(true);
                }
            });
        });
        if decision.is_some() || modal.should_close() {
            let _ = self
                .pending
                .take()
                .unwrap()
                .answer
                .send(decision.unwrap_or(false));
        }
    }
}
