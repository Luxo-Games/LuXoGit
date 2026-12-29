//! Keep Git pages, selection and search indexed by real commits. Only the
//! graph includes stash rows and the live working tree.
use super::{Entries, Entry, Session};
use eframe::egui::{Context, Id, Key, Modifiers};
use luxogit_core::{Commit, graph::Layout, stash};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    ops::Range,
};

type StashKey = (Reverse<i64>, usize);

#[derive(Default)]
pub(super) struct Pending {
    by_time: BTreeMap<StashKey, Commit>,
    by_base: HashMap<String, Vec<StashKey>>,
    scoped: bool,
}

impl Pending {
    pub fn new(stashes: Vec<stash::Entry>, scoped: bool) -> Self {
        let mut pending = Self {
            scoped,
            ..Self::default()
        };
        for (index, stash) in stashes.into_iter().enumerate() {
            let message = stash.message.clone();
            let mut commit = stash.into_commit();
            // A stored or renamed stash can have a different reflog subject.
            commit.subject = message;
            let time = chrono::DateTime::parse_from_rfc3339(&commit.committed)
                .map_or(i64::MIN, |t| t.timestamp());
            let key = (Reverse(time), index);
            pending
                .by_base
                .entry(commit.parents[0].clone())
                .or_default()
                .push(key);
            pending.by_time.insert(key, commit);
        }
        pending
    }

    pub fn before(&mut self, id: &str, time: i64, mut add: impl FnMut(usize, Commit)) {
        if self.by_time.is_empty() {
            return;
        }
        // Newest first, breaking ties in reflog order. In a branch-only
        // walk wait for the base to prove that a stash belongs to the scope.
        if !self.scoped {
            while self
                .by_time
                .first_key_value()
                .is_some_and(|((Reverse(t), _), _)| *t >= time)
            {
                let ((_, index), commit) = self.by_time.pop_first().unwrap();
                add(index, commit);
            }
        }
        // Even with clock skew a stash must precede its own base.
        if let Some(mut keys) = self.by_base.remove(id) {
            keys.sort_unstable();
            for key in keys {
                if let Some(commit) = self.by_time.remove(&key) {
                    add(key.1, commit);
                }
            }
        }
    }
}

pub struct StashRow {
    pub index: usize,
    pub entry: Entry,
    before: usize,
    pub(super) slot: usize,
}

impl StashRow {
    pub fn id(&self) -> Id {
        Id::new(("timeline stash", &self.entry.commit.id, self.index))
    }

    pub(super) fn new(
        index: usize,
        commit: Commit,
        layout: &mut Layout,
        before: usize,
        slot: usize,
    ) -> Self {
        // A stash is a separate leaf, even if the same object was stored
        // twice or also has a branch. Only draw its first parent.
        let row = layout.push("stash", &commit.parents[..1]);
        let timestamp = chrono::DateTime::parse_from_rfc3339(&commit.committed).ok();
        Self {
            index,
            before,
            slot,
            entry: Entry {
                commit,
                timestamp,
                row,
            },
        }
    }
}

impl Session {
    pub fn working_id(&self) -> Id {
        Id::new(("working changes", &self.repo.root))
    }

    pub fn reveal_changes(&mut self) {
        self.top = 0.;
        self.scroll_to = None;
        self.workspace.focus_graph = false;
    }

