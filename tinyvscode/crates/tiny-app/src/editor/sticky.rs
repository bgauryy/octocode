//! Native Sticky Scroll (`sticky_scroll = true`): pins up to 3 enclosing scope headers
//! (`fn`, `impl`, `struct`, `class`, `def`, Markdown `#`, etc.) at the top of the editor
//! viewport while scrolling, with zero AST server overhead and click-to-jump.

use std::sync::Arc;

use eframe::egui::text::LayoutJob;
use eframe::egui::{self, FontId, Pos2, Rect, Sense, Stroke, Ui};

use crate::editor::files::Editor;
use crate::editor::highlight::{self, CodeColors, State};
use crate::look::design;

pub const MAX_STICKY_LINES: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StickyHeader {
    /// 1-based line number of the scope header.
    pub line: usize,
    /// Trimmed-right source line text.
    pub text: String,
}

#[derive(Clone)]
struct ScopeEntry {
    line: usize,
    text: String,
    kind: ScopeKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    Brace { depth_before: usize },
    Indent { columns: usize },
    Markdown { level: usize },
}

fn leading_columns(line: &str) -> usize {
    line.bytes()
        .take_while(|b| matches!(b, b' ' | b'\t'))
        .map(|b| {
            if b == b'\t' {
                usize::from(crate::editor::indent::TAB_COLUMNS)
            } else {
                1
            }
        })
        .sum()
}

fn markdown_level(trimmed: &str) -> Option<usize> {
    let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
    (1..=6)
        .contains(&hashes)
        .then(|| trimmed.as_bytes().get(hashes) == Some(&b' '))?
        .then_some(hashes)
}

fn is_indent_header(trimmed: &str) -> bool {
    trimmed.ends_with(':')
        && (trimmed.starts_with("def ")
            || trimmed.starts_with("async def ")
            || trimmed.starts_with("class ")
            || trimmed.starts_with("if ")
            || trimmed.starts_with("for ")
            || trimmed.starts_with("while "))
}

/// Counts net `{` and `}` on one line outside simple string literals and `//` comments.
fn brace_deltas(line: &str) -> (usize, usize) {
    let bytes = line.as_bytes();
    let mut opens = 0usize;
    let mut closes = 0usize;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            break;
        }
        if matches!(b, b'"' | b'`') {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'{' {
            opens += 1;
        } else if b == b'}' {
            if opens > 0 {
                opens -= 1;
            } else {
                closes += 1;
            }
        }
        i += 1;
    }
    (closes, opens)
}

/// Computes up to [`MAX_STICKY_LINES`] enclosing scope headers above `first_visible_line` (1-based).
pub fn sticky_scopes(
    text: &str,
    first_visible_line: usize,
    is_markdown: bool,
) -> Vec<StickyHeader> {
    if first_visible_line <= 1 {
        return Vec::new();
    }
    let mut stack: Vec<ScopeEntry> = Vec::new();
    let mut brace_depth = 0usize;
    let mut pending_header: Option<(usize, String)> = None;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        if line_no >= first_visible_line {
            break;
        }
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if is_markdown {
            if let Some(level) = markdown_level(trimmed) {
                while stack.last().is_some_and(
                    |top| matches!(top.kind, ScopeKind::Markdown { level: prev } if prev >= level),
                ) {
                    stack.pop();
                }
                stack.push(ScopeEntry {
                    line: line_no,
                    text: line.to_owned(),
                    kind: ScopeKind::Markdown { level },
                });
            }
            continue;
        }

        let indent = leading_columns(line);
        if !trimmed.starts_with('#') && !trimmed.starts_with("//") {
            while stack.last().is_some_and(
                |top| matches!(top.kind, ScopeKind::Indent { columns } if indent <= columns),
            ) {
                stack.pop();
            }
        }

        let (closes, opens) = brace_deltas(line);
        brace_depth = brace_depth.saturating_sub(closes);
        while stack.last().is_some_and(
            |top| matches!(top.kind, ScopeKind::Brace { depth_before } if brace_depth <= depth_before),
        ) {
            stack.pop();
        }

        if opens > 0 {
            let depth_before = brace_depth;
            brace_depth += opens;
            let (hdr_line, hdr_text) = if trimmed == "{"
                && let Some(prev) = pending_header.take()
            {
                prev
            } else {
                pending_header = None;
                (line_no, line.to_owned())
            };
            stack.push(ScopeEntry {
                line: hdr_line,
                text: hdr_text,
                kind: ScopeKind::Brace { depth_before },
            });
        } else if is_indent_header(trimmed) {
            pending_header = None;
            stack.push(ScopeEntry {
                line: line_no,
                text: line.to_owned(),
                kind: ScopeKind::Indent { columns: indent },
            });
        } else if !trimmed.starts_with("//") && !trimmed.ends_with(';') {
            pending_header = Some((line_no, line.to_owned()));
        } else {
            pending_header = None;
        }
    }

    stack.truncate(MAX_STICKY_LINES);
    stack
        .into_iter()
        .map(|entry| StickyHeader {
            line: entry.line,
            text: entry.text,
        })
        .collect()
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped non-negative scroll offset divided by row height fits well inside usize"
)]
fn scroll_y_to_first_line(scroll_y: f32, row_height: f32) -> usize {
    (scroll_y.max(0.0) / row_height.max(1.0)).floor() as usize + 1
}

