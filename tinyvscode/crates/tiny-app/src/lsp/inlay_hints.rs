//! Viewport-bounded, zero-reflow LSP Inlay Hints (`inlay_hints = true`).
//!
//! Queries `textDocument/inlayHint` only for the bucketed visible line window (`32`-line steps)
//! after typing or scrolling rests (`200 ms`), never mutates `LayoutJob` character indices, and
//! renders crisp pixel-aligned [`tiny_ui::design::tag`] pills at the end of clean lines.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eframe::egui::text::CCursor;
use eframe::egui::{TextStyle, Ui};
use tiny_core::lsp::{Diagnostic, InlayHintItem, InlayHintKind};
use tiny_core::lsp_offer::message::{Ask, IntoSharedStr, Request};

use crate::editor::prefs::EditorPrefs;
use tiny_ui::design;
use tiny_ui::theme::mix;

use super::Drawn;

const BUCKET_LINES: u32 = 32;
const MARGIN_LINES: u32 = 24;
const REST_SECS: f64 = 0.20;
const MAX_HINTS_PER_LINE: usize = 3;
const MAX_PILL_CHARS: usize = 72;
const MIN_PILL_ROOM: f32 = 56.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InlayKey {
    text_hash: u64,
    refresh: u64,
    start_line: u32,
    end_line: u32,
}

type RenderedCache = (InlayKey, u64, bool, Vec<(usize, String)>);

#[derive(Default)]
pub(crate) struct InlayState {
    refresh: u64,
    refresh_immediate: bool,
    due: Option<(InlayKey, f64)>,
    waiting: Option<(u64, InlayKey)>,
    fetched: Option<(InlayKey, Vec<InlayHintItem>)>,
    rendered: Option<RenderedCache>,
}

impl InlayState {
    pub(crate) fn clear(&mut self) {
        self.refresh_immediate = false;
        self.due = None;
        self.waiting = None;
        self.fetched = None;
        self.rendered = None;
    }

    pub(crate) fn bump_refresh(&mut self) {
        self.refresh = self.refresh.wrapping_add(1);
        self.refresh_immediate = true;
        self.due = None;
        self.waiting = None;
    }

