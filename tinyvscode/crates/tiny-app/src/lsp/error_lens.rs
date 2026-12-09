//! Native Capped Inline Error Lens (`error_lens = true`, `error_lens_max_problems = 25`).
//! Renders the highest-severity diagnostic per line inline after the line's last glyph,
//! strictly capped at `max_problems` so large diagnostic bursts cause zero UI lag.

use eframe::egui::text::CCursor;
use eframe::egui::{Align2, FontId, Pos2, TextStyle, Ui};
use tiny_core::lsp::{Diagnostic, Severity};

use super::Drawn;
use super::waves::severity_color;
use tiny_ui::design;

const MAX_INLINE_CHARS: usize = 96;

const fn severity_rank(sev: Severity) -> u8 {
    match sev {
        Severity::Error => 0,
        Severity::Warning => 1,
        Severity::Information => 2,
        Severity::Hint => 3,
    }
}

/// Selects at most `max_problems` unique 1-based line diagnostics, keeping the highest
/// severity per line (`Error` > `Warning` > `Information` > `Hint`).
pub fn select_inline_diagnostics(
    diagnostics: &[Diagnostic],
    max_problems: usize,
) -> Vec<(u32, Severity, String)> {
    if diagnostics.is_empty() || max_problems == 0 {
        return Vec::new();
    }
    let mut by_line: std::collections::BTreeMap<u32, (Severity, &str)> =
        std::collections::BTreeMap::new();
    for diag in diagnostics {
        if diag.line == 0 {
            continue;
        }
        let first_line = diag.message.lines().next().unwrap_or("").trim();
        if first_line.is_empty() {
            continue;
        }
        match by_line.get(&diag.line) {
            Some(&(existing_sev, _))
                if severity_rank(existing_sev) <= severity_rank(diag.severity) => {}
            _ => {
                by_line.insert(diag.line, (diag.severity, first_line));
            }
        }
    }
    // Prioritize higher severities first when capping to `max_problems`, then sort by line.
    let mut entries: Vec<(u32, Severity, String)> = by_line
        .into_iter()
        .map(|(line, (sev, msg))| {
            let summary = if msg.chars().count() > MAX_INLINE_CHARS {
                let head: String = msg.chars().take(MAX_INLINE_CHARS - 1).collect();
                format!("{head}…")
            } else {
                msg.to_owned()
            };
            (line, sev, summary)
        })
        .collect();
    if entries.len() > max_problems {
        entries.sort_by_key(|&(line, sev, _)| (severity_rank(sev), line));
        entries.truncate(max_problems);
        entries.sort_by_key(|&(line, _, _)| line);
    }
    entries
}

fn build_error_lens_entries(
    text: &str,
    diagnostics: &[Diagnostic],
    max_problems: usize,
) -> Vec<(usize, Severity, String)> {
    let selected = select_inline_diagnostics(diagnostics, max_problems);
    if selected.is_empty() {
        return Vec::new();
    }
    let mut line_end_chars: Vec<usize> = Vec::new();
    let mut chars = 0usize;
    for ch in text.chars() {
        if ch == '\n' {
            line_end_chars.push(chars);
        }
        chars += 1;
    }
    line_end_chars.push(chars);
    selected
        .into_iter()
        .filter_map(|(line, sev, summary)| {
            let end_char = *line_end_chars.get(line.saturating_sub(1) as usize)?;
            Some((end_char, sev, format!("● {summary}")))
        })
        .collect()
}

impl super::State {
    pub(crate) fn paint_error_lens_cached(
        &mut self,
        ui: &Ui,
        drawn: &Drawn<'_>,
        max_problems: usize,
    ) {
        if self.diagnostics.is_empty() || max_problems == 0 {
            return;
        }
        let fresh = matches!(
            &self.error_lens,
            Some((h, g, cap, _))
                if *h == drawn.text_hash && *g == self.generation && *cap == max_problems
        );
        if !fresh {
            let entries = build_error_lens_entries(drawn.text, &self.diagnostics, max_problems);
            self.error_lens = Some((drawn.text_hash, self.generation, max_problems, entries));
        }
        let Some((.., entries)) = &self.error_lens else {
            return;
        };
        let win_end = drawn.char_offset.saturating_add(drawn.window_chars);
        let clip = ui.clip_rect();
        let font =
            FontId::monospace((TextStyle::Monospace.resolve(ui.style()).size - 1.0).max(9.0));
        let painter = ui.painter();
        for (end_char, sev, label) in entries {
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
            let x = drawn.origin.x + row.pos.x + row.size.x + 2.5 * f32::from(design::PAD);
            if x >= clip.max.x {
                continue;
            }
            let color = severity_color(ui, *sev).gamma_multiply(0.82);
            painter.text(
                Pos2::new(x, y),
                Align2::LEFT_CENTER,
                label,
                font.clone(),
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_lens_picks_highest_severity_per_line_and_enforces_max_problems_cap() {
        let mut diags = Vec::new();
        diags.push(Diagnostic {
            line: 2,
            column: 1,
            end_line: 2,
            end_column: 5,
            severity: Severity::Warning,
            message: "unused variable `x`".into(),
        });
        diags.push(Diagnostic {
            line: 2,
            column: 1,
            end_line: 2,
            end_column: 5,
            severity: Severity::Error,
            message: "cannot find value `y`\nhelp: did you mean `x`?".into(),
        });
        for line in 10..40 {
            diags.push(Diagnostic {
                line,
                column: 1,
                end_line: line,
                end_column: 3,
                severity: Severity::Hint,
                message: format!("hint on {line}"),
            });
        }
        let picked = select_inline_diagnostics(&diags, 5);
        assert_eq!(picked.len(), 5);
        assert_eq!(
            picked[0],
            (2, Severity::Error, "cannot find value `y`".to_owned())
        );
    }
}
