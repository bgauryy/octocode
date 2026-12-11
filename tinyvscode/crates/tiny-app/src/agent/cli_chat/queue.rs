//! Messages sent while a CLI turn runs wait here, per session, with the Tiny Agent queue's
//! rules ([`crate::agent::acp::queue`]): after a turn ends normally the waiting messages up to the
//! next slash command go as one prompt, joined with blank lines; a slash command goes alone;
//! a stopped or failed turn holds the queue until the person resumes it.
use egui::{RichText, Ui};
use tiny_ui::{design, icons};

use super::Session;
use crate::agent::acp::queue::{MAX_QUEUED, runs_alone};
use crate::shell::smoke::publish_button;

const SEPARATOR: &str = "\n\n";

impl Session {
    /// Adds `text` at the end of the queue; a full queue gives it back.
    pub(crate) fn enqueue(&mut self, text: String) -> Result<(), String> {
        if self.queue.len() >= MAX_QUEUED {
            return Err(text);
        }
        self.queue.push_back(text);
        Ok(())
    }

    /// The next prompt to send once the session is idle: a slash command alone, or every
    /// message before the next one, joined. `None` while running, held or empty.
    pub(crate) fn next_batch(&mut self) -> Option<String> {
        if self.running() || self.queue_held {
            return None;
        }
        let mut batch = self.queue.pop_front()?;
        if runs_alone(&batch) {
            return Some(batch);
        }
        while let Some(next) = self.queue.pop_front_if(|next| !runs_alone(next)) {
            batch.push_str(SEPARATOR);
            batch.push_str(&next);
        }
        Some(batch)
    }

    /// A batch that could not start returns to the front and holds the queue.
    pub(crate) fn hold_batch(&mut self, batch: String) {
        self.queue.push_front(batch);
        self.queue_held = true;
    }
}

/// The room the queue rows take above the composer.
pub(super) fn height(session: &Session) -> f32 {
    if session.queue.is_empty() {
        return 0.0;
    }
    // At most MAX_QUEUED rows plus the Resume row.
    let rows = session.queue.len() + usize::from(session.queue_held);
    let rows = u16::try_from(rows).map_or(f32::from(u16::MAX), f32::from);
    rows * design::ROW + design::UNIT
}

/// Each waiting message's first line with a Remove button, and Resume while held.
pub(super) fn rows(ui: &mut Ui, session: &mut Session) {
    if session.queue.is_empty() {
        return;
    }
    ui.add_space(design::UNIT);
    let muted = ui.visuals().weak_text_color();
    if session.queue_held {
        ui.horizontal(|ui| {
            ui.set_height(design::ROW);
            ui.label(
                RichText::new("Queue paused after the last turn")
                    .small()
                    .color(muted),
            );
            let resume = design::button(ui, "Resume").on_hover_text("Send the waiting messages");
            publish_button(ui.ctx(), "CLI queue resume", resume.rect);
            if resume.clicked() {
                session.queue_held = false;
            }
        });
    }
    let mut removed = None;
    for (index, text) in session.queue.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.set_height(design::ROW);
            let remove = ui.add(design::IconButton::new(
                icons::CLOSE,
                "Remove from the queue",
            ));
            publish_button(ui.ctx(), &format!("CLI queued remove {index}"), remove.rect);
            if remove.clicked() {
                removed = Some(index);
            }
            let line = text.lines().next().unwrap_or_default();
            ui.add(
                egui::Label::new(RichText::new(line).small().color(muted))
                    .truncate()
                    .selectable(false),
            )
            .on_hover_text(text.as_str());
        });
    }
    if let Some(index) = removed {
        session.queue.remove(index);
        if session.queue.is_empty() {
            session.queue_held = false;
        }
    }
}
