//! Local Git history, checked branch switching and toolkit-independent graph layout.

mod changes;
mod checkout;
mod forward;
mod git;
pub mod graph;
mod inspect;
mod replay;
mod resolve;
mod tracking;
mod transplant;
pub use transplant::{Transplant, TransplantPlan};
mod review;
pub use replay::{RebaseAction, ReplayState};
pub use resolve::Resolution;

pub use changes::*;
pub use checkout::{Checkout, WorktreeInUse};
pub use forward::{MergeStep, merge_message};
pub use git::{Commit, History, Ref, RefKind, Repository};
pub use inspect::{Change, Diff};
pub use review::{
    Forecast, MergeKind, MergePlan, RebaseKind, RebasePlan, ReplayStep, Review, Revision, Side,
    StepStatus,
};
pub mod clone;
pub mod file;
pub mod stash;
pub mod sync;
