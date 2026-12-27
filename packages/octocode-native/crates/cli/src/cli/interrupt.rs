//! How a tool call ends, and what Ctrl-C does to one: the same for a call
//! run in this process and one sent to the warm server.
use super::output::Printed;

/// What an interrupted call says while its cancelled work drains.
pub(super) const CANCELLING: &str = "Cancelling; press Ctrl-C again to exit now.";

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Interrupted {
    /// The cancelled work finished.
    Drained,
    /// A second interrupt arrived first.
    Forced,
}

/// Wait for cancelled `execution` to finish, unless `second` (the next
/// interrupt) arrives first.
pub(super) async fn drain_after_interrupt<T>(
    execution: impl std::future::Future<Output = T>,
    second: impl std::future::Future,
) -> Interrupted {
    tokio::select! {
        _ = execution => Interrupted::Drained,
        _ = second => Interrupted::Forced,
    }
}

/// A tool call that ended: as printed, or with an exit code and nothing to
/// print (an interrupt).
pub(super) enum Answered {
    Printed(Box<Printed>),
    Exit(u8),
}
