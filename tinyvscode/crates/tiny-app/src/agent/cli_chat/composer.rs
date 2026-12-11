//! The CLI composer and the live line of a running turn. Enter sends and Shift+Enter breaks
//! the line, as in the Tiny Agent's composer; Escape stops a running turn. `@` lists the
//! workspace's files and `/` its local skills, with the Tiny Agent composer's lists: the CLI
//! runs in the workspace, so an `@path` and a skill's `SKILL.md` path are readable to it. The
//! CLIs' own slash commands are not offered: they run headless, where those belong to their
//! interactive screens.
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Margin, Rect, RichText, TextEdit, Ui};
use tiny_core::agent::cli::headless::Provider;
use tiny_ui::design::{self, loader, toolbar};
use tiny_ui::{icons, providers};

use crate::agent::composer::{self, Look, NEW_LINE, SEND, Slash};
use crate::app::App;
use crate::shell::dnd;
use crate::shell::smoke::publish_button;

/// The room the composer takes below the conversation: three lines and its button row.
pub(super) const HEIGHT: f32 = 3.0 * design::ROW + design::BUTTON + 6.0 * design::UNIT;

/// The running turn's line: a turning arc, what the CLI is doing in a sweeping accent
/// gradient, a cue for the phase (a wave while it thinks, typing dots while it writes), the
/// seconds so far, and a moving bar under it all. Every mark ticks on the shared ambient
/// clock, so reduced motion stills it and a hidden window stops it.
pub(super) fn live_status(ui: &mut Ui, phase: &super::session::Phase, started: Option<Instant>) {
    use super::session::Phase;
    let seconds = started.map_or(0, |at| at.elapsed().as_secs());
    let accent = ui.visuals().hyperlink_color;
    let muted = ui.visuals().weak_text_color();
    let response = ui
        .horizontal(|ui| {
            loader::wait_arc(ui, design::ICON, accent);
            let label = phase.label();
            let galley =
                design::label_galley(ui, &label, design::TEXT, muted, ui.available_width());
            let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), &label)
            });
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_live(egui::accesskit::Live::Polite);
            });
            loader::text_sweep(ui, rect.min, &galley, rect, (muted, accent), true);
            match phase {
                Phase::Thinking => {
                    loader::thinking_wave(ui, design::ICON * 0.75, (muted, accent), true);
                }
                Phase::Responding => loader::typing_dots(ui, true),
                Phase::Idle | Phase::Working(_) | Phase::Stopping => {}
            }
            if seconds > 0 {
                ui.label(RichText::new(format!("{seconds}s")).small().color(muted));
            }
        })
        .response;
    loader::stream_bar(ui, (accent, accent), None);
    publish_button(ui.ctx(), "CLI status", response.rect);
    // The seconds tick even with motion reduced.
    ui.ctx().request_repaint_after(Duration::from_secs(1));
}

impl App {
    pub(super) fn cli_composer(&mut self, ui: &mut Ui, enabled: bool) {
        let installed = {
            let state = &self.agent.cli_chat;
            state.program(state.active().provider).is_some()
        };
        let focus = std::mem::take(&mut self.agent.cli_chat.focus);
        let on_accent = self.theme.on_accent();
        let look = Look::of(&self.theme);
        let trusted = !self.restricted && !self.workspace_spec.is_empty();
        let (workspace, home) = (self.root.clone(), self.home.clone());
        let slash = Slash::new(false, false, &workspace, &home);
        let files = &self.files;
        let catalog = self.agent.cli_chat.shown(&self.config.cli_chat.disabled);
        let discovering = self.agent.cli_chat.discovering();
        let session = self.agent.cli_chat.active_mut();
        let running = session.running();
        super::queue::rows(ui, session);
        let id = ui.make_persistent_id(("cli-draft", session.id));
        let focused = ui.memory(|m| m.has_focus(id));
        let lists = (enabled && installed && trusted).then_some((&slash, files));
        let list_open = focused
            && lists
                .is_some_and(|lists| composer::list_keys(ui.ctx(), id, &mut session.draft, lists));
        let (submit, stop) = composer_keys(ui.ctx(), id, focused, (running, list_open));
        ui.add_space(design::UNIT);
        let frame = design::well(ui).inner_margin(Margin::same(design::PAD));
        let mut send = false;
        let mut stopped = false;
        let frame_resp = frame.show(ui, |ui| {
            let hint = if running {
                "The CLI is working… Enter queues the next message"
            } else {
                "Message the CLI · Enter to send · Shift+Enter for a new line"
            };
            let input = ui.add_enabled(
                enabled && installed,
                TextEdit::multiline(&mut session.draft)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .return_key(NEW_LINE)
                    .hint_text(hint),
            );
            ui.ctx().accesskit_node_builder(input.id, |node| {
                node.set_label("Message the CLI");
            });
            publish_button(ui.ctx(), "CLI composer", input.rect);
            if focus {
                input.request_focus();
            }
            if let Some((slash, files)) = lists {
                let files = (!files.is_empty()).then_some(files);
                composer::show_lists(ui, &input, &look, &mut session.draft, (slash, files));
            }
            let row = bottom_row(
                ui,
                session,
                (&catalog, discovering),
                (enabled && installed, on_accent),
            );
            let typed = enabled && installed && !session.draft.trim().is_empty();
            send = row.send || (typed && submit);
            stopped = row.stop;
        });
        let open = composer::lists_open(ui.ctx(), id, &self.agent.cli_chat.active().draft);
        self.follow_lists(ui, id, open, None);
        if trusted {
            self.cli_composer_drop_zone(ui, frame_resp.response.rect);
        }
        if stop || stopped {
            self.agent.cli_chat.active_mut().stop();
        }
        if send {
            self.send_cli_chat();
        }
    }

