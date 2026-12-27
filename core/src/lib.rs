//! Read-only access to local Git history and toolkit-independent graph layout.

mod git;
pub mod graph;
mod inspect;
mod review;

pub use git::{Commit, History, Ref, RefKind, Repository};
pub use inspect::{Change, Diff};
pub use review::{
    Forecast, MergeKind, MergePlan, RebaseKind, RebasePlan, ReplayStep, Review, Revision, Side,
    StepStatus,
};