    pub(crate) fn on_answer(&mut self, seq: u64, items: Vec<InlayHintItem>) {
        let Some((_, key)) = self.waiting.take_if(|(asked, _)| *asked == seq) else {
            return;
        };
        self.fetched = Some((key, items));
        self.rendered = None;
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "borrows split State fields directly without cloning editor snapshots"
    )]
    pub(crate) fn after(
        &mut self,
        ui: &Ui,
        drawn: &Drawn<'_>,
        prefs: &EditorPrefs,
        supports_inlay: bool,
        now: f64,
        seq: &mut u64,
        outbox: &mut Vec<Request>,
        (diagnostics, diag_gen): (&[Diagnostic], u64),
    ) {
        if !prefs.inlay_hints || !supports_inlay {
            self.due = None;
            self.waiting = None;
            return;
        }
        let (start_line, end_line) = viewport_bucket(ui, drawn);
        let wanted = InlayKey {
            text_hash: drawn.text_hash,
            refresh: self.refresh,
            start_line,
            end_line,
        };
        let have_exact = self.fetched.as_ref().is_some_and(|(k, _)| *k == wanted);
        let asking_exact = self.waiting.as_ref().is_some_and(|(_, k)| *k == wanted);
        if !have_exact && !asking_exact {
            let due_at = match self.due {
                Some((k, at)) if k == wanted => at,
                _ => {
                    let immediate =
                        self.fetched.is_none() || std::mem::take(&mut self.refresh_immediate);
                    let at = if immediate { now } else { now + REST_SECS };
                    self.due = Some((wanted, at));
                    at
                }
            };
            if now >= due_at {
                self.due = None;
                *seq += 1;
                outbox.push(Request {
                    seq: *seq,
                    text: drawn.snapshot_arc().into_shared_str(),
                    resolved: None,
                    ask: Ask::InlayHints {
                        start_line,
                        end_line,
                    },
                });
                self.waiting = Some((*seq, wanted));
            } else {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs_f64(due_at - now));
            }
        }
        self.paint_cached(ui, drawn, prefs, diagnostics, diag_gen);
    }

    fn paint_cached(
        &mut self,
        ui: &Ui,
        drawn: &Drawn<'_>,
        prefs: &EditorPrefs,
        diagnostics: &[Diagnostic],
        diag_gen: u64,
    ) {
        let Some((key, items)) = &self.fetched else {
            return;
        };
        if key.text_hash != drawn.text_hash || items.is_empty() {
            return;
        }
        let suppress_diag = prefs.error_lens && !diagnostics.is_empty();
        let fresh = matches!(
            &self.rendered,
            Some((rk, rg, sup, _))
                if *rk == *key && *rg == diag_gen && *sup == suppress_diag
        );
        if !fresh {
            let diag_lines: BTreeSet<u32> = if suppress_diag {
                super::error_lens::select_inline_diagnostics(
                    diagnostics,
                    prefs.error_lens_max_problems,
                )
                .into_iter()
                .map(|(line, _, _)| line)
                .collect()
            } else {
                BTreeSet::new()
            };
            let entries = build_inlay_entries(drawn.text, items, &diag_lines);
            self.rendered = Some((*key, diag_gen, suppress_diag, entries));
        }
        let Some((.., entries)) = &self.rendered else {
            return;
        };
        if entries.is_empty() {
            return;
        }
        let win_end = drawn.char_offset.saturating_add(drawn.window_chars);
        let clip = ui.clip_rect();
        let ink = ui.visuals().weak_text_color();
        let fill = mix(ui.visuals().extreme_bg_color, ink, 0.11);
        for (end_char, pill) in entries {
            if *end_char < drawn.char_offset || *end_char > win_end {
                continue;
            }
            let cur = drawn
                .galley
                .layout_from_cursor(CCursor::new(end_char - drawn.char_offset));
            let Some(row) = drawn.galley.rows.get(cur.row) else {
                continue;
            };
            let y = drawn.origin.y + row.rect().center().y;
            if y < clip.min.y || y > clip.max.y {
                continue;
            }
            let x = drawn.origin.x + row.pos.x + row.size.x + 2.0 * f32::from(design::PAD);
            let max_w = clip.max.x - x - f32::from(design::PAD);
            if max_w < MIN_PILL_ROOM {
                continue;
            }
            let _ = design::tag(ui, x, y, pill, (fill, ink), max_w);
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "viewport coordinates and row height are finite positive pixel counts"
)]
pub(super) fn viewport_bucket(ui: &Ui, drawn: &Drawn<'_>) -> (u32, u32) {
    let font = TextStyle::Monospace.resolve(ui.style());
    let row_h = design::code_row(ui, &font).height.max(1.0);
    let base_line = if drawn.char_offset == 0 {
        0
    } else {
        drawn.buf.map_or(0, |b| b.char_to_line(drawn.char_offset))
    };
    let rel_top = ((drawn.viewport.min.y - drawn.origin.y).max(0.0) / row_h) as u32;
    let vis_rows = (drawn.viewport.height().max(400.0) / row_h) as u32 + 8;
    let top = base_line.saturating_add(rel_top);
    let start = (top.saturating_sub(MARGIN_LINES) / BUCKET_LINES) * BUCKET_LINES;
    let end = ((top.saturating_add(vis_rows).saturating_add(MARGIN_LINES)) / BUCKET_LINES + 1)
        * BUCKET_LINES;
    (start, end)
}