    /// Dropping a workspace file (an image included) onto the CLI composer writes an
    /// `@path` text reference into the draft: the headless CLI protocol carries only a text
    /// prompt, so the CLI reads the file itself, the same as a typed `@` reference.
    fn cli_composer_drop_zone(&mut self, ui: &Ui, rect: Rect) {
        let ctx = ui.ctx();
        if !ui.rect_contains_pointer(rect) {
            return;
        }
        if matches!(dnd::active_drag(ctx), Some(dnd::DragSource::External(_))) {
            design::drop_target(ui, rect, self.theme.accent, true, true);
            dnd::set_badge(ctx, "Insert file reference", true);
        }
        let dropped = dnd::pending_os_drops(ctx);
        if dropped.is_empty() {
            return;
        }
        dnd::mark_os_drop_consumed(ctx);
        for path in dropped {
            self.insert_cli_file_reference(&path);
        }
    }

    fn insert_cli_file_reference(&mut self, path: &std::path::Path) {
        if !path.is_file() {
            return self.notify("Drop files, not folders, onto the message", true);
        }
        let Some(label) = self.chat_file_label(path) else {
            return self.notify("Choose a file inside a trusted workspace folder", true);
        };
        append_reference(&mut self.agent.cli_chat.active_mut().draft, &label);
    }
}

/// Appends an `@label` reference to `draft`, spacing it from any text already there.
fn append_reference(draft: &mut String, label: &str) {
    if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
        draft.push(' ');
    }
    draft.push_str(&composer::reference(label));
    draft.push(' ');
}

/// What the composer's bottom row was asked for this frame.
struct RowAsk {
    send: bool,
    stop: bool,
}

/// The session's CLI (a picker while the session is fresh) and Send, or Stop while it runs.
fn bottom_row(
    ui: &mut Ui,
    session: &mut super::Session,
    (catalog, discovering): (&[(Provider, Option<PathBuf>)], bool),
    (usable, on_accent): (bool, egui::Color32),
) -> RowAsk {
    let running = session.running();
    let ready = usable && !running && !session.draft.trim().is_empty();
    let mut ask = RowAsk {
        send: false,
        stop: false,
    };
    ui.horizontal(|ui| {
        let glyph =
            providers::executable_icon(Some(session.provider.executable())).unwrap_or(icons::MORE);
        let label = format!("{glyph} {}", session.provider.name());
        if session.fresh() {
            let text = format!("{label} {}", icons::EXPANDED);
            let width = toolbar::label_width(ui, &text);
            let picker =
                toolbar::control(ui, &text, "Choose the CLI for this session", false, width);
            publish_button(ui.ctx(), "CLI provider", picker.rect);
            let current = Some(session.provider);
            egui::Popup::menu(&picker).show(|ui| {
                if let Some(provider) =
                    super::strip::provider_choices(ui, catalog, discovering, current)
                {
                    session.provider = provider;
                    ui.close();
                }
            });
        } else {
            ui.label(
                RichText::new(label)
                    .small()
                    .color(ui.visuals().weak_text_color()),
            )
            .on_hover_text("A session keeps its CLI: start a new session for another");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if running {
                let stop = design::button(ui, "Stop").on_hover_text("Stop the CLI (Esc)");
                publish_button(ui.ctx(), "CLI Stop", stop.rect);
                ask.stop = stop.clicked();
            } else {
                let send = ui
                    .add_enabled_ui(ready, |ui| {
                        design::primary_button(ui, "Send", on_accent, 0.0)
                    })
                    .inner
                    .on_hover_text("Send (Enter) · Shift+Enter for a new line");
                publish_button(ui.ctx(), "CLI Send", send.rect);
                ask.send = ready && send.clicked();
            }
        });
    });
    ask
}

/// Enter (or Cmd+Enter) sends and Escape stops a running turn. While a `/` or `@` list is
/// open (`list_open`) it took Enter and Escape first; Cmd+Enter still sends.
fn composer_keys(
    ctx: &egui::Context,
    id: egui::Id,
    focused: bool,
    (running, list_open): (bool, bool),
) -> (bool, bool) {
    if !focused || tiny_ui::input::composing(ctx, id) {
        return (false, false);
    }
    let keys = |key: egui::KeyboardShortcut| {
        focused && ctx.input_mut(|i| tiny_ui::input::take_key(i, key.modifiers, key.logical_key))
    };
    let submit = (!list_open && keys(SEND))
        || keys(egui::KeyboardShortcut::new(
            egui::Modifiers::COMMAND,
            egui::Key::Enter,
        ));
    let stop = running
        && !list_open
        && keys(egui::KeyboardShortcut::new(
            egui::Modifiers::NONE,
            egui::Key::Escape,
        ));
    (submit, stop)
}

#[cfg(test)]
mod tests;
