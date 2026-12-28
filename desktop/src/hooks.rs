//! One decision per hook and operation. Only the Git worker waits for the dialog.
use eframe::egui::{Context, Id, Modal, ScrollArea, Ui};
use luxogit_core::{Hook, HookIdentity};
use std::{
    collections::BTreeMap,
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
    sync::mpsc,
};

pub type Policies = BTreeMap<PathBuf, BTreeMap<String, Policy>>;

// Older profiles stored one post-checkout policy per worktree.
pub fn deserialize<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> std::result::Result<Policies, D::Error> {
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Legacy(Policy),
        Named(BTreeMap<String, Policy>),
    }
    Ok(BTreeMap::<PathBuf, Saved>::deserialize(de)?
        .into_iter()
        .map(|(root, saved)| {
            (
                root,
                match saved {
                    Saved::Named(map) => map,
                    Saved::Legacy(value) => BTreeMap::from([("post-checkout".into(), value)]),
                },
            )
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Policy {
    Block,
    Allow(HookIdentity),
}

pub fn settings(ui: &mut Ui, root: &Path, policies: &mut Policies) {
    ui.add_space(8.);
    crate::accounts::sheet::heading(ui, "Git hooks");
    let key = ui.id().with(("event", root));
    let mut name = ui
        .data(|d| d.get_temp::<String>(key))
        .unwrap_or_else(|| "post-checkout".into());
    eframe::egui::ComboBox::from_id_salt(key)
        .selected_text(&name)
        .show_ui(ui, |ui| {
            for &event in luxogit_core::HOOKS {
                let mode = match policies.get(root).and_then(|m| m.get(event)) {
                    Some(Policy::Allow(_)) => "Allowed",
                    Some(Policy::Block) => "Blocked",
                    None => "Ask",
                };
                ui.selectable_value(&mut name, event.into(), format!("{event} · {mode}"));
            }
        });
    ui.data_mut(|d| d.insert_temp(key, name.clone()));
    let policy = policies.get(root).and_then(|m| m.get(&name)).cloned();
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(policy.is_none(), "Ask before running")
            .clicked()
            && let Some(map) = policies.get_mut(root)
        {
            map.remove(&name);
            if map.is_empty() {
                policies.remove(root);
            }
        }
        if ui
            .selectable_label(matches!(policy, Some(Policy::Block)), "Block")
            .clicked()
        {
            policies
                .entry(root.into())
                .or_default()
                .insert(name, Policy::Block);
        }
    });
    if let Some(Policy::Allow(hook)) = policy {
        ui.label(format!("Allowed · {}", hook.path.display()));
    } else {
        crate::accounts::sheet::note(
            ui,
            "Ask lets you review and allow this hook when needed. Block stops operations that may run it.",
        );
    }
}

struct Prompt {
    hook: Hook,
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
    ) -> (Self, impl Fn(Hook) -> Result<()> + use<>) {
        let (sender, receiver) = mpsc::channel();
        let policy = policies.get(root).cloned();
        let ctx = ctx.clone();
        let authorize = move |hook: Hook| {
            match policy.as_ref().and_then(|m| m.get(&hook.name)) {
                Some(Policy::Block) => {
                    return Err(Error::other(format!(
                        "{} is blocked in Settings → Repository → Git hooks.",
                        hook.name
                    )));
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
            Err(Error::new(ErrorKind::Interrupted, "Operation cancelled"))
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
        let modal = Modal::new(Id::new(("Git hook",&prompt.hook.name))).show(ctx, |ui| {
            ui.set_width(460.);
            ui.heading(format!("Allow {}?",prompt.hook.name));
            ui.label(self.root.display().to_string());
            ui.monospace(prompt.hook.identity.path.display().to_string());
            if policies.get(&self.root).is_some_and(|m|m.contains_key(&prompt.hook.name)) { ui.label("The previously approved hook has changed."); }
            ui.label("This operation may run this hook more than once. Hooks can run arbitrary commands and access credentials available to Git. Approval covers this file. Scripts it calls can change without another prompt.");
            ui.collapsing("View hook", |ui| {
                ScrollArea::both().max_height(240.).show(ui, |ui| {
                    ui.monospace(String::from_utf8_lossy(&prompt.hook.contents).as_ref());
                });
            });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cancel").clicked() { decision = Some(false); }
                if ui.button("Allow once").clicked() { decision = Some(true); }
                if ui.button("Always allow for this repository").clicked() {
                    policies.entry(self.root.clone()).or_default().insert(prompt.hook.name.clone(), Policy::Allow(prompt.hook.identity.clone()));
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hook_policy_migrates_checkout_without_trusting_other_events() {
        let old = serde_json::json!({"checkout_hooks":{"repo":{"Allow":{
            "path":"hooks/post-checkout","resolved":"hooks/post-checkout","digest":vec![1;32]
        }}}});
        let mut profile: crate::profile::Profile = serde_json::from_value(old).unwrap();
        let map = profile.git_hooks.get_mut(Path::new("repo")).unwrap();
        assert!(matches!(map.get("post-checkout"), Some(Policy::Allow(_))));
        assert!(!map.contains_key("pre-push"));
        map.insert("pre-push".into(), Policy::Block);
        let saved = serde_json::to_value(&profile).unwrap();
        let restored: crate::profile::Profile = serde_json::from_value(saved).unwrap();
        assert_eq!(restored.git_hooks, profile.git_hooks);
    }
}
