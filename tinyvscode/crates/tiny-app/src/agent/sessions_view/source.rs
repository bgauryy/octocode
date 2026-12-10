//! Inputs and actions of the provider-scoped history browser.
pub(super) struct Source<'a> {
    pub(super) connected: bool,
    pub(super) idle: bool,
    pub(super) parallel: bool,
    pub(super) caps: &'a tiny_core::agent::acp::AcpCapabilities,
    pub(super) rows: &'a [tiny_core::agent::acp::SessionSummary],
    pub(super) current: Option<&'a str>,
    pub(super) path: &'a std::path::Path,
    pub(super) namespace: &'a str,
    pub(super) store: Option<&'a tiny_core::config::Store>,
}

pub(super) enum Selection {
    New,
    Fork,
    Refresh,
    Open(String),
}
