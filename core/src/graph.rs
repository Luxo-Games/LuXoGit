//! Topological order guarantees every child is seen before its parents.
//! Keep each edge in its own lane until the destination row, even if another
//! lane targets the same parent. This keeps both sides of a fork traceable.

use smallvec::SmallVec;

#[derive(Default)]
pub struct Layout {
    pending: Vec<Option<String>>,
    reserved_head: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub lane: usize,
    /// All lanes entering the row, including those that end at this commit.
    pub incoming: SmallVec<[usize; 2]>,
    /// Additional lanes that terminate at this node from the side.
    pub joins: Vec<usize>,
    /// Destinations at the bottom of the row in Git parent order.
    pub parents: SmallVec<[usize; 1]>,
}

impl Layout {
    /// A newer tip may precede HEAD in a topological walk. Leave the first
    /// lane blank until HEAD, without drawing a line to an unrelated tip.
    pub fn with_head(head: Option<String>) -> Self {
        Self {
            pending: vec![],
            reserved_head: head,
        }
    }

    fn free_lane(&mut self) -> usize {
        let start = usize::from(self.reserved_head.is_some());
        if self.pending.len() < start {
            self.pending.push(None);
        }
        if let Some(i) = self.pending[start..].iter().position(Option::is_none) {
            start + i
        } else {
            self.pending.push(None);
            self.pending.len() - 1
        }
    }

    pub fn push(&mut self, id: &str, parents: &[String]) -> Row {
        // Keep common straight and two-lane rows inline. Wider forks and
        // octopus merges can spill to the heap without any limit on lanes.
        let mut incoming = SmallVec::new();
        let mut matches = Vec::new();
        for (i, pending) in self.pending.iter_mut().enumerate() {
            if let Some(target) = pending {
                incoming.push(i);
                if target == id {
                    matches.push(i);
                    *pending = None;
                }
            }
        }
        let mut matches = matches.into_iter();
        let lane = if self.reserved_head.as_deref() == Some(id) {
            self.reserved_head = None;
            self.free_lane()
        } else {
            matches.next().unwrap_or_else(|| self.free_lane())
        };
        let parents = parents
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let dest = if index == 0 { lane } else { self.free_lane() };
                self.pending[dest] = Some(id.clone());
                dest
            })
            .collect();

        while self.pending.last() == Some(&None) {
            self.pending.pop();
        }
        Row {
            lane,
            incoming,
            joins: matches.collect(),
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
        assert_eq!(head.incoming.as_slice(), [1]);
        assert_eq!(head.joins, [1]);
        assert_eq!(head.parents.as_slice(), [0]);
    }

    #[test]
    fn keeps_both_edges_until_a_shared_target() {
        let mut graph = Layout::default();
        let merge = graph.push("merge", &["left".into(), "right".into()]);
        assert_eq!(merge.parents.as_slice(), [0, 1]);
        let right = graph.push("right", &["base".into()]);
        assert_eq!(right.lane, 1);
        assert_eq!(right.incoming.as_slice(), [0, 1]);
        let left = graph.push("left", &["base".into()]);
        assert_eq!(left.lane, 0);
        assert_eq!(left.parents.as_slice(), [0]);
        let base = graph.push("base", &[]);
        assert_eq!(base.lane, 0);
        assert_eq!(base.joins, [1]);
        assert!(graph.pending.is_empty());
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
        assert_eq!(c.incoming.as_slice(), [0, 2, 3]);
        assert_eq!(c.joins, [3]);
        assert_eq!(graph.push("a", &[]).lane, 0);
        assert!(graph.pending.is_empty());
    }
}