    /// Arrow navigation follows the painted rows. Focusing a stash or the
    /// worktree leaves the inspected commit intact until Enter opens it.
    pub fn navigate_rows(&mut self, ctx: &Context, focus: Option<Id>) {
        let Some(key) = ctx.input(|i| {
            [Key::ArrowDown, Key::ArrowUp, Key::Home]
                .into_iter()
                .find(|&k| i.key_pressed(k))
        }) else {
            return;
        };
        let rows = self.graph_rows();
        let current = match focus {
            Some(id) if rows.changes && id == self.working_id() => Some(0),
            Some(id)
                if ctx.wants_keyboard_input() && id != self.row_id(self.selected.unwrap_or(0)) =>
            {
                let Some(stash) = self.entries.stashes.iter().find(|s| s.id() == id) else {
                    return;
                };
                Some(stash.slot + usize::from(rows.changes))
            }
            _ => self.selected.map(|i| rows.visual(i)),
        };
        if !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
            return;
        }
        let target = match key {
            Key::ArrowDown => current.map_or(0, |i| i + 1),
            Key::ArrowUp => current.unwrap_or(0).saturating_sub(1),
            _ => 0,
        };
        let extra = if target == 0 && rows.changes {
            Some(self.working_id())
        } else {
            rows.stash(target).map(StashRow::id)
        };
        if let Some(id) = extra {
            self.workspace.focus_graph = false;
            self.scroll_to = None;
            let y = target as f32;
            self.top = self.top.min(y).max(y + 1. - self.visible_rows);
            ctx.memory_mut(|m| m.request_focus(id));
        } else {
            let index = rows.commit(target);
            if index < self.entries.len() {
                self.scroll_to = Some(index);
                self.workspace.focus_graph = true;
                self.select(ctx, index, self.showing_details());
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct GraphRows<'a> {
    pub changes: bool,
    entries: &'a Entries,
    head_stash: Option<(usize, &'a Range<usize>)>,
}

impl Entries {
    pub fn graph_rows(&self, changes: bool) -> GraphRows<'_> {
        GraphRows {
            changes,
            entries: self,
            head_stash: self
                .head_stash
                .filter(|_| !changes)
                .map(|(lane, index)| (lane, &self.stash_spans[&lane][index])),
        }
    }
}

impl<'a> GraphRows<'a> {
    /// Status arrives independently of Git history. Project the stash into
    /// the reserved HEAD lane only while that lane is free. Close its old
    /// gap for the duration of the edge, including across page boundaries.
    pub fn lane(self, visual: usize, lane: usize) -> usize {
        if let Some((source, span)) = self.head_stash
            && span.contains(&visual)
        {
            if lane == source {
                return 0;
            }
            return lane - usize::from(lane > source);
        }
        lane
    }

    /// Edge lookup uses the original lane numbers. Include any lane that
    /// moves into view, even when the stash started outside the viewport.
    pub fn source_lanes(self, mut visible: Range<usize>) -> Range<usize> {
        if let Some((source, _)) = self.head_stash {
            visible.end += 1;
            if visible.start == 0 {
                visible.end = visible.end.max(source + 1);
            }
        }
        visible
    }

    pub fn visual(self, commit: usize) -> usize {
        commit
            + usize::from(self.changes)
            + self.entries.stashes.partition_point(|s| s.before <= commit)
    }

    /// Number of real commits strictly before this visual row. This also
    /// maps either end of a half-open viewport to a commit boundary.
    pub fn commit(self, visual: usize) -> usize {
        let slot = visual.saturating_sub(usize::from(self.changes));
        slot - self.entries.stashes.partition_point(|s| s.slot < slot)
    }

    pub fn stash(self, visual: usize) -> Option<&'a StashRow> {
        let slot = visual.checked_sub(usize::from(self.changes))?;
        let stashes = &self.entries.stashes;
        stashes
            .binary_search_by_key(&slot, |s| s.slot)
            .ok()
            .map(|i| &stashes[i])
    }

    pub fn stash_edge(self, visual: usize, lane: usize) -> bool {
        let Some(spans) = self.entries.stash_spans.get(&lane) else {
            return false;
        };
        let Some(slot) = visual.checked_sub(usize::from(self.changes)) else {
            return false;
        };
        let i = spans.partition_point(|span| span.end <= slot);
        spans.get(i).is_some_and(|span| span.contains(&slot))
    }

    pub fn entry(self, visual: usize) -> Option<&'a Entry> {
        if self.changes && visual == 0 {
            return None;
        }
        if let Some(stash) = self.stash(visual) {
            return Some(&stash.entry);
        }
        self.entries.get(self.commit(visual))
    }
}
