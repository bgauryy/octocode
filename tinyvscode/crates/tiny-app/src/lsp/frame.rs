//! One frame of the editor's pop-ups: edits and the pointer are followed, due requests are
//! sent, answers are taken, and everything is drawn.

use std::sync::Arc;

use eframe::egui::{Context, Ui};
use tiny_core::lsp::Position;

use super::completion::List;
use super::definition::paint_link;
use super::text::{word_at, word_before};
use super::{Accept, Answer, Ask, Asked, Drawn, SignatureBox, State};
use crate::markdown::view::fence_path;

impl State {
    /// Takes a server's answer; one to a request that is no longer the newest of its kind
    /// is dropped.
    pub fn answer(&mut self, seq: u64, answer: Answer) {
        match answer {
            Answer::Hover(hover) => {
                if self
                    .waiting
                    .hover
                    .take_if(|newest| *newest == seq)
                    .is_none()
                {
                    return;
                }
                if let Some(open) = &mut self.hover {
                    open.markdown = hover.map(|hover| (seq, hover.markdown));
                }
            }
            Answer::Preview(markdown) => {
                if self
                    .waiting
                    .hover
                    .take_if(|newest| *newest == seq)
                    .is_none()
                {
                    return;
                }
                if let Some(open) = &mut self.hover {
                    open.markdown = markdown.map(|text| (seq, text));
                }
            }
            // The app opens it.
            Answer::GoTo(_)
            | Answer::References(_)
            | Answer::Locations { .. }
            | Answer::Rename(_)
            | Answer::CodeAction(_)
            | Answer::Format(_) => {}
            Answer::InlayHints(items) => self.inlays.on_answer(seq, items),
            Answer::Completion(completions) => {
                let Some(asked) = self.waiting.completion.take_if(|asked| asked.seq == seq) else {
                    return;
                };
                let list = List::new(completions, asked.start, asked.at, &asked.prefix);
                self.list = (!list.shown.is_empty()).then_some(list);
            }
            Answer::Resolved(item) => {
                let Some((_, index)) = self.waiting.resolve.take_if(|(newest, _)| *newest == seq)
                else {
                    return;
                };
                if let Some(item) = item
                    && let Some(list) = &mut self.list
                    && let Some(old) = list.items.get_mut(index)
                    && old.label == item.label
                {
                    *old = item;
                    if list.docs.as_ref().is_some_and(|(shown, _)| *shown == index) {
                        list.docs = None;
                    }
                }
            }
            Answer::Signature(help) => {
                if self
                    .waiting
                    .signature
                    .take_if(|newest| *newest == seq)
                    .is_none()
                {
                    return;
                }
                self.signature = help
                    .filter(|help| !help.signatures.is_empty())
                    .map(|help| SignatureBox { seq, help });
            }
            Answer::DocumentSymbols(items) => {
                self.doc_symbols = items
                    .into_iter()
                    .map(|s| super::DocSymbol {
                        name: s.name,
                        kind: s.kind.to_owned(),
                        line: s.line,
                    })
                    .collect();
            }
        }
    }