/// Formats `InlayHintItem`s per line with surrounding identifier context and resolves each
/// annotated line's end character offset in a single pass.
pub(crate) fn build_inlay_entries(
    text: &str,
    hints: &[InlayHintItem],
    skip_1based_lines: &BTreeSet<u32>,
) -> Vec<(usize, String)> {
    let mut by_line: BTreeMap<u32, Vec<&InlayHintItem>> = BTreeMap::new();
    for hint in hints {
        let line1 = hint.position.line.saturating_add(1);
        if skip_1based_lines.contains(&line1) {
            continue;
        }
        let list = by_line.entry(hint.position.line).or_default();
        if list.len() < MAX_HINTS_PER_LINE {
            list.push(hint);
        }
    }
    if by_line.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(by_line.len());
    let mut char_cursor = 0usize;
    for (idx, raw_line) in text.split_inclusive('\n').enumerate() {
        let clean = raw_line
            .strip_suffix('\n')
            .unwrap_or(raw_line)
            .strip_suffix('\r')
            .unwrap_or(raw_line.strip_suffix('\n').unwrap_or(raw_line));
        let clean_chars = clean.chars().count();
        let line_u32 = u32::try_from(idx).unwrap_or(u32::MAX);
        if let Some(line_hints) = by_line.get(&line_u32) {
            let formatted = format_line_hints(clean, line_hints);
            if !formatted.is_empty() {
                out.push((char_cursor + clean_chars, formatted));
            }
        }
        char_cursor += raw_line.chars().count();
    }
    out
}

fn format_line_hints(line: &str, hints: &[&InlayHintItem]) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(hints.len());
    for h in hints {
        let piece = format_single_hint(line, h);
        if !piece.is_empty() && !parts.contains(&piece) {
            parts.push(piece);
        }
    }
    let joined = parts.join(" · ");
    if joined.chars().count() > MAX_PILL_CHARS {
        let head: String = joined.chars().take(MAX_PILL_CHARS - 1).collect();
        format!("{head}…")
    } else {
        joined
    }
}

fn format_single_hint(line: &str, hint: &InlayHintItem) -> String {
    let char_col = utf16_to_char_col(line, hint.position.character as usize);
    let label = hint.label.trim();
    match hint.kind {
        InlayHintKind::Type if label.starts_with(':') => {
            let ident = ident_before(line, char_col);
            if ident.is_empty() {
                label.to_owned()
            } else {
                format!("{ident}{label}")
            }
        }
        InlayHintKind::Parameter => {
            let arg = arg_preview_at(line, char_col);
            let stem = label.trim_end_matches(':').trim();
            if stem.is_empty() {
                String::new()
            } else if arg.is_empty() || arg == stem {
                format!("{stem}:")
            } else {
                format!("{stem}: {arg}")
            }
        }
        _ => label.to_owned(),
    }
}

fn utf16_to_char_col(line: &str, utf16_col: usize) -> usize {
    let mut units = 0usize;
    let mut chars = 0usize;
    for ch in line.chars() {
        if units + ch.len_utf16() > utf16_col {
            break;
        }
        units += ch.len_utf16();
        chars += 1;
    }
    chars
}

fn ident_before(line: &str, char_col: usize) -> String {
    let prefix: Vec<char> = line.chars().take(char_col).collect();
    let mut end = prefix.len();
    while end > 0 && prefix[end - 1].is_whitespace() {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && (prefix[start - 1].is_alphanumeric() || prefix[start - 1] == '_') {
        start -= 1;
    }
    prefix[start..end].iter().collect()
}

fn arg_preview_at(line: &str, char_col: usize) -> String {
    let tail: String = line
        .chars()
        .skip(char_col)
        .take_while(|&c| !matches!(c, ',' | ')' | ';' | '{' | '}'))
        .collect();
    let trimmed = tail.trim();
    if trimmed.chars().count() > 14 {
        let head: String = trimmed.chars().take(13).collect();
        format!("{head}…")
    } else {
        trimmed.to_owned()
    }
}

impl super::State {
    pub(super) fn step_inlays(
        &mut self,
        ui: &Ui,
        drawn: &Drawn<'_>,
        prefs: &EditorPrefs,
        now: f64,
    ) {
        let supports = self
            .server
            .as_ref()
            .is_some_and(|s| s.capabilities.inlay_hint);
        self.inlays.after(
            ui,
            drawn,
            prefs,
            supports,
            now,
            &mut self.seq,
            &mut self.outbox,
            (&self.diagnostics, self.generation),
        );
    }
}

#[cfg(test)]
mod tests;
