//! Problems: their characters, the wavy lines under them, and their messages.

use std::ops::Range;

use eframe::egui::text::CCursor;
use eframe::egui::{Color32, Galley, Pos2, Shape, Stroke, Ui};
use tiny_core::lsp::{Diagnostic, Position, Severity};

use super::{Drawn, State};
use tiny_ui::design;

/// A problem as characters of the text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Problem {
    pub(crate) chars: Range<usize>,
    pub(crate) severity: Severity,
    /// Its place in the list the server sent.
    pub(crate) index: usize,
}

/// Each problem's characters; an empty range covers one character, so it can be seen.
/// Problems past the end of the text are left out.
pub(crate) fn problem_ranges(text: &str, diagnostics: &[Diagnostic]) -> Vec<Problem> {
    // Where each line starts, in characters and bytes, made once.
    let mut starts = vec![(0usize, 0usize)];
    let mut chars = 0usize;
    for (byte, c) in text.char_indices() {
        chars += 1;
        if c == '\n' {
            starts.push((chars, byte + 1));
        }
    }
    let total = chars;
    let place = |line: u32, column: u32| -> Option<usize> {
        let (line_chars, line_byte) = *starts.get(line.checked_sub(1)? as usize)?;
        let rest = &text[line_byte..];
        let line_text = rest.split('\n').next().unwrap_or_default();
        let column = Position {
            line: 0,
            character: column.saturating_sub(1),
        };
        Some(line_chars + tiny_core::lsp::char_index_of(line_text, column))
    };
    diagnostics
        .iter()
        .enumerate()
        .filter_map(|(index, diagnostic)| {
            let start = place(diagnostic.line, diagnostic.column)?;
            let end = place(diagnostic.end_line, diagnostic.end_column)
                .unwrap_or(total)
                .max(start);
            let chars = if end > start {
                start..end
            } else if start < total {
                start..start + 1
            } else {
                start.saturating_sub(1)..start
            };
            (!chars.is_empty()).then_some(Problem {
                chars,
                severity: diagnostic.severity,
                index,
            })
        })
        .collect()
}

/// A piece of a problem's underline on one row of the layout, in layout coordinates.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Wave {
    pub(crate) y: f32,
    pub(crate) x: Range<f32>,
    pub(crate) severity: Severity,
}

/// The underlines of the problems overlapping `[char_offset .. char_offset + window_chars)`,
/// row by row, sorted from the top.
pub(crate) fn waves_of(
    galley: &Galley,
    problems: &[Problem],
    char_offset: usize,
    window_chars: usize,
) -> Vec<Wave> {
    let win_end = char_offset.saturating_add(window_chars);
    let mut waves = Vec::new();
    for problem in problems {
        if problem.chars.end <= char_offset || problem.chars.start >= win_end {
            continue;
        }
        let local_start = problem.chars.start.saturating_sub(char_offset);
        let local_end = problem.chars.end.min(win_end).saturating_sub(char_offset);
        let first = galley.layout_from_cursor(CCursor::new(local_start));
        let last = galley.layout_from_cursor(CCursor::new(local_end));
        for index in first.row..=last.row {
            let Some(row) = galley.rows.get(index) else {
                break;
            };
            let left = if index == first.row {
                row.x_offset(first.column)
            } else {
                0.0
            };
            let right = if index == last.row {
                row.x_offset(last.column)
            } else {
                row.size.x
            };
            if right > left {
                waves.push(Wave {
                    y: row.max_y(),
                    x: row.pos.x + left..row.pos.x + right,
                    severity: problem.severity,
                });
            }
        }
    }
    waves.sort_by(|a, b| a.y.total_cmp(&b.y));
    waves
}

/// The theme's color of a severity, as the Problems view shows it.
pub(crate) fn severity_color(ui: &Ui, severity: Severity) -> Color32 {
    match severity {
        Severity::Error => ui.visuals().error_fg_color,
        Severity::Warning => ui.visuals().warn_fg_color,
        Severity::Information | Severity::Hint => ui.visuals().hyperlink_color,
    }
}

pub(crate) fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "info",
        Severity::Hint => "hint",
    }
}

/// Draws a wavy line (errors, warnings) or a dotted one (information, hints) under `x`.
pub(crate) fn paint_wave(ui: &Ui, x: Range<f32>, y: f32, color: Color32, dotted: bool) {
    let painter = ui.painter();
    if dotted {
        let line = [Pos2::new(x.start, y), Pos2::new(x.end, y)];
        painter.extend(Shape::dotted_line(
            &line,
            color,
            design::WAVE_STEP * 2.0,
            design::WAVE_HEIGHT / 2.0,
        ));
        return;
    }
    let mut points = Vec::new();
    let mut at = x.start;
    let mut up = false;
    while at < x.end {
        points.push(Pos2::new(at, if up { y - design::WAVE_HEIGHT } else { y }));
        at += design::WAVE_STEP;
        up = !up;
    }
    points.push(Pos2::new(
        x.end,
        if up { y - design::WAVE_HEIGHT } else { y },
    ));
    painter.add(Shape::line(points, Stroke::new(1.0, color)));
}

