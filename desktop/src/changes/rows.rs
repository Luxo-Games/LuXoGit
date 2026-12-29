//! Project one immutable status into display order. Folds affect range
//! selection, but only filtering changes the counts in the commit composer.
use super::*;
use crate::{
    file_tree::Folder,
    workspace::{FileOrder, Preferences},
};

const FILE_HEIGHT: f32 = 32.;
const FOLDER_HEIGHT: f32 = 26.;

pub(super) struct Projection {
    filter: String,
    pub tree: bool,
    order: FileOrder,
    pub groups: [Group; 2],
    pub missing_saved: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Group {
    pub total: usize,
    pub matched: usize,
    pub estimate: f32,
    pub height: f32,
    pub rows: Vec<Row>,
    pub unresolved: bool,
    pub focused: Option<usize>,
}

pub(super) struct Row {
    pub top: f32,
    pub depth: usize,
    pub item: Item,
}

pub(super) enum Item {
    File(usize),
    Folder(Box<Folder>, bool),
}

impl Row {
    pub fn height(&self) -> f32 {
        match self.item {
            Item::File(_) => FILE_HEIGHT,
            Item::Folder(..) => FOLDER_HEIGHT,
        }
    }

    pub fn file<'a>(&self, files: &'a [WorkingFile]) -> Option<&'a WorkingFile> {
        match self.item {
            Item::File(index) => Some(&files[index]),
            Item::Folder(..) => None,
        }
    }

    pub fn path<'a>(&'a self, files: &'a [WorkingFile]) -> &'a Path {
        match &self.item {
            Item::File(index) => &files[*index].path,
            Item::Folder(folder, _) => &folder.path,
        }
    }
}

impl Projection {
    pub fn matches(&self, changes: &Changes, prefs: &Preferences) -> bool {
        self.filter == changes.filter && self.tree == prefs.tree && self.order == prefs.file_order
    }

    pub fn new(changes: &Changes, status: &WorkingChanges, prefs: &Preferences) -> Self {
        let needle = changes.filter.to_lowercase();
        let files = &status.files;
        let mut groups = [Group::default(), Group::default()];
        let mut indices = [Vec::new(), Vec::new()];
        for index in status.review_indices(&changes.saved) {
            let file = &files[index];
            let matches = |p: &PathBuf| p.to_string_lossy().to_lowercase().contains(&needle);
            let matched = needle.is_empty()
                || matches(&file.path)
                || status
                    .rename_paths(&file.path)
                    .is_some_and(|paths| paths.iter().any(matches));
            for (i, side) in [Unstaged, Staged].into_iter().enumerate() {
                if status_for(file, side).is_some() {
                    groups[i].total += 1;
                    if matched {
                        indices[i].push(index);
                    }
                }
            }
        }
        for (i, side) in [Unstaged, Staged].into_iter().enumerate() {
            let group = &mut groups[i];
            let indices = &mut indices[i];
            group.matched = indices.len();
            group.unresolved = unresolved(changes, files, indices);
            if prefs.tree {
                // The status map already orders paths by component.
                group.tree(changes, files, side, indices, 0, 0);
            } else {
                let key = |i: usize| {
                    (
                        files[i].path.as_path(),
                        status_for(&files[i], side).unwrap(),
                    )
                };
                indices.sort_by(|&a, &b| prefs.file_order.compare(key(a), key(b)));
                for &index in indices.iter() {
                    group.push(Item::File(index), 0);
                }
            }
            // Keep the automatic split independent of manual folds.
            let mut previous = None;
            group.estimate = 48.;
            for &index in indices.iter().take(10) {
                let parent = files[index].path.parent();
                if prefs.tree
                    && parent != previous
                    && parent.is_some_and(|p| !p.as_os_str().is_empty())
                {
                    group.estimate += FOLDER_HEIGHT;
                }
                previous = parent;
                group.estimate += FILE_HEIGHT;
            }
        }
        Self {
            filter: changes.filter.clone(),
            tree: prefs.tree,
            order: prefs.file_order,
            groups,
            missing_saved: changes
                .saved
                .iter()
                .enumerate()
                .filter_map(|(i, path)| working_file(files, path).is_none().then_some(i))
                .collect(),
        }
    }
}

fn unresolved(changes: &Changes, files: &[WorkingFile], indices: &[usize]) -> bool {
    indices
        .iter()
        .any(|&i| files[i].unmerged && !changes.saved.contains(&files[i].path))
}

impl Group {
    fn push(&mut self, item: Item, depth: usize) {
        let row = Row {
            top: self.height,
            depth,
            item,
        };
        self.height += row.height();
        self.rows.push(row);
    }

    fn tree(
        &mut self,
        changes: &Changes,
        files: &[WorkingFile],
        side: ChangeSide,
        mut indices: &[usize],
        depth: usize,
        level: usize,
    ) {
        while let Some(&index) = indices.first() {
            let paths = indices.iter().map(|&i| files[i].path.as_path());
            if let Some(folder) = Folder::first(paths, depth, level) {
                let (children, rest) = indices.split_at(folder.count);
                let open = !changes.filter.is_empty()
                    || !changes.folders.is_collapsed(&(folder.path.clone(), side));
                let next = folder.level;
                self.push(
                    Item::Folder(Box::new(folder), unresolved(changes, files, children)),
                    depth,
                );
                if open {
                    self.tree(changes, files, side, children, depth + 1, next);
                }
                indices = rest;
            } else {
                self.push(Item::File(index), depth);
                indices = &indices[1..];
            }
        }
    }
}
