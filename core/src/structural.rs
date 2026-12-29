//! Read-only Difftastic previews. Git still owns path status, line counts and
//! every actionable patch. Only pass validated ranges into original blob text
//! to the renderer, never terminal output or a path from the JSON.
use crate::{Change, Diff, Repository};
use serde::Deserialize;
use std::{
    collections::HashMap,
    io::{Error, Result},
    ops::Range,
    sync::atomic::AtomicBool,
};

mod process;
pub use process::VERSION as DIFFTASTIC_VERSION;

pub fn check_difftastic() -> Result<std::path::PathBuf> {
    process::executable(&AtomicBool::new(false))
}

#[derive(Debug)]
pub struct DifftasticUnavailable(Error);

impl std::fmt::Display for DifftasticUnavailable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(out)
    }
}

impl std::error::Error for DifftasticUnavailable {}

#[derive(Debug)]
pub struct Line {
    pub number: usize,
    pub text: String,
    pub changes: Vec<Range<usize>>,
}

#[derive(Debug)]
pub struct StructuralDiff {
    pub language: String,
    /// Aligned old and new sides. Two absent lines mark folded context.
    pub rows: Vec<[Option<Line>; 2]>,
}

impl Diff {
    pub fn structural_diff(
        &self,
        repo: &Repository,
        file: &Change,
        cancel: &AtomicBool,
    ) -> Result<StructuralDiff> {
        if !matches!(file.status, 'M' | 'R') {
            return Err(Error::other("This change needs the Git patch."));
        }
        let tool = process::executable(cancel).map_err(|error| {
            if error.kind() == std::io::ErrorKind::Interrupted {
                error
            } else {
                Error::other(DifftasticUnavailable(error))
            }
        })?;
        let [before, after] = self.texts(repo, file, cancel)?;
        let json = process::compare(&tool, &file.path, &before, &after, cancel)?;
        parse(&before, &after, &json)
    }
}

type Pair = [Option<usize>; 2];

#[derive(Deserialize)]
struct Report {
    status: String,
    language: String,
    #[serde(default)]
    aligned_lines: Vec<Pair>,
    #[serde(default)]
    chunks: Vec<Vec<Row>>,
}

#[derive(Deserialize)]
struct Row {
    lhs: Option<Side>,
    rhs: Option<Side>,
}

#[derive(Deserialize)]
struct Side {
    line_number: usize,
    changes: Vec<Span>,
}

#[derive(Deserialize)]
struct Span {
    start: usize,
    end: usize,
    content: String,
}

fn invalid() -> Error {
    Error::other("Difftastic returned an incompatible comparison.")
}

fn parse(before: &str, after: &str, json: &[u8]) -> Result<StructuralDiff> {
    let report: Report = serde_json::from_slice(json).map_err(|_| invalid())?;
    if report.language == "Text" || report.language.starts_with("Text (") {
        return Err(Error::other("Difftastic used a plain text comparison."));
    }
    match report.status.as_str() {
        "unchanged" => {
            return Err(Error::other(
                "No structural changes. Git shows the text changes.",
            ));
        }
        "changed" => {}
        "created" | "deleted" => return Err(Error::other("One side is empty.")),
        _ => return Err(invalid()),
    }
    if report.language.is_empty() || report.language == "Binary" {
        return Err(invalid());
    }
    let source = [before, after].map(|s| s.lines().collect::<Vec<_>>());
    // Chunk order can differ from display order. Index by both coordinates,
    // then walk the alignment so insertions appear in their original place.
    let mut highlights = HashMap::new();
    for row in report.chunks.into_iter().flatten() {
        let sides = [row.lhs, row.rhs];
        let key = sides
            .each_ref()
            .map(|side| side.as_ref().map(|s| s.line_number));
        let mut ranges = [Vec::new(), Vec::new()];
        for (i, side) in sides.into_iter().enumerate() {
            let Some(side) = side else { continue };
            let line = source[i].get(side.line_number).ok_or_else(invalid)?;
            let mut last = 0;
            for span in side.changes {
                let range = span.start..span.end;
                if range.is_empty()
                    || range.start < last
                    || line.get(range.clone()) != Some(&span.content)
                {
                    return Err(invalid());
                }
                last = range.end;
                ranges[i].push(range);
            }
        }
        if ranges.iter().any(|side| !side.is_empty()) && highlights.insert(key, ranges).is_some() {
            return Err(invalid());
        }
    }

    const CONTEXT: usize = 3;
    let alignment = report.aligned_lines;
    let mut visible = vec![false; alignment.len()];
    let mut next = [0; 2];
    for (row, pair) in alignment.iter().enumerate() {
        if *pair == [None, None] {
            return Err(invalid());
        }
        for (i, index) in pair.iter().enumerate() {
            if let Some(n) = index {
                // 0.72 also emits a virtual end-of-file line on some inputs.
                if *n != next[i] || *n > source[i].len() {
                    return Err(invalid());
                }
                next[i] += 1;
            }
        }
        if highlights.contains_key(pair) {
            let end = (row + CONTEXT + 1).min(alignment.len());
            visible[row.saturating_sub(CONTEXT)..end].fill(true);
        }
    }
    if highlights.is_empty() || (0..2).any(|i| next[i] < source[i].len()) {
        return Err(invalid());
    }

    let mut rows = Vec::new();
    let mut folded = false;
    for (pair, keep) in alignment.into_iter().zip(visible) {
        if !keep {
            folded = true;
            continue;
        }
        let mut ranges = highlights.remove(&pair).unwrap_or_default();
        let row = [0, 1].map(|i| {
            let n = pair[i]?;
            Some(Line {
                number: n + 1,
                text: (*source[i].get(n)?).to_owned(),
                changes: std::mem::take(&mut ranges[i]),
            })
        });
        if row.iter().all(Option::is_none) {
            continue;
        }
        if folded {
            rows.push([None, None]);
            folded = false;
        }
        rows.push(row);
    }
    if !highlights.is_empty() {
        return Err(invalid());
    }
    Ok(StructuralDiff {
        language: report.language,
        rows,
    })
}

#[cfg(test)]
mod tests;