impl State {
    /// The problems as characters, made again when the text or the problems changed.
    pub(crate) fn problems(&mut self, text: &str, text_hash: u64) -> &[Problem] {
        let fresh = matches!(&self.problems, Some((hash, generation, _))
            if *hash == text_hash && *generation == self.generation);
        if !fresh {
            let mapped = problem_ranges(text, &self.diagnostics);
            self.problems = Some((text_hash, self.generation, mapped));
        }
        self.problems
            .as_ref()
            .map_or(&[], |(.., problems)| problems)
    }

    /// The messages of the problems that overlap `word`.
    pub(crate) fn problems_at(&self, word: &Range<usize>) -> Vec<(Severity, String)> {
        let Some((.., problems)) = &self.problems else {
            return Vec::new();
        };
        problems
            .iter()
            .filter(|problem| problem.chars.start < word.end && word.start < problem.chars.end)
            .filter_map(|problem| {
                let diagnostic = self.diagnostics.get(problem.index)?;
                Some((diagnostic.severity, diagnostic.message.clone()))
            })
            // A server may report one problem twice (rust-analyzer's own and rustc's).
            .fold(Vec::new(), |mut seen, problem| {
                if !seen.contains(&problem) {
                    seen.push(problem);
                }
                seen
            })
    }

    /// Underlines the problems on the rows in view.
    pub(crate) fn paint_waves(&mut self, ui: &Ui, drawn: &Drawn<'_>) {
        let fresh = matches!(
            &self.waves,
            Some((layout, generation, offset, _))
                if *layout == drawn.layout && *generation == self.generation && *offset == drawn.char_offset
        );
        if !fresh {
            let problems = self
                .problems
                .as_ref()
                .map_or(&[][..], |(.., problems)| problems);
            let waves = waves_of(
                drawn.galley,
                problems,
                drawn.char_offset,
                drawn.window_chars,
            );
            self.waves = Some((drawn.layout, self.generation, drawn.char_offset, waves));
        }
        let Some((.., waves)) = &self.waves else {
            return;
        };
        let clip = ui.clip_rect();
        let first = waves.partition_point(|wave| drawn.origin.y + wave.y < clip.min.y);
        for wave in &waves[first..] {
            let y = drawn.origin.y + wave.y;
            if y - design::ROW > clip.max.y {
                break;
            }
            let x = drawn.origin.x + wave.x.start..drawn.origin.x + wave.x.end;
            let dotted = matches!(wave.severity, Severity::Information | Severity::Hint);
            paint_wave(
                ui,
                x,
                y - design::MARK / 2.0,
                severity_color(ui, wave.severity),
                dotted,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_map_problem_ranges_to_characters_on_lines_with_emoji() {
        // `😀` is one character and two UTF-16 units: the protocol's column 9 is char 8.
        let text = "ok\nlet 😀 = \"a\";\n";
        let problem = |line, column, end_line, end_column, severity| Diagnostic {
            line,
            column,
            end_line,
            end_column,
            severity,
            message: "m".into(),
        };
        let diagnostics = [
            // `"a"`: columns 10..13 in UTF-16 (1-based), characters 9..12 of line 2.
            problem(2, 10, 2, 13, Severity::Error),
            // An empty range still covers a character.
            problem(1, 1, 1, 1, Severity::Hint),
            // Past the end of the text: left out.
            problem(9, 1, 9, 2, Severity::Warning),
            // Across a line break.
            problem(1, 2, 2, 4, Severity::Warning),
        ];
        let mapped = problem_ranges(text, &diagnostics);
        let line_two = 3;
        let chars = |range: &Range<usize>| -> String {
            text.chars().skip(range.start).take(range.len()).collect()
        };
        assert_eq!(mapped[0].chars, line_two + 8..line_two + 11);
        assert_eq!(chars(&mapped[0].chars), "\"a\"");
        assert_eq!(
            (mapped[1].chars.clone(), mapped[1].severity),
            (0..1, Severity::Hint)
        );
        assert_eq!(mapped.len(), 3);
        assert_eq!(chars(&mapped[2].chars), "k\nlet");
        assert_eq!(mapped[2].index, 3);
    }
}
