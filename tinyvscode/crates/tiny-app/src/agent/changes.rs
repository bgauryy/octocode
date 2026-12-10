//! The "N files changed" cards: one per agent whose edits can still be reviewed or undone,
//! with the primary View Changes, the inline Hunks and Revert. The Activity tab and the end
//! of a chat's transcript draw the same cards; the clicks come back to the caller, which
//! acts on them once the drawing borrow ends.
use egui::{RichText, Ui};
use tiny_ui::{design, theme::Theme};

use crate::app::App;
use crate::shell::smoke::publish_button;

/// What a click on the cards asked for this frame.
#[derive(Default)]
pub(super) struct Clicks {
    toggle_inline: Option<String>,
    review: Option<String>,
    revert: Option<String>,
}

/// The agents with changes and their file counts, and the one whose hunks show inline.
pub(super) struct Changes {
    summaries: Vec<(String, usize)>,
    inline: Option<String>,
}

impl Changes {
    pub(super) fn is_empty(&self) -> bool {
        self.summaries.is_empty()
    }

    /// Draws a card for each agent's changes.
    pub(super) fn show(&self, ui: &mut Ui, theme: &Theme) -> Clicks {
        let mut clicks = Clicks::default();
        for (client, count) in &self.summaries {
            let inline_on = self.inline.as_deref() == Some(client.as_str());
            design::card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let files = if *count == 1 { "file" } else { "files" };
                ui.label(
                    RichText::new(format!("{count} {files} changed"))
                        .size(design::TEXT)
                        .strong()
                        .color(theme.text),
                );
                ui.label(
                    RichText::new(client.as_str())
                        .small()
                        .color(theme.weak_text),
                );
                ui.add_space(design::UNIT);
                ui.horizontal_wrapped(|ui| {
                    let review = design::primary_button(ui, "View Changes", theme.on_accent(), 0.0)
                        .on_hover_text(
                            "Open unified multi-file hunk review (Accept / Reject / Stage)",
                        );
                    if review.clicked() {
                        clicks.review = Some(client.clone());
                    }
                    let label = if inline_on { "Hide Hunks" } else { "Hunks" };
                    let hunks = design::button(ui, label)
                        .on_hover_text("Toggle inline multi-file hunk review inside the panel");
                    publish_button(ui.ctx(), &format!("inline-review:{client}"), hunks.rect);
                    if hunks.clicked() {
                        clicks.toggle_inline = Some(client.clone());
                    }
                    if design::button(ui, "Revert")
                        .on_hover_text("Restore pre-edit snapshots for this agent changeset")
                        .clicked()
                    {
                        clicks.revert = Some(client.clone());
                    }
                });
            });
            ui.add_space(design::UNIT);
        }
        clicks
    }
}

impl App {
    /// The changes the cards show now.
    pub(super) fn changes(&mut self) -> Changes {
        Changes {
            summaries: self.agent.changesets.summaries(),
            inline: self.inline_client(),
        }
    }

    /// What the chat in `slot` shows under its transcript: the changes to review and the
    /// turn's live totals and retry.
    pub(super) fn turn_tail(
        &mut self,
        slot: usize,
    ) -> (Changes, Option<super::transcript::footer::Extras>) {
        let state = self.agent.acp.slot_mut(slot);
        // The swarm rows offer to stop one worker only while the turn runs and the agent can.
        let can_stop = state.as_ref().is_some_and(|s| {
            s.capabilities.can_stop_swarm_worker && *s.phase == super::AcpPhase::Busy
        });
        let extras = state.map(|s| super::transcript::footer::Extras::of(s.turn));
        super::transcript::allow_stop(&self.ctx, can_stop);
        (self.changes(), extras)
    }

    /// Acts on what the turn's rows asked for this frame: a worker to stop, a retry now, the
    /// last message sent again.
    pub(super) fn apply_turn_requests(&mut self, slot: usize, retry_now: bool) {
        if let Some((tool_call, worker)) = super::transcript::take_stop(&self.ctx) {
            self.stop_swarm_worker(slot, &tool_call, &worker);
        }
        if retry_now {
            self.retry_now(slot);
        }
        if super::transcript::take_retry(&self.ctx) {
            self.retry_last_prompt(slot);
        }
    }

    /// Acts on what the cards were clicked for.
    pub(super) fn apply_change_clicks(&mut self, clicks: Clicks) {
        if let Some(client) = clicks.toggle_inline {
            self.toggle_inline_review(&client);
        }
        if let Some(client) = clicks.review {
            self.open_agent_multi_review(&client);
        }
        if let Some(client) = clicks.revert {
            let files = self
                .agent
                .changesets
                .peek_client(&client)
                .map_or(0, |cs| cs.files.len());
            self.confirm_revert = Some((client, files));
        }
    }
}
