use super::{App, Tab};

impl App {
    pub(super) fn close_chat_presentation(&mut self, index: usize) {
        match &self.tabs[index] {
            Tab::Chat => self.clear_dock_profile(),
            Tab::Settings(editor) if editor.return_focus_to_chat => {
                self.agent.acp.focus_input = true;
            }
            _ => {}
        }
    }
}
