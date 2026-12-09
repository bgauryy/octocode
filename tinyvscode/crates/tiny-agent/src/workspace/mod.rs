//! Layer 2 — Editor host port (`Window`), streaming file revision hashing, path pre-checks,
//! run-once search paging, bounded `ChangesetTracker`, `ActivityLog`, and `TurnUsage`.

pub mod a2a;
pub mod changeset;
pub mod event;
pub mod memory;
pub mod paths;
pub mod plugin_spec;
pub mod search;
pub mod usage;
pub mod window;
