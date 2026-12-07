//! Merge conflicts in the editor: their sides tinted, and resolving the first one.

use std::time::Instant;

use eframe::egui::{self, text::LayoutJob};

use crate::editor::conflict::{self, Keep};
use crate::editor::files::Editor;
use crate::editor::highlight::CodeColors;

/// Places in `CodeColors::ansi`, which starts at red.
pub(super) const GREEN: usize = 1;

pub(super) const BLUE: usize = 3;

/// Shows the two sides of each merge conflict tinted and its marker lines dimmed.
pub(super) fn tint_conflicts(job: &mut LayoutJob, text: &str, colors: &CodeColors) {
    let blocks = conflict::blocks(text);
    if blocks.is_empty() {
        return;
    }
    let tint = |color: egui::Color32| {
        egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 45)
    };
    let (current, incoming) = (tint(colors.ansi[GREEN]), tint(colors.ansi[BLUE]));
    // Sections with one format are joined as they are appended, so one can run across a
    // conflict's edges: cut them there first.
    let mut cuts: Vec<usize> = blocks
        .iter()
        .flat_map(|block| {
            [
                block.whole.start,
                block.current.start,
                block.current.end,
                block.incoming.start,
                block.incoming.end,
                block.whole.end,
            ]
        })
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut sections = Vec::with_capacity(job.sections.len() + cuts.len());
    for section in job.sections.drain(..) {
        let (mut start, end): (usize, usize) = (
            section.byte_range.start.into(),
            section.byte_range.end.into(),
        );
        let first = start;
        for &cut in cuts.iter().filter(|&&cut| cut > first && cut < end) {
            let mut part = section.clone();
            part.byte_range = start.into()..cut.into();
            // Only a line's first section carries its leading space.
            if start != usize::from(section.byte_range.start) {
                part.leading_space = 0.0;
            }
            sections.push(part);
            start = cut;
        }
        let mut last = section.clone();
        if start != usize::from(section.byte_range.start) {
            last.leading_space = 0.0;
        }
        last.byte_range = start.into()..end.into();
        sections.push(last);
    }
    job.sections = sections;
    for section in &mut job.sections {
        let at: usize = section.byte_range.start.into();
        let Some(block) = blocks.iter().find(|block| block.whole.contains(&at)) else {
            continue;
        };
        if block.current.contains(&at) {
            section.format.background = current;
        } else if block.incoming.contains(&at) {
            section.format.background = incoming;
        } else {
            section.format.color = colors.comment;
        }
    }
}

/// Resolves the first conflict of the editor's text and moves the view to the next one.
pub(super) fn resolve_first(editor: &mut Editor, keep: Keep) {
    let Some(first) = conflict::blocks(&editor.text).into_iter().next() else {
        return;
    };
    let at = conflict::line_of(&editor.text, &first);
    editor.text = conflict::resolve(&editor.text, &first, keep);
    editor.changed(Instant::now());
    editor.scroll_to_line = Some(
        conflict::blocks(&editor.text)
            .first()
            .map_or(at, |next| conflict::line_of(&editor.text, next)),
    );
}
