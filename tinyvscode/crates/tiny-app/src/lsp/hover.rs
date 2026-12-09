//! The hover box: the pointer resting on a word asks the server about it, and the box shows
//! the problems there first, then the server's Markdown.

use std::ops::Range;
use std::sync::Arc;

use eframe::egui::{Context, Id, RichText, Ui};

use super::place::{anchor, popup};
use super::text::{char_under, word_at};
use super::waves::{severity_color, severity_name};
use super::{Ask, Drawn, HoverBox, LanguageOf, Rest, State};
use tiny_ui::design;

impl State {
    /// Opens the hover box (or the preview, with Cmd) for the word at `at`.
    pub(crate) fn open_hover(
        &mut self,
        text: impl super::IntoSharedStr,
        at: usize,
        word: Range<usize>,
        preview: bool,
        pinned: bool,
    ) {
        let Some(server) = &self.server else {
            return;
        };
        let capabilities = Arc::clone(&server.capabilities);
        let problems = if preview {
            Vec::new()
        } else {
            self.problems_at(&word)
        };
        let ask = if preview {
            capabilities.definition.then_some(Ask::Preview { at })
        } else {
            capabilities.hover.then_some(Ask::Hover { at })
        };
        if ask.is_none() && problems.is_empty() {
            self.close_hover();
            return;
        }
        self.waiting.hover = ask.map(|ask| self.ask(ask, text));
        self.hover = Some(HoverBox {
            word,
            preview,
            problems,
            markdown: None,
            pinned,
        });
    }

    /// The pointer resting on a word opens the hover box; with Cmd held the word is a link
    /// whose definition is previewed, and a click goes there.
    pub(crate) fn follow_pointer(&mut self, ui: &Ui, drawn: &Drawn<'_>, now: f64) {
        let Some(server) = &self.server else {
            return;
        };
        // A scripted run's box stays as asked for, wherever the pointer is.
        if self.hover.as_ref().is_some_and(|open| open.pinned) {
            return;
        }
        let definition = server.capabilities.definition;
        let ctx = ui.ctx();
        let (pointer, command, down, clicked) = ui.input(|input| {
            (
                input.pointer.hover_pos(),
                input.modifiers.command,
                input.pointer.any_down(),
                input.pointer.primary_clicked(),
            )
        });
        // On this editor's text, not under a pop-up or a menu above it.
        let on_text = pointer.filter(|at| {
            drawn.viewport.contains(*at)
                && ctx
                    .layer_id_at(*at)
                    .is_none_or(|layer| layer == ui.layer_id())
        });
        let target = on_text.and_then(|at| {
            let local_index = char_under(drawn.galley, at - drawn.origin)?;
            let local_word = word_at(drawn.galley, local_index)?;
            let base = drawn.char_offset;
            Some((
                base + local_index,
                base + local_word.start..base + local_word.end,
            ))
        });
        let over_popup = pointer.is_some_and(|at| self.rects.iter().any(|rect| rect.contains(at)));
        match &target {
            Some((at, word)) => {
                let same = self
                    .pointer
                    .as_ref()
                    .is_some_and(|rest| rest.word == *word && rest.command == command);
                if !same {
                    if self.hover.as_ref().is_some_and(|open| {
                        !open.pinned && (open.word != *word || open.preview != command)
                    }) {
                        self.close_hover();
                    }
                    self.pointer = Some(Rest {
                        at: *at,
                        word: word.clone(),
                        since: now,
                        asked: false,
                        command,
                    });
                }
            }
            None if over_popup => {}
            None => {
                self.pointer = None;
                if self.hover.as_ref().is_some_and(|open| !open.pinned) {
                    self.close_hover();
                }
            }
        }
        if command
            && definition
            && let Some((at, word)) = &target
            && self.follow_link(ui, drawn, *at, word, clicked)
        {
            return;
        }
        if down {
            return;
        }
        let Some(rest) = &mut self.pointer else {
            return;
        };
        if rest.asked {
            return;
        }
        let due = rest.since + design::HOVER_DELAY.as_secs_f64();
        if now < due {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
            return;
        }
        rest.asked = true;
        let (at, word, preview) = (rest.at, rest.word.clone(), rest.command && definition);
        if rest.command && !definition {
            return;
        }
        self.open_hover(drawn.snapshot_arc(), at, word, preview, false);
    }

    /// Draws the hover box when it has something to show; returns whether the server's
    /// answer is in it.
    pub(crate) fn draw_hover(
        &mut self,
        ctx: &Context,
        drawn: &Drawn<'_>,
        language_of: LanguageOf<'_>,
    ) -> bool {
        let Some(open) = &self.hover else {
            return false;
        };
        if open.problems.is_empty() && open.markdown.is_none() {
            return false;
        }
        let view = &mut self.hover_view;
        let id = Id::unique(("lsp-hover", drawn.editor));
        let rect = popup(ctx, drawn, id, anchor(drawn, open.word.start), true, |ui| {
            for (severity, message) in &open.problems {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(severity_name(*severity))
                            .color(severity_color(ui, *severity))
                            .strong(),
                    );
                    ui.label(message.as_str());
                });
            }
            if let Some((seq, markdown)) = &open.markdown {
                if !open.problems.is_empty() {
                    ui.separator();
                }
                view.show_keyed(ui, *seq, markdown, language_of);
            }
        });
        let answered = open.markdown.is_some();
        self.rects.push(rect);
        answered
    }
}
