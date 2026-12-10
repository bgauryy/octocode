//! Messages waiting above the chat composer: edit one back into the draft, remove it, send it
//! now, or resume a queue a stop or an error paused.
use egui::{Align, Label, Layout, RichText, Sense, Ui, Vec2};
use tiny_ui::{design, icons, theme};

use super::AcpPhase;
use crate::agent::acp::queue::PromptQueue;
use crate::app::App;
use crate::shell::smoke::publish_button;

/// The most waiting messages shown as rows; a line counts the rest.
const ROWS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::agent) enum QueueAction {
    Edit(usize),
    Remove(usize),
    SendNow(usize),
    Resume,
}

/// The height the rows take above the composer, `0` for an empty queue.
pub(in crate::agent) fn height(queue: &PromptQueue) -> f32 {
    if queue.is_empty() {
        return 0.0;
    }
    let lines = 1 + queue.len().min(ROWS) + usize::from(queue.len() > ROWS);
    f32::from(u8::try_from(lines).unwrap_or(u8::MAX)) * design::ROW + design::UNIT
}

pub(super) fn show(
    ui: &mut Ui,
    colors: &theme::Theme,
    queue: &PromptQueue,
    phase: AcpPhase,
) -> Option<QueueAction> {
    if queue.is_empty() {
        return None;
    }
    let mut action = None;
    let size = Vec2::new(ui.available_width(), height(queue) - design::UNIT);
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.spacing_mut().item_spacing = Vec2::new(design::UNIT, 0.0);
        header(ui, colors, queue, phase, &mut action);
        for (index, item) in queue.iter().enumerate().take(ROWS) {
            row(ui, colors, (index, item), phase, &mut action);
        }
        if queue.len() > ROWS {
            line(ui, |ui| {
                ui.add(
                    Label::new(
                        RichText::new(format!("{} more waiting", queue.len() - ROWS))
                            .size(design::STATUS_TEXT)
                            .color(colors.weak_text),
                    )
                    .selectable(false),
                );
            });
        }
    });
    ui.add_space(design::UNIT);
    action
}

fn line(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), design::ROW),
        Layout::right_to_left(Align::Center),
        contents,
    );
}

fn header(
    ui: &mut Ui,
    colors: &theme::Theme,
    queue: &PromptQueue,
    phase: AcpPhase,
    action: &mut Option<QueueAction>,
) {
    line(ui, |ui| {
        if queue.is_held() {
            let resume = design::toolbar::control(
                ui,
                "Resume",
                "Send the queued messages now",
                false,
                design::toolbar::label_width(ui, "Resume"),
            );
            publish_button(ui.ctx(), "Resume queue", resume.rect);
            if resume.clicked() {
                *action = Some(QueueAction::Resume);
            }
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let (slot, _) =
                ui.allocate_exact_size(Vec2::new(design::BUTTON, design::ROW), Sense::hover());
            design::count_badge(
                ui,
                slot.right() - design::UNIT,
                slot.center().y,
                (&queue.len().to_string(), design::SMALL),
                (theme::mix(colors.panel, colors.accent, 0.22), colors.text),
                None,
            );
            let status = if queue.is_held() && queue.compaction_failed() {
                "Paused · compaction failed · resume to send"
            } else if queue.is_held() {
                "Paused · resume to send"
            } else {
                match phase {
                    AcpPhase::Compacting => "Queued · sends after compaction",
                    AcpPhase::Busy | AcpPhase::Cancelling => "Queued · sends after this response",
                    _ => "Queued · sends when the agent is ready",
                }
            };
            ui.add(
                Label::new(
                    RichText::new(status)
                        .size(design::STATUS_TEXT)
                        .color(colors.weak_text),
                )
                .selectable(false)
                .truncate(),
            );
        });
    });
}

