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
    /// Return the commit eligible for activation after navigation. Other
    /// focused widgets handle Enter themselves, including non-commit rows.
    pub fn navigate_rows(&mut self, ctx: &Context, focus: Option<Id>) -> Option<usize> {
        let selected = self.selected.unwrap_or(0);
        let active = (!ctx.wants_keyboard_input() || focus == Some(self.row_id(selected)))
            .then_some(selected);
        let Some(key) = ctx.input(|i| {
            [Key::ArrowDown, Key::ArrowUp, Key::Home]
                .into_iter()
                .find(|&k| i.key_pressed(k))
        }) else {
            return active;
        };
        let rows = self.graph_rows();
        let current = match focus {
            Some(id) if rows.changes && id == self.working_id() => Some(0),
            Some(id) if active.is_none() => {
                let stash = self.entries.stashes.iter().find(|s| s.id() == id)?;
                Some(stash.slot + usize::from(rows.changes))
            }
            _ => self.selected.map(|i| rows.visual(i)),
        };
        if !ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
            return active;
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
            None
        } else {
            let index = rows.commit(target);
            if index < self.entries.len() {
                self.scroll_to = Some(index);
                self.workspace.focus_graph = true;
                self.select(ctx, index, self.showing_details());
                Some(index)
            } else {
                active
            }
        }
    }
}

/// Only stash arrivals and their base commits change which lanes are
/// redundant. Keep those transitions across pages so a layout preview
/// can switch immediately without walking history or changing row IDs.
#[derive(Default)]
pub(super) struct SharedLines {
    // First lane and whether the base has any duplicates to release.
    first: HashMap<String, (usize, bool)>,
    // Each duplicate stash contributes one immutable target. Snapshots can
    // share these targets even when neighboring lanes join different bases.
    targets: Vec<usize>,
    changes: BTreeMap<usize, Box<[Hidden]>>,
    max_lane: usize,
}

/// Consecutive hidden lanes refer to a contiguous slice of shared targets.
/// The prefix count keeps projection a binary search even with many bases.
#[derive(Clone)]
struct Hidden {
    lanes: Range<usize>,
    offset: usize,
    before: usize,
}

impl Hidden {
    fn target(&self, lane: usize) -> usize {
        self.offset + (lane - self.lanes.start)
    }

    fn covering(runs: &[Self], lane: usize) -> Option<&Self> {
        let i = runs.partition_point(|r| r.lanes.end <= lane);
        runs.get(i).filter(|r| r.lanes.start <= lane)
    }

    fn removed(runs: &[Self], lane: usize) -> usize {
        let i = runs.partition_point(|r| r.lanes.start < lane);
        runs[..i]
            .last()
            .map_or(0, |r| r.before + lane.min(r.lanes.end) - r.lanes.start)
    }

    fn source(runs: &[Self], bound: usize) -> usize {
        let i = runs.partition_point(|r| r.lanes.start - r.before < bound);
        bound + runs[..i].last().map_or(0, |r| r.before + r.lanes.len())
    }
}

impl SharedLines {
    pub(super) fn stash(&mut self, slot: usize, stash: &StashRow) {
        let lane = stash.entry.row.lane;
        let base = &stash.entry.commit.parents[0];
        if let Some((first, shared)) = self.first.get_mut(base) {
            *shared = true;
            let offset = self.targets.len();
            self.targets.push(*first);
            let mut hidden = self.at(slot).to_vec();
            let i = hidden.partition_point(|r| r.lanes.start < lane);
            hidden.insert(
                i,
                Hidden {
                    lanes: lane..lane + 1,
                    offset,
                    before: 0,
                },
            );
            self.record(slot, hidden);
        } else {
            self.first.insert(base.clone(), (lane, false));
            self.measure(lane);
        }
    }

    pub(super) fn commit(&mut self, slot: usize, id: &str, last: usize) {
        if !self.first.is_empty()
            && let Some((first, true)) = self.first.remove(id)
        {
            // A join can split a mixed interval. Only its own lanes become
            // available for reuse. Earlier rows still use their old targets.
            let mut hidden = Vec::new();
            for run in self.at(slot) {
                let targets = &self.targets[run.offset..run.offset + run.lanes.len()];
                let mut lane = run.lanes.start;
                for kept in targets.split(|&target| target == first) {
                    if !kept.is_empty() {
                        hidden.push(Hidden {
                            lanes: lane..lane + kept.len(),
                            offset: run.target(lane),
                            before: 0,
                        });
                    }
                    lane += kept.len() + 1;
                }
            }
            self.record(slot, hidden);
        }
        self.measure(last);
    }

