//! The Folio shortcut only combines independent additions to one simple
//! toolbar array. It never rewrites an assignment edited by hand.
use super::{Comparison, Draft, Origin};
use std::collections::BTreeSet;

pub(super) struct Toolbar {
    left: usize,
    right: usize,
    combined: String,
}

fn assignment(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("items")
        .is_some_and(|rest| rest.trim_start().starts_with('='))
}

fn toolbar_lines(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut toolbar = false;
    text.lines().enumerate().filter_map(move |(index, line)| {
        if line.trim_start().starts_with('[') {
            toolbar = line.trim() == "[toolbar]";
        }
        (toolbar && assignment(line)).then_some(index)
    })
}

fn items(text: &str) -> Option<(&str, Vec<String>)> {
    let mut toolbar = false;
    let mut found = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.contains("\"\"\"") || trimmed.contains("'''") {
            return None;
        }
        if trimmed.starts_with('[') {
            toolbar = trimmed == "[toolbar]";
        }
        if !assignment(line) {
            continue;
        }
        if !toolbar || found.is_some() || line.contains('\\') {
            return None;
        }
        let array = line.strip_prefix("items = ")?;
        let values = serde_json::from_str::<Vec<String>>(array).ok()?;
        if values
            .iter()
            .any(|name| name.is_empty() || name.chars().any(char::is_control))
            || values.iter().collect::<BTreeSet<_>>().len() != values.len()
        {
            return None;
        }
        found = Some((line, values));
    }
    found
}

impl Toolbar {
    pub(super) fn new(
        comparison: &Comparison,
        base: &str,
        current: &str,
        incoming: &str,
    ) -> Option<Self> {
        let (_, common) = items(base)?;
        let (a, mut names) = items(current)?;
        let (b, other) = items(incoming)?;
        if !names.starts_with(&common)
            || !other.starts_with(&common)
            || common.len() >= names.len()
            || common.len() >= other.len()
        {
            return None;
        }
        let (left, right) = comparison.rows.iter().find_map(|row| match *row {
            [Some(x), Some(y)]
                if x != y && comparison.lines[x] == a && comparison.lines[y] == b =>
            {
                Some((x, y))
            }
            _ => None,
        })?;
        let shared = names.iter().zip(&other).take_while(|(a, b)| a == b).count();
        let added = names[shared..].iter().collect::<BTreeSet<_>>();
        if added.is_empty()
            || shared == other.len()
            || other[shared..].iter().any(|name| added.contains(name))
        {
            return None;
        }
        names.extend(other.into_iter().skip(shared));
        let labels = names
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ");
        Some(Self {
            left,
            right,
            combined: format!("items = [{labels}]"),
        })
    }

    pub(super) fn restore(&self, draft: &mut Draft) {
        if let Some((line, _)) = items(&draft.text)
            && line == self.combined
            && let Some(index) = toolbar_lines(&draft.text).next()
        {
            draft.origins[index] = Origin::Combined(self.left, self.right);
        }
    }

    pub(super) fn duplicate(&self, draft: &Draft) -> bool {
        toolbar_lines(&draft.text).nth(1).is_some()
    }

    pub(super) fn eligible(&self, draft: &Draft) -> bool {
        let mut lines = toolbar_lines(&draft.text).peekable();
        lines.peek().is_some()
            && lines.all(
                |i| matches!(draft.origins[i],Origin::Line(id) if id==self.left || id==self.right),
            )
    }

