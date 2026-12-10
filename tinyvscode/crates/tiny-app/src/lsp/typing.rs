//! The keys the pop-ups take, and what typing asks the server for.

use std::sync::Arc;

use eframe::egui::{Id, Key, Memory, Modifiers, Ui};

use super::text::{is_trigger, is_word, word_before};
use super::{Accept, Ask, State, Suggest};
use tiny_ui::design;

impl State {
    /// Takes the keys the open pop-ups use, before the text widget sees them: Up and Down
    /// move through the list, Enter and Tab accept its item, Escape closes the list, else
    /// the signature, else the hover box. Returns the item to accept.
    pub fn take_keys(&mut self, ui: &mut Ui, widget: Id) -> Option<Accept> {
        if self.list.is_none() && self.signature.is_none() && self.hover.is_none() {
            return None;
        }
        // egui takes the keyboard from a text box on Escape before the frame starts: the
        // pop-up takes that Escape, and the keyboard goes back to the text.
        let (focused, was_focused, none_focused) = ui.memory(|memory| {
            (
                memory.has_focus(widget),
                memory.had_focus_last_frame(widget),
                memory.focused().is_none(),
            )
        });
        if !(focused || was_focused || none_focused) {
            return None;
        }
        let mut accept = None;
        let mut escape = false;
        let list = &mut self.list;
        ui.input_mut(|input| {
            if let Some(list) = list
                && (focused || none_focused)
            {
                while tiny_ui::input::take_key(input, Modifiers::NONE, Key::ArrowDown) {
                    list.select(true);
                }
                while tiny_ui::input::take_key(input, Modifiers::NONE, Key::ArrowUp) {
                    list.select(false);
                }
                if tiny_ui::input::take_key(input, Modifiers::NONE, Key::Enter)
                    || tiny_ui::input::take_key(input, Modifiers::NONE, Key::Tab)
                {
                    accept = list.chosen();
                }
            }
            escape = tiny_ui::input::take_key(input, Modifiers::NONE, Key::Escape);
        });
        if accept.is_some() {
            self.close_list();
            ui.memory_mut(|memory| memory.request_focus(widget));
        } else if escape {
            let dismissed = if self.list.is_some() {
                self.close_list();
                "completion"
            } else if self.signature.is_some() {
                self.signature = None;
                self.waiting.signature = None;
                "signature"
            } else {
                self.close_hover();
                "hover"
            };
            ui.memory_mut(|memory| memory.request_focus(widget));
            self.log_escape_dismissal(ui, widget, dismissed);
        }
        accept
    }

    #[expect(
        clippy::print_stderr,
        reason = "TINYEDITOR_TIMING logs Escape popup dismissal and focus restoration"
    )]
    fn log_escape_dismissal(&self, ui: &Ui, widget: Id, dismissed: &str) {
        if std::env::var_os("TINYEDITOR_TIMING").is_some() {
            let remaining = usize::from(self.list.is_some())
                + usize::from(self.signature.is_some())
                + usize::from(self.hover.is_some());
            let focused = ui.memory(Memory::focused);
            eprintln!(
                "tinyeditor: popup escape dismissed={dismissed} remaining_popups={remaining} active_line={:?} focused_matches_editor={} focused={focused:?}",
                self.active_line,
                focused == Some(widget),
            );
        }
    }

    #[cfg(test)]
    pub(crate) fn edited(&mut self, text: &str, caret: Option<usize>, typed: &str, now: f64) {
        self.edited_with_buffer(text, None, caret, typed, now);
    }

    /// The user changed the text, typing `typed` (empty for a deletion): the hover goes, and
    /// the suggestion list and signature help follow the typing.
    pub(crate) fn edited_with_buffer(
        &mut self,
        text: &str,
        buf: Option<&crate::editor::buffer::PieceBuffer>,
        caret: Option<usize>,
        typed: &str,
        now: f64,
    ) {
        self.close_hover();
        self.pointer = None;
        // A signature answer stays good while the call is typed on: only `)`, Escape or a
        // caret moved elsewhere drop it.
        self.waiting.completion = None;
        self.suggest = None;
        let Some(caret) = caret else {
            self.close_list();
            return;
        };
        let Some(server) = &self.server else {
            return;
        };
        let capabilities = Arc::clone(&server.capabilities);
        let last = typed.chars().last();
        let (start, prefix) = word_before(text, caret);
        let delay = design::SUGGEST_DELAY.as_secs_f64();
        if let Some(options) = &capabilities.completion {
            match last.filter(|c| is_trigger(&options.trigger_characters, *c)) {
                Some(trigger) => {
                    self.close_list();
                    self.suggest = Some(Suggest {
                        due: now,
                        trigger: Some(trigger.to_string()),
                    });
                }
                None => match &mut self.list {
                    Some(open) if start == open.start && caret >= open.start => {
                        open.filter(&prefix, false);
                        if open.incomplete {
                            self.suggest = Some(Suggest {
                                due: now + delay,
                                trigger: None,
                            });
                        } else if open.shown.is_empty() {
                            self.close_list();
                        }
                    }
                    Some(_) => self.close_list(),
                    None if last.is_some_and(is_word)
                        && prefix.chars().next().is_some_and(|c| !c.is_ascii_digit()) =>
                    {
                        self.suggest = Some(Suggest {
                            due: now + delay,
                            trigger: None,
                        });
                    }
                    None => {}
                },
            }
        }
        if let Some(options) = &capabilities.signature_help {
            if last == Some(')') {
                self.signature = None;
                self.waiting.signature = None;
            }
            let open = self.signature.is_some() || last == Some(')');
            let asks = last.filter(|c| {
                is_trigger(&options.trigger_characters, *c)
                    || (open && is_trigger(&options.retrigger_characters, *c))
            });
            if let Some(trigger) = asks {
                // The shared copy of the text is made here, for the request, not per frame.
                let payload: Arc<str> = buf.map_or_else(
                    || Arc::from(text),
                    crate::editor::buffer::PieceBuffer::snapshot,
                );
                let seq = self.ask(
                    Ask::Signature {
                        at: caret,
                        trigger: Some(trigger.to_string()),
                    },
                    payload,
                );
                self.waiting.signature = Some(seq);
            }
        }
    }
}
