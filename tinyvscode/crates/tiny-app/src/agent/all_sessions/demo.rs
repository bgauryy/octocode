//! Isolated examples for the native Sessions screenshot. The fixture adds rows only to the
//! window's in-memory list and never saves the sample conversations to the history store.
use tiny_core::agent::cli::headless::Provider;
use tiny_core::config::{CliHistoryEntry, CliHistoryTurn};

use crate::agent::cli_chat::session::{Outcome, Turn};
use crate::app::App;

impl App {
    pub(in crate::agent) fn show_sessions_demo(&mut self) {
        self.attach_cli_history();
        let state = &mut self.agent.cli_chat;
        state.new_session(Provider::Claude);
        state.active_mut().turns.push(Turn {
            prompt: "Review the parser".into(),
            reply: "The parser changes look good.".into(),
            outcome: Outcome::Done,
            ..Turn::default()
        });
        if let Some(history) = state.history.as_mut() {
            for (title, archived) in [("Update the guide", false), ("Check the release", true)] {
                history.entries.push(CliHistoryEntry {
                    id: format!("demo-{title}"),
                    title: title.into(),
                    provider: Provider::Codex.executable().into(),
                    archived,
                    turns: vec![CliHistoryTurn {
                        prompt: title.into(),
                        reply: "Done.".into(),
                        outcome: "done".into(),
                    }],
                    ..CliHistoryEntry::default()
                });
            }
        }
    }
}
