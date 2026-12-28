//! JSON-RPC transport to a language server.
//!
//! * `codec` — bounded `Content-Length` framing (read) and whole-frame encoding.
//! * `connection` — [`JsonRpcConnection`]: request/notify, pending map, cancel
//!   on drop, the single writer task, and the reader task.
//! * `patience` — how long a request outwaits a slow but progressing server.
//! * `progress` — `$/progress` tracking and [`Readiness`].
//! * `partial` — bounded partial-result collection and merge.
//! * `push_diagnostics` — bounded `publishDiagnostics` cache.
//! * `server_requests` — replies owed to server→client requests.
//!
//! Every size limit is owned by the store or codec it bounds.

mod codec;
mod connection;
mod partial;
mod patience;
mod progress;
mod push_diagnostics;
mod server_requests;

#[cfg(test)]
pub(crate) use codec::OFF_REACTOR_FRAME_BYTES;
pub(crate) use connection::JsonRpcConnection;
pub(crate) use patience::{CpuClock, WaitBudget};
pub use patience::{caller_wait_deadline, with_caller_deadline};
#[cfg(test)]
pub(crate) use progress::CACHE_PRIMING_TOKEN;
pub use progress::Readiness;
pub use progress::{HealthLevel, NOT_QUIESCENT, OpenWork, ServerHealth};
pub(crate) use progress::{ProgressTracker, STARTUP_SETTLE_MS};
pub(crate) use server_requests::ClientRequestContext;
pub use server_requests::lookup_section;
