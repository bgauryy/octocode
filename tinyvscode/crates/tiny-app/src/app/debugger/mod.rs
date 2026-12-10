//! GUI presentation of the shared, UI-free debugger controller.
mod setup;
mod view;
#[derive(Debug, Default)]
pub(crate) struct Debugger {
    pub(crate) configure: bool,
    pub(crate) help: bool,
    initialized: bool,
    followed_frame: Option<(u64, u64, i64)>,
    state: tiny_core::lsp::dap::controller::Debugger,
}
impl std::ops::Deref for Debugger {
    type Target = tiny_core::lsp::dap::controller::Debugger;
    fn deref(&self) -> &Self::Target {
        &self.state
    }
}
impl std::ops::DerefMut for Debugger {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}