    /// Everything after the text widget drew: follows edits and the pointer, sends what is
    /// due, underlines problems and draws the pop-ups. Returns a suggestion clicked in the
    /// list, to accept.
    pub fn after(&mut self, ui: &mut Ui, drawn: &Drawn<'_>) -> Option<Accept> {
        let ctx = ui.ctx().clone();
        let now = ui.input(|input| input.time);
        let frame = ctx.cumulative_frame_nr();
        // Not drawn on the frame before: another tab was on show, or the window was hidden.
        let shown_before = self.frame.is_some_and(|last| last + 1 >= frame);
        if !shown_before {
            self.close_all();
        }
        self.frame = Some(frame);
        let text_changed = self.text_hash.is_some_and(|hash| hash != drawn.text_hash);
        self.text_hash = Some(drawn.text_hash);
        if drawn.changed {
            self.edited_with_buffer(drawn.text, drawn.buf, drawn.caret, drawn.typed, now);
        } else if text_changed {
            // Changed by the app (undo, an accepted suggestion, a reload): places moved.
            self.close_all();
        } else if self.caret != drawn.caret {
            self.close_list();
            self.signature = None;
            self.waiting.signature = None;
        }
        self.caret = drawn.caret;
        self.active_line = super::place::active_line_bounds(drawn);
        #[cfg(test)]
        {
            self.origin = Some(drawn.origin);
        }
        let prefs = crate::editor::prefs::EditorPrefs::current(ui);
        self.suggest_paths(drawn, &ctx);
        super::snippets::merge_into_list(&ctx, drawn, &mut self.list);
        if self.server.is_none() {
            self.outbox.clear();
            if !self.diagnostics.is_empty() {
                self.problems(drawn.text, drawn.text_hash);
                self.paint_waves(ui, drawn);
                if prefs.error_lens {
                    self.paint_error_lens_cached(ui, drawn, prefs.error_lens_max_problems);
                }
            }
            self.rects.clear();
            return self.draw(&ctx, drawn);
        }
        self.problems(drawn.text, drawn.text_hash);
        self.scripted(&ctx, drawn);
        self.follow_pointer(ui, drawn, now);
        if let Some(open) = &self.hover
            && open.preview
        {
            paint_link(ui, drawn, &open.word);
        }
        self.send_due(&ctx, drawn, now);
        self.step_inlays(ui, drawn, &prefs, now);
        self.paint_waves(ui, drawn);
        if prefs.error_lens && !self.diagnostics.is_empty() {
            self.paint_error_lens_cached(ui, drawn, prefs.error_lens_max_problems);
        }
        let pressed = ui.input(|input| {
            input
                .pointer
                .any_pressed()
                .then(|| input.pointer.press_origin())
                .flatten()
        });
        let pinned = self.hover.as_ref().is_some_and(|open| open.pinned);
        if let Some(at) = pressed
            && !pinned
            && !self.rects.iter().any(|rect| rect.contains(at))
        {
            self.close_hover();
        }
        self.rects.clear();
        let chosen = self.draw(&ctx, drawn);
        self.log_probe_geometry(&ctx, drawn);
        if let Some(server) = &self.server {
            for request in self.outbox.drain(..) {
                (server.sink)(request);
            }
        }
        chosen
    }

    /// A scripted run's hover or suggestion request (`TINYEDITOR_SMOKE_HOVER`, `_COMPLETE`).
    pub(crate) fn scripted(&mut self, ctx: &Context, drawn: &Drawn<'_>) {
        let Some(probe) = crate::shell::smoke::lsp_probe(ctx) else {
            return;
        };
        if probe.nonce == self.probe {
            return;
        }
        self.probe = probe.nonce;
        let line_start = tiny_core::lsp::char_index_of(
            drawn.text,
            Position {
                line: probe.line.saturating_sub(1),
                character: 0,
            },
        );
        let line_end = tiny_core::lsp::char_index_of(
            drawn.text,
            Position {
                line: probe.line.saturating_sub(1),
                character: u32::MAX,
            },
        );
        let at = (line_start + probe.column.saturating_sub(1) as usize).min(line_end);
        match probe.kind {
            crate::shell::smoke::Probe::Hover | crate::shell::smoke::Probe::Preview => {
                let preview = probe.kind == crate::shell::smoke::Probe::Preview;
                if let Some(local_at) = at.checked_sub(drawn.char_offset)
                    && let Some(word) = word_at(drawn.galley, local_at)
                {
                    let global_word = drawn.char_offset + word.start..drawn.char_offset + word.end;
                    self.open_hover(drawn.snapshot_arc(), at, global_word, preview, true);
                }
            }
            crate::shell::smoke::Probe::Complete => {
                let local_at = at.saturating_sub(drawn.char_offset);
                crate::editor::view::select(ctx, drawn.widget, local_at, local_at);
                self.caret = Some(at);
                if self.completion_options().is_some() {
                    let (start, prefix) = word_before(drawn.text, at);
                    let seq = self.ask(Ask::Completion { at, trigger: None }, drawn.snapshot_arc());
                    self.waiting.completion = Some(Asked {
                        seq,
                        at,
                        start,
                        prefix,
                    });
                }
            }
        }
    }

    /// Suggests relative file paths in strings, or local `[[snippet]]` items without a server.
    fn suggest_paths(&mut self, drawn: &Drawn<'_>, ctx: &Context) {
        let explicit = std::mem::take(&mut self.path_suggest_due);
        let try_path = explicit || (drawn.changed && !drawn.typed.is_empty());
        if try_path
            && let Some(caret) = drawn.caret
            && let Some((seg_start, partial, items)) = super::path_complete::complete_relative_paths(
                drawn.path,
                drawn.text,
                caret,
                &mut self.path_dirs,
            )
        {
            let list = List::new(items, seg_start, caret, &partial);
            if !list.shown.is_empty() {
                self.list = Some(list);
                return;
            }
        }
        if self.completion_options().is_none() {
            super::snippets::suggest_without_server(ctx, drawn, explicit, &mut self.list);
        }
    }

