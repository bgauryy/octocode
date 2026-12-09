//! Layer 1 — OS process isolation, scrubbed environments, `taskpolicy`/`ionice` background `QoS`,
//! process-group termination, `ExecGovernor`, and symlink-confined skill bundles.

pub mod env;
pub mod exec;
pub(crate) mod exec_runner;
pub mod proc_group;
pub mod skills;
