//! Persist vendor conversation references without restarting a model request.
use super::{CliChat, Provider, Session};
use tiny_core::config::CliCheckpoint;
impl CliChat {
    pub(crate) fn checkpoint(&self) -> Vec<CliCheckpoint> {
        self.sessions
            .iter()
            .map(|session| CliCheckpoint {
                provider: session.provider.executable().into(),
                resume: session.resume.clone(),
                draft: session.draft.clone(),
                interrupted: session.running(),
                history: session.history.clone(),
            })
            .collect()
    }
    pub(crate) fn restore(&mut self, saved: Vec<CliCheckpoint>, active: usize) {
        let sessions: Vec<_> = saved
            .into_iter()
            .filter_map(|saved| {
                let provider = Provider::ALL
                    .into_iter()
                    .find(|p| p.executable() == saved.provider)?;
                let mut session = Session::new(self.next_id, provider);
                self.next_id += 1;
                session.resume = saved.resume;
                session.draft = saved.draft;
                session.history = saved.history;
                Some(session)
            })
            .collect();
        if !sessions.is_empty() {
            self.sessions = sessions;
            self.active = active.min(self.sessions.len() - 1);
        }
    }
}
