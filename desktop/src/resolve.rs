//! Synchronized source comparison and an independently editable result.
//! A source line owns a position only while its exact text survives.
use crate::{session::Job, theme::*};
use eframe::egui::*;
use luxogit_core::{Repository, Resolution};
use std::{
    io::{Error, Result},
    path::PathBuf,
    sync::Arc,
};

pub enum Action {
    Stay,
    Close,
    Saved(PathBuf),
}

pub struct Editor {
    path: PathBuf,
    repo: Arc<Repository>,
    load: Option<Job<Document>>,
    document: Option<Document>,
    save: Option<Job<()>>,
    warning: Option<String>,
    confirm: bool,
    base: bool,
}

struct Document {
    input: Arc<Resolution>,
    comparison: Comparison,
    draft: Draft,
    undo: Vec<Draft>,
    redo: Vec<Draft>,
    crlf: bool,
}

#[derive(Clone, Debug)]
struct Draft {
    text: String,
    origins: Vec<Option<usize>>,
}

#[derive(Default)]
struct Comparison {
    lines: Vec<String>,
    rows: Vec<[Option<usize>; 2]>,
}

// A bounded longest-common-subsequence alignment gives repeated lines stable
// positions, without matching everything with identical spelling at once.
fn alignment(a: &[&str], b: &[&str]) -> Result<Vec<(usize, usize)>> {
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
        let mut origins = vec![None; result.len()];
        for (id, index) in alignment(&source, &result)? {
            origins[index] = Some(id);
        }
        Ok(Draft { text, origins })
    }
}

impl Draft {
    fn edited(&mut self, before: &Self) {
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
        self.origins = vec![None; current.len()];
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

    fn toggle(&mut self, source: &Comparison, id: usize) {
        let newline = self.text.ends_with('\n');
        let mut lines = self.text.lines().collect::<Vec<_>>();
        if let Some(at) = self.origins.iter().position(|v| *v == Some(id)) {
            self.origins.remove(at);
            lines.remove(at);
        } else {
            let at = self
                .origins
                .iter()
                .position(|v| v.is_some_and(|other| other > id))
                .unwrap_or(lines.len());
            self.origins.insert(at, Some(id));
            lines.insert(at, &source.lines[id]);
        }
        let mut text = lines.join("\n");
        if !lines.is_empty() && (newline || lines.last() == Some(&"")) {
            text.push('\n');
        }
        self.text = text;
    }
}

impl Document {
    fn new(input: Resolution) -> Result<Self> {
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
        let draft = comparison.draft(text)?;
        Ok(Self {
            input: Arc::new(input),
            comparison,
            draft,
            undo: Vec::new(),
            redo: Vec::new(),
            crlf,
        })
    }

    fn result(&self) -> String {
        if self.crlf {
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

    fn panes(&mut self, ui: &mut Ui, base: bool) {
        let input = &self.input;
        let height = (ui.available_height() * 0.49).max(64.0);
        if base {
            ui.label(RichText::new("Base").strong());
        } else {
            ui.columns(2, |cols| {
                for (col, label, name, color, empty) in [
                    (
                        0,
                        if input.progress.is_some() {
                            ""
                        } else {
                            "Current  ·  "
                        },
                        &input.current_name,
                        TEAL,
                        input.current.is_empty(),
                    ),
                    (
                        1,
                        if input.progress.is_some() {
                            ""
                        } else {
                            "Incoming  ·  "
                        },
                        &input.incoming_name,
                        BLUE,
                        input.incoming.is_empty(),
                    ),
                ] {
                    let suffix = if empty { " · Empty file" } else { "" };
                    cols[col].add(
                        Label::new(
                            RichText::new(format!("{label}{name}{suffix}"))
                                .strong()
                                .color(color),
                        )
                        .truncate(),
                    );
                }
            });
        }
        let mut toggle = None;
        ScrollArea::vertical()
            .id_salt(("sources", base))
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if base {
                    let text = match input.base.as_deref() {
                        None => "File absent",
                        Some("") => "Empty file",
                        Some(text) => text,
                    };
                    ui.monospace(text);
                    return;
                }
                let mut numbers = [0, 0];
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.spacing_mut().button_padding = vec2(5.0, 3.0);
                for (row, ids) in self.comparison.rows.iter().enumerate() {
                    let changed = ids[0] != ids[1];
                    ui.push_id(row, |ui| {
                        ui.columns(2, |cols| {
                            for (side, col) in cols.iter_mut().enumerate() {
                                let Some(id) = ids[side] else {
                                    continue;
                                };
                                numbers[side] += 1;
                                let source = &self.comparison.lines[id];
                                let on = self.draft.origins.contains(&Some(id));
                                let color = if side == 0 { TEAL } else { BLUE };
                                let sign = if !changed {
                                    " "
                                } else if on {
                                    "✓"
                                } else {
                                    "+"
                                };
                                let value = format!("{sign} {:>3}  {source}", numbers[side]);
                                let text = RichText::new(value).monospace().color(if changed {
                                    color
                                } else {
                                    MUTED
                                });
                                if changed {
                                    let button = Button::new(text)
                                        .wrap()
                                        .fill(color.gamma_multiply(if on { 0.19 } else { 0.07 }))
                                        .min_size(vec2(col.available_width(), 22.0));
                                    if col
                                        .add(button)
                                        .on_hover_text(if on {
                                            "Remove this line"
                                        } else {
                                            "Include this line"
                                        })
                                        .clicked()
                                    {
                                        toggle = Some(id);
                                    }
                                } else {
                                    col.add(Label::new(text).wrap());
                                }
                            }
                        })
                    });
                }
            });
        if let Some(id) = toggle {
            self.remember(self.draft.clone());
            self.draft.toggle(&self.comparison, id);
        }
        ui.separator();
        let mut redo = ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                || i.consume_key(Modifiers::COMMAND, Key::Y)
        });
        let mut undo = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
        ui.horizontal(|ui| {
            ui.strong("Merged file");
            ui.colored_label(MUTED, "Editable");
            undo |= ui
                .add_enabled(!self.undo.is_empty(), Button::new("Undo"))
                .clicked();
            redo |= ui
                .add_enabled(!self.redo.is_empty(), Button::new("Redo"))
                .clicked();
            if ui.button("Copy draft").clicked() {
                ui.ctx().copy_text(self.result());
            }
        });
        if undo || redo {
            self.history(redo);
        }
        ScrollArea::vertical()
            .id_salt("merged")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let before = self.draft.clone();
                let editor = TextEdit::multiline(&mut self.draft.text)
                    .code_editor()
                    .desired_rows(6)
                    .desired_width(f32::INFINITY);
                if ui.add(editor).changed() {
                    self.draft.edited(&before);
                    self.remember(before);
                }
            });
    }
}

