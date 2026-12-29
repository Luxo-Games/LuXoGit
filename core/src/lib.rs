//! Local Git history, checked branch switching and toolkit-independent graph layout.

pub mod branch_admin;
mod changes;
mod checkout;
pub mod explore;
mod forward;
mod git;
pub mod graph;
pub mod hosting;
mod inspect;
mod replay;
mod resolve;
mod tracking;
mod transplant;
pub use transplant::{Transplant, TransplantPlan};
mod review;
pub use replay::{RebaseAction, ReplayState};
pub use resolve::{
    ConflictChoice, FileConflict, RenameConflict, Resolution, ResolutionSource, ResolutionStatus,
};

pub use changes::*;
mod hooks;
pub use checkout::{Checkout, WorktreeInUse};
pub use forward::{MergeStep, merge_message};
pub use git::{Commit, GraphTips, History, Ref, RefKind, Repository};
pub use hooks::{HOOKS, Hook, Hook as CheckoutHook, HookIdentity, with_hook_permissions};
pub use inspect::{Change, Diff};
pub use review::{
    Forecast, MergeKind, MergePlan, RebaseKind, RebasePlan, RebasePreview, ReplayStep, Review,
    Revision, Side, StepStatus,
};
pub mod clone;
pub mod dependency;
pub mod file;
pub mod stash;
pub mod structural;
pub mod sync;
pub mod tools;
