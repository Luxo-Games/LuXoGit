//! Project Git hunk coordinates onto the full text without inserting patch
//! markers into the editable buffer. A deletion sits between two lines.
#[derive(Default)]
pub(crate) struct Marks {
    pub added: Vec<usize>,
    pub removed_before: Vec<usize>,
    pub deleted_file: bool,
}

impl Marks {
    pub fn new<'a>(lines: impl Iterator<Item = &'a str>, deleted_file: bool) -> Self {
        let mut marks = Self {
            deleted_file,
            ..Default::default()
        };
        let mut row = None;
        for line in lines {
            if line.starts_with("@@ ") {
                row = line
                    .split_ascii_whitespace()
                    .nth(2)
                    .and_then(|range| range.strip_prefix('+'))
                    .and_then(|range| {
                        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
                        start
                            .parse::<usize>()
                            .ok()?
                            .checked_sub(usize::from(count != "0"))
                    });
            } else if line.starts_with("diff --git ") {
                row = None;
            } else if let Some(i) = &mut row {
                match line.as_bytes().first() {
                    Some(b'+') => {
                        marks.added.push(*i);
                        *i += 1;
                    }
                    // A blank context row may have no prefix (diff.suppressBlankEmpty).
                    Some(b' ') | None => *i += 1,
                    Some(b'-') if marks.removed_before.last() != Some(i) => {
                        marks.removed_before.push(*i)
                    }
                    _ => {}
                }
            }
        }
        marks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gutter_tracks_replacements_zero_context_and_separate_hunks() {
        let patch = "--- a/x\n+++ b/x\n@@ -1,3 +1,2 @@\n a\n-b\n-c\n+d\n@@ -10 +8,0 @@\n-e\n@@ -15 +13 @@\n-f\n+g";
        let marks = Marks::new(patch.lines(), false);
        assert_eq!(marks.added, [1, 12]);
        assert_eq!(marks.removed_before, [1, 8, 12]);
    }
}
