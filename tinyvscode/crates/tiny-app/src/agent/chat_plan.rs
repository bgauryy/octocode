//! A provider replaces a single plan per turn. Its last reported step statuses remain authoritative.
use super::{ChatEntry, acp::SlotMut};
use tiny_core::agent::acp::PlanEntry;

pub(crate) use tiny_core::agent::acp::PlanOutcome;

impl SlotMut<'_> {
    pub(super) fn update_plan(&mut self, entries: Vec<PlanEntry>, outcome: PlanOutcome) {
        if let Some(ChatEntry::Plan {
            entries: prior,
            outcome: prior_outcome,
        }) = self
            .entries
            .iter_mut()
            .rev()
            .take_while(|entry| entry.role() != Some(super::acp::chat_text::Role::User))
            .find(|entry| matches!(entry, ChatEntry::Plan { .. }))
        {
            *prior = entries;
            *prior_outcome = outcome;
        } else if !entries.is_empty() {
            self.push_entry(ChatEntry::Plan { entries, outcome });
        }
    }

    pub(super) fn settle_plan(&mut self, result: PlanOutcome) {
        for entry in self.entries.iter_mut().rev() {
            if let ChatEntry::Plan { outcome, .. } = entry
                && *outcome == PlanOutcome::Active
            {
                *outcome = result;
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use tiny_core::agent::acp::{AcpEvent, PlanPriority, PlanStatus};

    fn plan(session: &str, statuses: &[PlanStatus], outcome: PlanOutcome) -> AcpEvent {
        AcpEvent::Plan {
            session_id: session.into(),
            entries: statuses
                .iter()
                .enumerate()
                .map(|(i, status)| PlanEntry {
                    description: None,
                    task_ref: None,
                    shared_status: None,
                    id: Some(i.to_string()),
                    content: format!("Step {i}"),
                    priority: PlanPriority::Medium,
                    status: status.clone(),
                })
                .collect(),
            outcome,
        }
    }

    #[test]
    fn plans_replace_in_place_respect_session_and_retain_prior_turn_outcomes() {
        use PlanStatus::{Completed, InProgress, Pending};
        let (home, ws) = (
            super::super::tests::tmp_dir(),
            super::super::tests::tmp_dir(),
        );
        let mut app = App::for_test(home.path().into(), ws.path().into(), true);
        let sid = "current";
        app.on_acp_event(AcpEvent::SessionReady {
            session_id: sid.into(),
        });
        app.on_acp_event(plan("another", &[Completed], PlanOutcome::Active));
        app.on_acp_event(plan(sid, &[], PlanOutcome::Active));
        assert!(app.agent.acp.entries.is_empty());
        app.on_acp_event(plan(
            sid,
            &[InProgress, InProgress, Pending],
            PlanOutcome::Active,
        ));
        app.on_acp_event(AcpEvent::AgentChunk {
            session_id: sid.into(),
            text: "Progress".into(),
        });
        app.on_acp_event(plan(sid, &[Completed, InProgress], PlanOutcome::Active));
        app.on_acp_event(AcpEvent::TurnFinished {
            session_id: sid.into(),
            stop_reason: "cancelled".into(),
            usage: None,
        });
        app.on_acp_event(AcpEvent::UserChunk {
            session_id: sid.into(),
            text: "Another turn".into(),
        });
        app.on_acp_event(plan(sid, &[Pending], PlanOutcome::Active));
        app.on_acp_event(plan(sid, &[], PlanOutcome::Active));
        app.on_acp_event(plan(sid, &[InProgress], PlanOutcome::Active));
        app.on_acp_event(AcpEvent::Error("adapter failed".into()));
        let plans: Vec<_> = app
            .agent
            .acp
            .entries
            .iter()
            .filter_map(|entry| match entry {
                ChatEntry::Plan { entries, outcome } => Some((entries, outcome)),
                _ => None,
            })
            .collect();
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].1, &PlanOutcome::Stopped);
        assert_eq!(plans[0].0[0].status, Completed);
        assert_eq!(plans[0].0[1].status, InProgress);
        assert_eq!(plans[1].1, &PlanOutcome::Failed);
    }
}
