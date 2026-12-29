//! Path and contents are independent. Confirm all three index paths before
//! writing anything, then leave staging to the Changes panel.
use super::*;
use luxogit_core::{
    ConflictChoice::{Current, Incoming},
    RenameConflict,
};
use std::path::Path;

pub(super) enum Command {
    Stay,
    Close,
    Reload,
    Save(ConflictChoice, ConflictChoice),
}

pub(super) struct Review {
    pub input: Arc<RenameConflict>,
    previews: [String; 2],
    target: Option<ConflictChoice>,
    content: Option<ConflictChoice>,
    confirm: bool,
}

impl Review {
    pub fn new(input: RenameConflict) -> Self {
        let selected = input.selected();
        let text = [Current, Incoming].map(|side| {
            std::str::from_utf8(input.version(side).1)
                .ok()
                .filter(|s| !s.contains('\0'))
        });
        let first = match text {
            [Some(a), Some(b)] if a != b => {
                a.lines().zip(b.lines()).take_while(|(l, r)| l == r).count()
            }
            _ => 0,
        };
        let previews = text.map(|s| match s {
            None => "Binary or non-UTF-8".to_owned(),
            Some("") => "Empty file".to_owned(),
            Some(s) => s
                .lines()
                .nth(first)
                .map(|line| {
                    format!(
                        "{} · {}",
                        first + 1,
                        line.chars().take(100).collect::<String>()
                    )
                })
                .unwrap_or_else(|| "End of file".to_owned()),
        });
        Self {
            input: Arc::new(input),
            previews,
            target: selected.map(|s| s.0),
            content: selected.map(|s| s.1),
            confirm: false,
        }
    }

    pub fn destination(&self) -> &Path {
        self.input
            .destination(self.target.expect("confirmed rename"))
    }

    fn side(&mut self, ui: &mut Ui, side: ConflictChoice) {
        let (label, name, color) = match side {
            Current => ("Current", &self.input.current_name, bars::CURRENT),
            Incoming => ("Incoming", &self.input.incoming_name, bars::INCOMING),
        };
        let (id, bytes) = self.input.version(side);
        Frame::new()
            .fill(PANEL)
            .stroke((1., LINE))
            .inner_margin(10)
            .corner_radius(6)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new(format!("{label} · {name}"))
                        .font(bold(14.))
                        .color(color),
                );
                ui.monospace(self.input.destination(side).to_string_lossy().as_ref());
                ui.selectable_value(&mut self.target, Some(side), format!("{label} path"));
                ui.separator();
                ui.label(
                    RichText::new(format!("{} bytes   ·   {}", bytes.len(), &id[..10]))
                        .monospace()
                        .size(12.)
                        .color(MUTED),
                )
                .on_hover_text(id);
                let preview = &self.previews[usize::from(side == Incoming)];
                ui.add(Label::new(RichText::new(preview).monospace().size(12.)).truncate())
                    .on_hover_text(preview);
                ui.selectable_value(&mut self.content, Some(side), format!("{label} contents"));
            });
    }

    pub fn show(&mut self, ui: &mut Ui, warning: Option<&str>, escape: bool) -> Command {
        let mut action = Command::Stay;
        let mut panel =
            crate::workspace::pane(ui, ui.available_rect_before_wrap().shrink(14.), "rename");
        ScrollArea::vertical().auto_shrink(false).show(&mut panel, |ui| {
            ui.spacing_mut().item_spacing.y = 6.;
            ui.horizontal_wrapped(|ui| {
                if ui.button("Back to Changes").clicked() || (escape && !self.confirm) {
                    action = Command::Close;
                }
                ui.label(RichText::new("Competing renames").font(bold(18.)).color(INK));
            });
            ui.monospace(format!("Original · {}", self.input.original().display()));
            if let Some(message) = warning {
                ui.colored_label(AMBER, message);
                if ui.button("Start fresh review").clicked() {
                    action = Command::Reload;
                }
            }
            let staged = self.input.staged();
            if staged {
                ui.colored_label(TEAL, "Rename staged. Review the index in Changes.");
            } else {
                ui.label("Choose a destination and the complete file to keep. They can come from different branches.");
            }
            ui.add_enabled_ui(!staged && warning.is_none() && !self.confirm, |ui| {
                if ui.available_width() >= 500. {
                    ui.columns(2, |cols| {
                        self.side(&mut cols[0], Current);
                        self.side(&mut cols[1], Incoming);
                    });
                } else {
                    self.side(ui, Current);
                    self.side(ui, Incoming);
                }
                if !staged {
                    let ready = self.target.is_some() && self.content.is_some();
                    if ui.add_enabled(ready, Button::new("Review removals…")).clicked() {
                        self.confirm = true;
                    }
                }
            });
        });
        if self.confirm
            && let (Some(target), Some(content)) = (self.target, self.content)
        {
            let other = if target == Current { Incoming } else { Current };
            let (id, bytes) = self.input.version(content);
            let modal = Modal::new(ui.id().with("confirm rename")).show(ui.ctx(), |ui| {
                ui.set_width(380.);
                ui.label(RichText::new("Save this rename?").font(bold(17.)));
                ui.monospace(format!("Keep · {}", self.destination().display()));
                ui.label(format!("{content:?} contents · {} bytes · {}", bytes.len(), &id[..10]));
                ui.monospace(format!("From · {}", self.input.destination(content).display()));
                ui.separator();
                ui.colored_label(CORAL, format!("Remove · {}", self.input.destination(other).display()));
                ui.label(format!("Keep the original path absent · {}", self.input.original().display()));
                ui.label("Saving updates the working files. Stage in Changes to resolve all three index entries together.");
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }
                    ui.button("Save result").clicked()
                }).inner
            });
            if modal.inner {
                action = Command::Save(target, content);
            }
            if modal.inner || escape || modal.should_close() {
                self.confirm = false;
            }
        }
        action
    }
}