fn row(
    ui: &mut Ui,
    colors: &theme::Theme,
    (index, (text, attached)): (usize, (&str, usize)),
    phase: AcpPhase,
    action: &mut Option<QueueAction>,
) {
    line(ui, |ui| {
        let remove = ui.add(design::IconButton::new(
            icons::CLOSE,
            "Remove from the queue",
        ));
        publish_button(ui.ctx(), &format!("Remove queued {index}"), remove.rect);
        let tip = if phase == AcpPhase::Busy {
            "Send now: stop this response and send this next"
        } else {
            "Send this next"
        };
        let now = ui.add(design::IconButton::new(icons::AHEAD, tip));
        publish_button(ui.ctx(), &format!("Send queued {index} now"), now.rect);
        if attached > 0 {
            let clip = ui
                .add(
                    Label::new(
                        RichText::new(format!("{} {attached}", icons::FILES))
                            .size(design::STATUS_TEXT)
                            .color(colors.weak_text),
                    )
                    .selectable(false),
                )
                .on_hover_text(format!("Carries {attached} attachment(s)"));
            publish_button(ui.ctx(), &format!("Queued {index} attachments"), clip.rect);
        }
        let edit = ui
            .with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(design::BUTTON);
                ui.add(
                    Label::new(RichText::new(summary(text)).color(colors.text))
                        .selectable(false)
                        .truncate()
                        .sense(Sense::click()),
                )
                .on_hover_text("Edit: move this message back into the draft")
            })
            .inner;
        edit.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, "Edit queued message")
        });
        publish_button(ui.ctx(), &format!("Edit queued {index}"), edit.rect);
        let chosen = [
            (remove.clicked(), QueueAction::Remove(index)),
            (now.clicked(), QueueAction::SendNow(index)),
            (edit.clicked(), QueueAction::Edit(index)),
        ];
        if let Some((_, chosen)) = chosen.into_iter().find(|(clicked, _)| *clicked) {
            *action = Some(chosen);
        }
    });
}

/// The first line of a message, marked when more follows.
fn summary(text: &str) -> String {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default();
    if lines.next().is_some() {
        format!("{first} …")
    } else {
        first.to_owned()
    }
}

impl App {
    /// Applies one queue row action on slot `slot`; returns whether the draft changed.
    pub(in crate::agent) fn apply_queue_action(
        &mut self,
        slot: usize,
        action: QueueAction,
    ) -> bool {
        let Some(mut s) = self.agent.acp.slot_mut(slot) else {
            return false;
        };
        let mut stop = false;
        let mut steer = false;
        let mut edited = false;
        match action {
            QueueAction::Edit(index) => {
                if let Some(attachments) = s.queue.edit(index, s.draft) {
                    s.give_back_attachments(attachments);
                    edited = true;
                }
            }
            QueueAction::Remove(index) => drop(s.queue.remove(index)),
            QueueAction::Resume => s.queue.resume(),
            QueueAction::SendNow(index) => {
                s.queue.send_now(index);
                stop = *s.phase == AcpPhase::Busy;
                steer = stop
                    && s.capabilities.can_steer
                    && s.queue.iter().next().is_some_and(|(_, n)| n == 0);
            }
        }
        if steer && self.steer_front(slot) {
            stop = false;
        }
        if stop {
            self.cancel_active_acp();
        }
        self.pump_queue(slot);
        edited
    }

    /// **Send now** while a turn runs, when the agent takes steer messages: the first
    /// message joins that turn. Returns whether it went; a refused one stays first in line.
    fn steer_front(&mut self, slot: usize) -> bool {
        let Some(front) = self
            .agent
            .acp
            .slot_mut(slot)
            .and_then(|s| s.queue.take_for_steer())
        else {
            return false;
        };
        if self.steer_slot(slot, &front.text) {
            return true;
        }
        if let Some(s) = self.agent.acp.slot_mut(slot) {
            s.queue.requeue_front(front);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{PromptQueue, height, summary};
    use crate::agent::acp::queue::Queued;

    #[test]
    fn rows_stay_bounded_and_show_the_first_line() {
        let mut queue = PromptQueue::default();
        assert!(height(&queue).abs() < f32::EPSILON);
        assert!(queue.push(Queued::text("one")).is_ok());
        let one = height(&queue);
        for i in 0..10 {
            assert!(queue.push(Queued::text(i.to_string())).is_ok());
        }
        let many = height(&queue);
        assert!(queue.push(Queued::text("more")).is_ok());
        assert!(one > 0.0 && many > one && (height(&queue) - many).abs() < f32::EPSILON);
        assert_eq!(summary("fix it\nand more"), "fix it …");
        assert_eq!(summary("only"), "only");
    }
}
