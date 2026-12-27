//! Read-only access to local Git history and toolkit-independent graph layout.

mod git;
pub mod graph;
mod inspect;

pub use git::{Commit, History, Ref, RefKind, Repository};
pub use inspect::Change;
