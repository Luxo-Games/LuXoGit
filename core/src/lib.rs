//! Local Git history, checked branch switching and toolkit-independent graph layout.

mod checkout;
mod forward;
mod git;
pub mod graph;
mod inspect;
mod review;

pub use checkout::Checkout;
pub use forward::MergeStep;
pub use git::{Commit, History, Ref, RefKind, Repository};
pub use inspect::{Change, Diff};
pub use review::{
    Forecast, MergeKind, MergePlan, RebaseKind, RebasePlan, ReplayStep, Review, Revision, Side,
    StepStatus,
};