impl Editor {
    pub fn new(ctx: &Context, repo: &Arc<Repository>, path: PathBuf) -> Self {
        let repo = repo.clone();
        let worker = repo.clone();
        let file = path.clone();
        Self {
            path,
            repo,
            load: Some(Job::spawn(ctx, move || {
                Document::new(worker.resolution(&file)?)
            })),
            document: None,
            save: None,
            warning: None,
            confirm: false,
            base: false,
        }
    }

    pub fn saving(&self) -> bool {
        self.save.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui) -> Action {
        if let Some(result) = self.load.as_ref().and_then(Job::poll) {
            self.load = None;
            match result {
                Ok(doc) => self.document = Some(doc),
                Err(error) => self.warning = Some(error.to_string()),
            }
        }
        if let Some(result) = self.save.as_ref().and_then(Job::poll) {
            self.save = None;
            match result {
                Ok(()) => return Action::Saved(self.path.clone()),
                Err(error) => self.warning = Some(error.to_string()),
            }
        }
        if self.saving() {
            ui.spinner();
            ui.label("Saving result…");
            return Action::Stay;
        }
        let mut close = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut save = false;
        ui.horizontal(|ui| {
            close |= ui.button("Back to Changes").clicked();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.document.is_some() {
                    save = primary(ui, "Save result")
                        .on_hover_text(
                            "Write the working copy. Review and stage separately in Changes.",
                        )
                        .clicked();
                    ui.toggle_value(&mut self.base, "Base");
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        Label::new(
                            RichText::new(format!(
                                "{}  ·  {}",
                                self.document.as_ref().map_or_else(
                                    || "Conflict".to_owned(),
                                    |doc| match doc.input.progress {
                                        Some((current, total)) =>
                                            format!("Rebase · {current} of {total}"),
                                        None => doc.input.operation.to_owned(),
                                    }
                                ),
                                self.path.display()
                            ))
                            .size(17.0)
                            .strong(),
                        )
                        .truncate(),
                    );
                });
            });
        });
        if let Some(warning) = &self.warning {
            ui.colored_label(AMBER, warning);
        }
        let Some(doc) = &mut self.document else {
            if self.load.is_some() {
                ui.spinner();
            }
            return if close { Action::Close } else { Action::Stay };
        };
        if close {
            if doc.result() == doc.input.draft {
                return Action::Close;
            }
            self.confirm = true;
        }
        if self.confirm {
            let mut discard = false;
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(AMBER, "Discard unsaved edits?");
                discard = ui.button("Discard edits").clicked();
                if ui.button("Keep editing").clicked() {
                    self.confirm = false;
                }
            });
            if discard {
                return Action::Close;
            }
        }
        doc.panes(ui, self.base);
        if save {
            let repo = self.repo.clone();
            let input = doc.input.clone();
            let draft = doc.result();
            self.save = Some(Job::spawn(ui.ctx(), move || {
                repo.save_resolution(&input, &draft)
            }));
            ui.ctx().request_repaint();
        }
        Action::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!draft.origins.contains(&Some(1)));
        draft.toggle(&compare, 1);
        assert_eq!(
            draft.text,
            "header\nCustom\nPrint\nShare\n\ncompact = true\n"
        );
    }
}
