//! GUI presentation of the shared, UI-free debugger controller.
mod setup;
mod view;
#[derive(Debug, Default)]
pub(crate) struct Debugger {
    pub open: bool,
    pane: usize,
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

#[cfg(any(test, feature = "scripted"))]
impl Debugger {
    pub(crate) fn scripted_pane(&mut self, name: &str) {
        self.pane = match name {
            "inspect" => 1,
            "output" => 2,
            "help" => 3,
            _ => 0,
        };
    }
}