    /// Sends the suggestion request and the details request when they are due.
    pub(crate) fn send_due(&mut self, ctx: &Context, drawn: &Drawn<'_>, now: f64) {
        if self
            .server
            .as_ref()
            .is_some_and(|s| s.capabilities.refactor.document_symbol)
            && self.doc_symbols_hash != Some(drawn.text_hash)
        {
            // Asked once typing rests, not on every keystroke.
            const REST: f64 = 0.3;
            let due = match self.doc_symbols_due {
                Some((hash, due)) if hash == drawn.text_hash => due,
                _ => {
                    let first = self.doc_symbols_hash.is_none();
                    let due = if first { now } else { now + REST };
                    self.doc_symbols_due = Some((drawn.text_hash, due));
                    due
                }
            };
            if now >= due {
                self.doc_symbols_hash = Some(drawn.text_hash);
                self.doc_symbols_due = None;
                let _ = self.ask_resolved(Ask::DocumentSymbols, drawn.snapshot_arc(), drawn.buf);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
            }
        }
        if let Some(suggest) = &self.suggest {
            if now < suggest.due {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(suggest.due - now));
            } else if let Some(caret) = drawn.caret {
                let trigger = self.suggest.take().and_then(|suggest| suggest.trigger);
                let (start, prefix) = word_before(drawn.text, caret);
                let seq = self.ask_resolved(
                    Ask::Completion { at: caret, trigger },
                    drawn.snapshot_arc(),
                    drawn.buf,
                );
                self.waiting.completion = Some(Asked {
                    seq,
                    at: caret,
                    start,
                    prefix,
                });
            } else {
                self.suggest = None;
            }
        }
        let resolves = self
            .completion_options()
            .is_some_and(|options| options.resolve);
        if let Some(due) = self.resolve_due {
            if !resolves {
                self.resolve_due = None;
            } else if now < due {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(due - now));
            } else {
                self.resolve_due = None;
                let wanted = self.list.as_mut().and_then(|list| {
                    let index = list.chosen_index()?;
                    let item = list.items.get(index)?;
                    let asked = std::mem::replace(list.resolved.get_mut(index)?, true);
                    (!asked && item.documentation.is_none()).then(|| (index, item.clone()))
                });
                if let Some((index, item)) = wanted {
                    let seq = self.ask(Ask::Resolve(Box::new(item)), "");
                    self.waiting.resolve = Some((seq, index));
                }
            }
        }
    }

    /// Draws the open pop-ups; returns a suggestion clicked in the list.
    fn draw(&mut self, ctx: &Context, drawn: &Drawn<'_>) -> Option<Accept> {
        let languages = self
            .server
            .as_ref()
            .map(|server| Arc::clone(&server.languages));
        let language_of = |tag: &str| {
            let p = fence_path(tag);
            languages
                .as_ref()
                .map_or_else(|| tiny_core::grammar::builtin_shared(&p), |r| r.shared(&p))
        };
        let mut shown = self.draw_hover(ctx, drawn, &language_of);
        self.draw_signature(ctx, drawn, &language_of);
        shown |= self.list.is_some();
        let chosen = self.draw_list(ctx, drawn, &language_of);
        self.mark_shown(ctx, shown);
        chosen
    }

    /// Tells a scripted run that the server's answer is on show, a few frames after it
    /// first was: a pop-up takes its size from the frames before, and fades in.
    fn mark_shown(&mut self, ctx: &Context, shown: bool) {
        if self.probe == 0 {
            return;
        }
        let frame = ctx.cumulative_frame_nr();
        if !shown {
            self.probe_shown_at = None;
            return;
        }
        let since = *self.probe_shown_at.get_or_insert(frame);
        // Pop-ups also fade in over their first frames.
        if frame >= since + 8 {
            crate::shell::smoke::lsp_shown(ctx);
        }
    }

    #[expect(
        clippy::print_stderr,
        reason = "TINYEDITOR_TIMING logs popup bounds, active-line bounds, focused widget and caret"
    )]
    fn log_probe_geometry(&self, ctx: &Context, drawn: &Drawn<'_>) {
        if self.probe == 0 || self.rects.is_empty() {
            return;
        }
        let Some(since) = self.probe_shown_at else {
            return;
        };
        if ctx.cumulative_frame_nr() == since + 8 && std::env::var_os("TINYEDITOR_TIMING").is_some()
        {
            let focused = ctx.memory(egui::Memory::focused);
            eprintln!(
                "tinyeditor: popup geometry active_line={:?} popups={:?} focused_matches_editor={} focused={focused:?} caret={:?}",
                self.active_line,
                self.rects,
                focused == Some(drawn.widget),
                drawn.caret,
            );
        }
    }
}