    fn record(&mut self, slot: usize, mut runs: Vec<Hidden>) {
        runs.dedup_by(|next, prev| {
            if prev.lanes.end == next.lanes.start && prev.offset + prev.lanes.len() == next.offset {
                prev.lanes.end = next.lanes.end;
                true
            } else {
                false
            }
        });
        let mut count = 0;
        for run in &mut runs {
            run.before = count;
            count += run.lanes.len();
        }
        self.changes.insert(slot, runs.into_boxed_slice());
    }

    fn measure(&mut self, lane: usize) {
        if lane > self.max_lane {
            let removed = self
                .changes
                .last_key_value()
                .map_or(0, |(_, hidden)| Hidden::removed(hidden, lane));
            self.max_lane = self.max_lane.max(lane - removed);
        }
    }

    fn at(&self, slot: usize) -> &[Hidden] {
        self.changes
            .range(..=slot)
            .next_back()
            .map_or(&[], |(_, v)| v)
    }
}

#[derive(Clone, Copy)]
pub struct GraphRows<'a> {
    pub changes: bool,
    entries: &'a Entries,
    head_stash: Option<(usize, &'a Range<usize>)>,
    shared: Option<&'a SharedLines>,
}

impl Entries {
    pub fn graph_rows(&self, changes: bool) -> GraphRows<'_> {
        GraphRows {
            changes,
            entries: self,
            shared: None,
            head_stash: self
                .head_stash
                .filter(|_| !changes)
                .map(|(lane, index)| (lane, &self.stash_spans[&lane][index])),
        }
    }
}

impl<'a> GraphRows<'a> {
    pub fn with_shared_lines(mut self, share: bool) -> Self {
        let lines = &self.entries.shared_lines;
        self.shared = (share && !lines.changes.is_empty()).then_some(lines);
        self
    }

    pub fn lane_count(self, separate: usize) -> usize {
        self.shared.map_or(separate, |lines| lines.max_lane + 1)
    }