    pub(super) fn combine(&self, draft: &Draft) -> Option<Draft> {
        if !self.eligible(draft) {
            return None;
        }
        let mut rows = toolbar_lines(&draft.text).peekable();
        let mut found = false;
        let mut merged = Draft {
            text: String::with_capacity(draft.text.len()),
            origins: Vec::new(),
            final_newline: draft.final_newline,
            crlf: draft.crlf,
            chosen: None,
        };
        for (i, (line, &origin)) in draft
            .text
            .split_inclusive('\n')
            .zip(&draft.origins)
            .enumerate()
        {
            if rows.next_if_eq(&i).is_some() {
                if !found {
                    merged.text.push_str(&self.combined);
                    if line.ends_with('\n') {
                        merged.text.push('\n');
                    }
                    merged.origins.push(Origin::Combined(self.left, self.right));
                    found = true;
                }
            } else {
                merged.text.push_str(line);
                merged.origins.push(origin);
            }
        }
        if !draft.text.ends_with('\n')
            && merged.text.ends_with('\n')
            && !merged.text.ends_with("\n\n")
        {
            merged.text.pop();
        }
        found.then_some(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: &str = "[toolbar]\nitems = [\"Open\", \"Save\"]\ncompact = false\n";
    const LEFT: &str = "[toolbar]\nitems = [\"Open\", \"Save\", \"Print\"]\ncompact = false\n";
    const RIGHT: &str = "[toolbar]\nitems = [\"Open\", \"Save\", \"Share\"]\ncompact = false\n";
    const BOTH: &str =
        "[toolbar]\nitems = [\"Open\", \"Save\", \"Print\", \"Share\"]\ncompact = true\n";

    fn source() -> (Comparison, Toolbar) {
        let c = Comparison::new(LEFT, RIGHT).unwrap();
        let t = Toolbar::new(&c, BASE, LEFT, RIGHT).unwrap();
        (c, t)
    }

    #[test]
    fn hunk_replaces_the_combined_assignment_once() {
        let (source, toolbar) = source();
        let mut draft = source.draft(BOTH.into()).unwrap();
        toolbar.restore(&mut draft);
        assert_eq!(draft.choose_hunk(&source, &source.blocks[0], 1), Some(1));
        assert_eq!(draft.text, RIGHT.replace("false", "true"));
        assert_eq!(draft.origins[1], Origin::Line(toolbar.right));
    }

    #[test]
    fn joins_either_or_both_choices_and_reopens_without_losing_edits() {
        let (c, t) = source();
        let mut draft = c.draft(LEFT.into()).unwrap();
        let before = draft.clone();
        draft.text = draft.text.replace("false", "true");
        draft.edited(&before);
        assert_eq!(t.combine(&draft).unwrap().text, BOTH);
        draft.toggle(&c, t.right);
        assert!(t.duplicate(&draft));
        let combined = t.combine(&draft).unwrap();
        assert_eq!(combined.text, BOTH);
        let mut reopened = c.draft(combined.text).unwrap();
        t.restore(&mut reopened);
        assert!(t.combine(&reopened).is_none());
        reopened.toggle(&c, t.left);
        assert_eq!(reopened.text, RIGHT.replace("false", "true"));
        assert_eq!(t.combine(&reopened).unwrap().text, BOTH);
    }

    #[test]
    fn unrelated_keys_and_final_newline_are_preserved() {
        let (c, t) = source();
        let text = format!("{LEFT}\n[other]\nitems = [5]");
        let draft = c.draft(text).unwrap();
        assert!(!t.duplicate(&draft));
        let result = t.combine(&draft).unwrap();
        assert!(
            result
                .text
                .ends_with("compact = false\n\n[other]\nitems = [5]")
        );
        let renamed = c.draft(LEFT.replace("toolbar", "renamed")).unwrap();
        assert!(t.combine(&renamed).is_none());
    }

    #[test]
    fn manual_assignments_are_never_overwritten() {
        let (c, t) = source();
        let mut draft = c.draft(LEFT.into()).unwrap();
        draft.toggle(&c, t.right);
        let before = draft.clone();
        draft.text = draft.text.replace("Print", "Export");
        draft.edited(&before);
        assert!(t.combine(&draft).is_none());
        assert!(draft.text.contains("Export"));
    }

    #[test]
    fn rejects_removals_reorders_nested_values_and_multiple_assignments() {
        for changed in [
            LEFT.replace("\"Save\", ", ""),
            LEFT.replace("Save", "Edit"),
            LEFT.replace("\"Print\"", "[\"Print\"]"),
            LEFT.replace("\"Print\"", "\"Print\", \"Print\""),
            format!("{LEFT}items = []\n"),
            LEFT.replace("toolbar", "unrelated"),
        ] {
            let comparison = Comparison::new(&changed, RIGHT).unwrap();
            assert!(Toolbar::new(&comparison, BASE, &changed, RIGHT).is_none());
        }
    }
}
