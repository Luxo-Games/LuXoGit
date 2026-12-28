use std::path::{Path, PathBuf};

/// A contiguous group of descendants in paths sorted by component.
/// A single chain of directories shares one row in both file trees.
pub struct Folder {
    pub path: PathBuf,
    pub name: String,
    pub count: usize,
    pub level: usize,
}

impl Folder {
    /// Return None when the next row is an individual file.
    pub fn first<'a>(
        mut paths: impl Iterator<Item = &'a Path>,
        depth: usize,
        level: usize,
    ) -> Option<Self> {
        if depth >= 32 {
            return None;
        }
        let first = paths.next()?;
        let mut parts = first.iter().skip(level);
        let name = parts.next()?;
        parts.next()?;

        let mut count = 1;
        let mut last = first;
        for path in paths.take_while(|path| path.iter().nth(level) == Some(name)) {
            last = path;
            count += 1;
        }
        let common = first
            .parent()?
            .iter()
            .zip(last.parent()?.iter())
            .take_while(|(a, b)| a == b)
            .count();
        Some(Self {
            path: first.iter().take(common).collect(),
            name: first
                .iter()
                .skip(level)
                .take(common - level)
                .map(|p| p.to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
            count,
            level: common,
        })
    }
}