    fn hidden(self, visual: usize) -> &'a [Hidden] {
        let Some(lines) = self.shared else { return &[] };
        let Some(slot) = visual.checked_sub(usize::from(self.changes)) else {
            return &[];
        };
        lines.at(slot)
    }

    pub fn hidden_edge(self, visual: usize, lane: usize) -> bool {
        Hidden::covering(self.hidden(visual), lane).is_some()
    }

    pub fn hidden_runs(self, visual: usize) -> impl Iterator<Item = Range<usize>> + 'a {
        self.hidden(visual).iter().map(|r| r.lanes.clone())
    }

    /// Status arrives independently of Git history. Project the stash into
    /// the reserved HEAD lane only while that lane is free. Close its old
    /// gap for the duration of the edge, including across page boundaries.
    pub fn lane(self, visual: usize, lane: usize) -> usize {
        let hidden = self.hidden(visual);
        let lane = match (self.shared, Hidden::covering(hidden, lane)) {
            (Some(lines), Some(run)) => lines.targets[run.target(lane)],
            _ => lane,
        };
        let mut projected = lane - Hidden::removed(hidden, lane);
        if let Some((source, span)) = self.head_stash
            && span.contains(&visual)
        {
            if lane == source {
                return 0;
            }
            projected -= usize::from(lane > source);
        }
        projected
    }

    /// Edge lookup uses the original lane numbers. Include any lane that
    /// moves into view, even when the stash started outside the viewport.
    pub fn source_lanes(self, visual: usize, mut visible: Range<usize>) -> Range<usize> {
        if let Some((source, _)) = self.head_stash {
            visible.end += 1;
            if visible.start == 0 {
                visible.end = visible.end.max(source + 1);
            }
        }
        // A transition can move a lane horizontally. Include the source
        // lanes visible at either end of this gap, without widening every
        // viewport by the largest stack anywhere in history.
        let top = self.hidden(visual);
        let bottom = self.hidden(visual + 1);
        Hidden::source(top, visible.start).min(Hidden::source(bottom, visible.start))
            ..Hidden::source(top, visible.end).max(Hidden::source(bottom, visible.end))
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

#[cfg(test)]
mod tests {
    use super::*;
    use luxogit_core::graph::Incoming;
    use std::mem::size_of_val;

    #[test]
    fn same_base_stash_snapshots_grow_linearly() {
        check_stash_snapshots(1);
    }

    #[test]
    fn alternating_stash_bases_share_hidden_intervals() {
        check_stash_snapshots(2);
    }

    fn check_stash_snapshots(bases: usize) {
        let base = ["1".repeat(40), "3".repeat(40)];
        let mut layout = Layout::with_head(Some(base[0].clone()));
        let mut entries = Entries::default();
        let mut previous = None;
        for n in [512, 1024, 2048] {
            for slot in entries.stashes.len()..n {
                let commit = Commit {
                    id: format!("{:040x}", slot + 10),
                    parents: vec![base[slot % bases].clone(), "2".repeat(40)],
                    author: "Test".into(),
                    authored: "2024-12-01T00:00:00Z".into(),
                    committer: "Test".into(),
                    committed: "2024-12-01T00:00:00Z".into(),
                    subject: "Draft".into(),
                };
                let stash = StashRow::new(slot, commit, &mut layout, 0, slot);
                entries.shared_lines.stash(slot, &stash);
                entries.stashes.push(stash);
            }

            // Count retained collection payloads, excluding allocator,
            // Arc and map overhead. Each row has distinct occupancy here.
            let hidden = entries
                .shared_lines
                .changes
                .values()
                .map(|runs| size_of_val(&**runs))
                .sum::<usize>()
                + entries.shared_lines.targets.capacity() * size_of::<usize>();
            let incoming: usize = entries
                .stashes
                .iter()
                .enumerate()
                .map(|(slot, stash)| {
                    let snapshot = &*stash.entry.row.incoming;
                    assert_eq!(snapshot.len(), slot);
                    size_of_val(snapshot)
                        + match snapshot {
                            Incoming::Dense(_) => 0,
                            Incoming::Sparse(lanes) => size_of_val(&**lanes),
                        }
                })
                .sum();
            eprintln!(
                "{n} stashes on {bases} base(s), {hidden} hidden bytes, {incoming} incoming bytes"
            );
            if let Some((old_hidden, old_incoming)) = previous {
                assert!(hidden < 3 * old_hidden);
                assert!(incoming < 3 * old_incoming);
            }
            previous = Some((hidden, incoming));

            let separate = entries.graph_rows(false);
            let shared = separate.with_shared_lines(true);
            assert_eq!(separate.lane(n - 1, n), n);
            assert_eq!(shared.lane(n - 1, n), bases);
            assert_eq!(shared.lane(n - 1, n + 1), bases + 1);
            assert!(
                shared
                    .hidden_runs(n - 1)
                    .eq(std::iter::once(bases + 1..n + 1))
            );
            assert!(separate.hidden_runs(n - 1).next().is_none());
            assert_eq!(
                shared.stash(n - 1).unwrap().id(),
                separate.stash(n - 1).unwrap().id()
            );
        }

        let end = entries.stashes.len();
        let root = layout.push(&base[0], &[]);
        assert_eq!(root.joins.len(), end / bases);
        entries.shared_lines.commit(end, &base[0], root.lane);
        if bases == 2 {
            let rows = entries.graph_rows(false).with_shared_lines(true);
            for lane in 3..=end {
                assert_eq!(rows.lane(end - 1, lane), 1 + (lane - 1) % 2);
                assert_eq!(rows.hidden_edge(end, lane), lane.is_multiple_of(2));
            }
            assert_eq!(rows.lane(end, end), 2);
            let other = layout.push(&base[1], &[]);
            assert_eq!(other.joins.len() + 1, end / 2);
            entries.shared_lines.commit(end + 1, &base[1], other.lane);
        }
        let end = end + bases - 1;
        let shared = entries.graph_rows(false).with_shared_lines(true);
        assert!(shared.hidden_edge(end - 1, entries.stashes.len()));
        assert!(!shared.hidden_edge(end, entries.stashes.len()));
        assert_eq!(shared.source_lanes(end, 0..3), 0..3);
    }
}