/// Draws the pinned Sticky Scroll bar right above the editor scroll area when scrolled inside a scope.
pub fn show_sticky_bar(
    ui: &mut Ui,
    editor: &mut Editor,
    font: &FontId,
    colors: &CodeColors,
    gutter: f32,
    row_height: f32,
) {
    let first_visible = scroll_y_to_first_line(editor.view.last_scroll_y, row_height);
    let is_md = editor
        .path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
    // The scan runs from the top of the file: once per edit or scroll, not every frame.
    let key = (editor.revision, first_visible);
    let headers = match &editor.view.sticky {
        Some((known, headers)) if *known == key => Arc::clone(headers),
        _ => {
            let headers = Arc::new(sticky_scopes(&editor.text, first_visible, is_md));
            editor.view.sticky = Some((key, Arc::clone(&headers)));
            headers
        }
    };
    if headers.is_empty() {
        return;
    }
    let count_f32 = f32::from(u8::try_from(headers.len()).unwrap_or(3));
    let total_h = row_height * count_f32 + 2.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, total_h), Sense::hover());
    let bg = ui.visuals().panel_fill;
    ui.painter().rect_filled(rect, 0.0, bg);

    let language = editor.language.as_ref().map(Arc::as_ref);
    let num_color = ui.visuals().weak_text_color();
    for (idx, hdr) in headers.iter().enumerate() {
        let idx_f32 = f32::from(u8::try_from(idx).unwrap_or(0));
        let y0 = rect.min.y + idx_f32 * row_height;
        let row_rect = Rect::from_min_max(
            Pos2::new(rect.min.x, y0),
            Pos2::new(rect.max.x, y0 + row_height),
        );
        let resp = ui.interact(
            row_rect,
            ui.scope_id().with(("sticky-row", editor.id, hdr.line)),
            Sense::click(),
        );
        if resp.hovered() {
            ui.painter()
                .rect_filled(row_rect, 0.0, ui.visuals().widgets.hovered.bg_fill);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            editor.scroll_to_line = u32::try_from(hdr.line).ok();
        }
        ui.painter().text(
            Pos2::new(
                rect.min.x + gutter - design::GUTTER_GAP,
                row_rect.center().y,
            ),
            egui::Align2::RIGHT_CENTER,
            hdr.line.to_string(),
            font.clone(),
            num_color,
        );
        let mut job = LayoutJob::default();
        job.wrap.max_width = (rect.width() - gutter).max(40.0);
        let _ = highlight::append_line(&mut job, language, &hdr.text, State::Code, font, colors);
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(
            Pos2::new(
                rect.min.x + gutter,
                row_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            colors.plain,
        );
    }
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x, rect.max.y - 1.0),
            Pos2::new(rect.max.x, rect.max.y - 1.0),
        ],
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticky_scopes_tracks_rust_python_and_markdown_enclosing_headers() {
        let rust_src = "\
pub mod engine {
    impl Worker {
        pub fn closed() {
            let x = 1;
        }
        pub fn active(items: &[u8]) {
            for item in items {
                process(item);
            }
        }
    }
}
";
        let headers = sticky_scopes(rust_src, 8, false);
        let lines: Vec<usize> = headers.iter().map(|h| h.line).collect();
        assert_eq!(lines, vec![1, 2, 6]);
        assert!(headers[2].text.contains("pub fn active"));

        let py_src = "\
class Service:
    def helper(self):
        return 1

    async def handle(self, req):
        if req.valid:
            return req.body
";
        let py_headers = sticky_scopes(py_src, 7, false);
        assert_eq!(
            py_headers.iter().map(|h| h.line).collect::<Vec<_>>(),
            vec![1, 5, 6]
        );

        let md_src = "# Top\ntext\n## Section A\nmore\n## Section B\n### Detail\nbody\n";
        let md_headers = sticky_scopes(md_src, 7, true);
        assert_eq!(
            md_headers
                .iter()
                .map(|h| h.text.as_str())
                .collect::<Vec<_>>(),
            vec!["# Top", "## Section B", "### Detail"]
        );
    }
}
