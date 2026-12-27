//! Topological order guarantees every child is seen before its parents.
//! Keep each edge in its own lane until the destination row, even if another
//! lane targets the same parent. This keeps both sides of a fork traceable.

use smallvec::SmallVec;
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub struct Layout {
    targets: HashMap<String, SmallVec<[usize; 1]>>,
    occupied: Vec<bool>,
    incoming: Arc<[usize]>,
    reserved_head: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub lane: usize,
    /// Sorted active lanes above this commit, shared until occupancy changes.
    pub incoming: Arc<[usize]>,
    /// Additional lanes that terminate at this node from the side.
    pub joins: SmallVec<[usize; 1]>,
    /// Destinations at the bottom of the row in Git parent order.
    pub parents: SmallVec<[usize; 1]>,
}

impl Layout {
    /// A newer tip may precede HEAD in a topological walk. Leave the first
    /// lane blank until HEAD, without drawing a line to an unrelated tip.
    pub fn with_head(head: Option<String>) -> Self {
        Self {
            occupied: vec![false; usize::from(head.is_some())],
            reserved_head: head,
            ..Self::default()
        }
    }

    fn free_lane(&mut self) -> usize {
        let start = usize::from(self.reserved_head.is_some());
        if let Some(i) = self.occupied[start..].iter().position(|used| !used) {
            start + i
        } else {
            self.occupied.push(false);
            self.occupied.len() - 1
        }
    }

    pub fn push(&mut self, id: &str, parents: &[String]) -> Row {
        // Several edges can target one commit. Their creation order need
        // not match their lane order when an earlier lane has been reused.
        let mut joins = self.targets.remove(id).unwrap_or_default();
        joins.sort_unstable();
        for &lane in &joins {
            self.occupied[lane] = false;
        }
        let head = self.reserved_head.as_deref() == Some(id);
        let continues = !head && joins.len() == 1 && parents.len() == 1;
        let lane = if head {
            self.reserved_head = None;
            0
        } else if joins.is_empty() {
            self.free_lane()
        } else {
            joins.remove(0)
        };
        let parents = parents
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let dest = if index == 0 { lane } else { self.free_lane() };
                self.occupied[dest] = true;
                self.targets.entry(id.clone()).or_default().push(dest);
                dest
            })
            .collect();

        let incoming = self.incoming.clone();
        if !continues {
            let min = usize::from(self.reserved_head.is_some());
            while self.occupied.len() > min && self.occupied.last() == Some(&false) {
                self.occupied.pop();
            }
            self.incoming = self
                .occupied
                .iter()
                .enumerate()
                .filter_map(|(i, &used)| used.then_some(i))
                .collect();
        }
        Row {
            lane,
            incoming,
            joins,
            parents,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_head_starts_on_left_without_a_phantom_edge() {
        let mut graph = Layout::with_head(Some("head".into()));
        assert_eq!(graph.push("newer", &["head".into()]).lane, 1);
        let head = graph.push("head", &["root".into()]);
        assert_eq!(head.lane, 0);
        assert_eq!(&*head.incoming, [1]);
        assert_eq!(head.joins.as_slice(), [1]);
        assert_eq!(head.parents.as_slice(), [0]);
    }

    #[test]
    fn keeps_both_edges_until_a_shared_target() {
        let mut graph = Layout::default();
        let merge = graph.push("merge", &["left".into(), "right".into()]);
        assert_eq!(merge.parents.as_slice(), [0, 1]);
        let right = graph.push("right", &["base".into()]);
        assert_eq!(right.lane, 1);
        assert_eq!(&*right.incoming, [0, 1]);
        let left = graph.push("left", &["base".into()]);
        assert_eq!(left.lane, 0);
        assert_eq!(left.parents.as_slice(), [0]);
        let base = graph.push("base", &[]);
        assert_eq!(base.lane, 0);
        assert_eq!(base.joins.as_slice(), [1]);
        assert!(graph.targets.is_empty());
    }

    #[test]
    fn octopus_and_unrelated_tips_never_steal_an_active_lane() {
        let mut graph = Layout::default();
        assert_eq!(
            graph
                .push("m", &["a".into(), "b".into(), "c".into()])
                .parents
                .as_slice(),
            [0, 1, 2]
        );
        assert_eq!(graph.push("d", &["c".into()]).lane, 3);
        assert_eq!(graph.push("b", &[]).lane, 1);
        assert_eq!(graph.push("e", &[]).lane, 1);
        let c = graph.push("c", &[]);
        assert_eq!(&*c.incoming, [0, 2, 3]);
        assert_eq!(c.joins.as_slice(), [3]);
        assert_eq!(graph.push("a", &[]).lane, 0);
        assert!(graph.targets.is_empty());
    }

    #[test]
    fn parallel_branches_share_one_snapshot_until_the_common_root() {
        let mut graph = Layout::default();
        let tips: Vec<_> = (0..256).map(|i| format!("tip{i}")).collect();
        let lanes: Vec<_> = (0..tips.len()).collect();
        let merge = graph.push("merge", &tips);
        assert_eq!(merge.parents.as_slice(), lanes);
        let active = graph.incoming.clone();
        assert_eq!(&*active, lanes);
        for i in (0..256).rev() {
            let row = graph.push(&tips[i], &["base".into()]);
            assert_eq!(row.lane, i);
            assert_eq!(row.parents.as_slice(), [i]);
            assert!(Arc::ptr_eq(&row.incoming, &active));
        }
        let root = graph.push("base", &[]);
        assert!(Arc::ptr_eq(&root.incoming, &active));
        assert_eq!(root.lane, 0);
        assert_eq!(root.joins.as_slice(), &lanes[1..]);
        let next = graph.push("unrelated", &[]);
        assert_eq!(next.lane, 0);
        assert!(next.incoming.is_empty());
    }
}
