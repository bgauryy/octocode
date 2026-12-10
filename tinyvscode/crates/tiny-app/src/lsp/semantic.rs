//! Revision-scoped semantic colors. Missing, late or malformed replies leave lexical colors intact.
use super::Drawn;
use crate::editor::highlight::CodeColors;
use eframe::egui::{Ui, text::LayoutJob};
use tiny_core::lsp::SemanticToken;
use tiny_core::lsp_offer::message::{Ask, Request};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    text: u64,
    lines: (u32, u32),
    refresh: u64,
}

#[derive(Default)]
pub(crate) struct SemanticState {
    refresh: u64,
    serial: u64,
    waiting: Option<(u64, Key)>,
    fetched: Option<(Key, Vec<SemanticToken>)>,
    due: Option<(Key, f64)>,
}

impl SemanticState {
    pub(crate) fn clear(&mut self) {
        *self = Self {
            serial: self.serial.wrapping_add(1),
            ..Self::default()
        };
    }
    pub(crate) fn refresh(&mut self) {
        self.refresh = self.refresh.wrapping_add(1);
        self.waiting = None;
    }
    pub(crate) fn stamp(&self, text: u64) -> u64 {
        self.fetched
            .as_ref()
            .filter(|(key, _)| key.text == text)
            .map_or(0, |_| self.serial)
    }
    pub(crate) fn tokens(&self, text: u64) -> &[SemanticToken] {
        self.fetched
            .as_ref()
            .filter(|(key, _)| key.text == text)
            .map_or(&[], |(_, tokens)| tokens)
    }
    pub(crate) fn answer(&mut self, seq: u64, tokens: Vec<SemanticToken>) {
        if let Some((_, key)) = self.waiting.take_if(|(id, _)| *id == seq) {
            self.fetched = Some((key, tokens));
            self.serial = self.serial.wrapping_add(1).max(1);
        }
    }
    pub(crate) fn after(
        &mut self,
        ui: &Ui,
        drawn: &Drawn<'_>,
        seq: &mut u64,
        outbox: &mut Vec<Request>,
    ) {
        let lines = super::inlay_hints::viewport_bucket(ui, drawn);
        let key = Key {
            text: drawn.text_hash,
            lines,
            refresh: self.refresh,
        };
        if self.fetched.as_ref().is_some_and(|(k, _)| *k == key)
            || self.waiting.is_some_and(|(_, k)| k == key)
        {
            return;
        }
        // Invalidate older requests immediately, including while the debounce timer runs.
        self.waiting = None;
        let now = ui.input(|i| i.time);
        let due = match self.due {
            Some((k, at)) if k == key => at,
            _ => now + 0.15,
        };
        self.due = Some((key, due));
        if now < due {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(due - now));
            return;
        }
        *seq += 1;
        self.waiting = Some((*seq, key));
        self.due = None;
        outbox.push(Request {
            seq: *seq,
            text: drawn.snapshot_arc(),
            resolved: None,
            ask: Ask::Semantic {
                start_line: lines.0,
                end_line: lines.1,
            },
        });
    }
}

fn byte_at_utf16(line: &str, wanted: u32) -> Option<usize> {
    let mut units = 0u32;
    for (byte, c) in line.char_indices() {
        if units == wanted {
            return Some(byte);
        }
        units += u32::try_from(c.len_utf16()).ok()?;
        if units > wanted {
            return None;
        }
    }
    (units == wanted).then_some(line.len())
}

/// Overlay only valid spans, preserving folded sections, text, backgrounds and geometry.
pub(crate) fn overlay(
    job: &mut LayoutJob,
    tokens: &[SemanticToken],
    first_line: usize,
    colors: &CodeColors,
) {
    if tokens.is_empty() {
        return;
    }
    let starts: Vec<usize> = std::iter::once(0)
        .chain(job.text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut spans = Vec::new();
    let from = tokens
        .partition_point(|token| usize::try_from(token.line).is_ok_and(|line| line < first_line));
    for token in tokens[from..].iter().take_while(|token| {
        usize::try_from(token.line).is_ok_and(|line| line < first_line.saturating_add(starts.len()))
    }) {
        let Some(line) = usize::try_from(token.line)
            .ok()
            .and_then(|l| l.checked_sub(first_line))
        else {
            continue;
        };
        let Some(&start) = starts.get(line) else {
            continue;
        };
        let end = starts.get(line + 1).copied().unwrap_or(job.text.len());
        let text = job.text[start..end].trim_end_matches(['\r', '\n']);
        let Some(a) = byte_at_utf16(text, token.start) else {
            continue;
        };
        let Some(b) = token
            .start
            .checked_add(token.length)
            .and_then(|end| byte_at_utf16(text, end))
        else {
            continue;
        };
        let color = match token.kind.as_ref() {
            "type" | "class" | "struct" | "enum" | "interface" | "typeParameter" => colors.ansi[5],
            "function" | "method" | "macro" => colors.ansi[3],
            "keyword" | "modifier" => colors.keyword,
            "string" | "regexp" => colors.string,
            "number" | "enumMember" => colors.number,
            "comment" => colors.comment,
            "parameter" | "property" | "variable" | "namespace" => colors.plain,
            _ => continue,
        };
        spans.push((start + a..start + b, color));
    }
    let mut output = Vec::with_capacity(job.sections.len() + spans.len());
    let mut index = 0;
    for section in &job.sections {
        let mut at = usize::from(section.byte_range.start);
        while index < spans.len() && spans[index].0.end <= at {
            index += 1;
        }
        let mut next = index;
        while next < spans.len() && spans[next].0.start < usize::from(section.byte_range.end) {
            let (range, color) = &spans[next];
            let from = range.start.max(at);
            let to = range.end.min(usize::from(section.byte_range.end));
            if at < from {
                let mut part = section.clone();
                part.byte_range = at.into()..from.into();
                output.push(part);
            }
            if from < to {
                let mut part = section.clone();
                part.byte_range = from.into()..to.into();
                if !crate::editor::view::fold::is_hidden(&part.format) {
                    part.format.color = *color;
                }
                output.push(part);
            }
            at = to;
            next += 1;
        }
        if at < usize::from(section.byte_range.end) {
            let mut part = section.clone();
            part.byte_range = at.into()..section.byte_range.end;
            output.push(part);
        }
    }
    job.sections = output;
}

#[cfg(test)]
mod tests;
