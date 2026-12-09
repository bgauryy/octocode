//! A read-only view of what one commit changed.

use eframe::egui::text::LayoutJob;
use eframe::egui::{Align2, Color32, FontId, Id, Rect, Sense, TextStyle, Ui, Vec2, pos2};

use crate::editor::highlight::{self, CodeColors, Language, State};
use crate::scm::diff::{NUMBER_CHARS, points};
use tiny_ui::design;
use tiny_ui::theme::{Theme, mix};

/// What a line of the commit's diff is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The path of a changed file.
    File,
    /// A hunk header (`@@ -1,3 +1,4 @@ fn main`).
    Hunk,
    Added,
    Removed,
    Context,
}

struct Line {
    kind: Kind,
    text: String,
    /// The line's number before and after the commit, as the working-tree diff shows them.
    old_no: Option<u32>,
    new_no: Option<u32>,
    /// The language of the line's file, and where its tokenizer stands at the line's start,
    /// for syntax colors (worked out once, when the view is made).
    language: Option<&'static Language>,
    start: State,
}

/// Where a hunk starts in the old and the new file, from `@@ -12,3 +14,4 @@`.
fn hunk_start(header: &str) -> (u32, u32) {
    let mut starts = header
        .split_whitespace()
        .filter_map(|part| part.strip_prefix(['-', '+']))
        .filter_map(|range| range.split(',').next()?.parse().ok());
    (starts.next().unwrap_or(1), starts.next().unwrap_or(1))
}

/// Gives each code line its file's language and the tokenizer's state at its start. The old
/// side (context and removed lines) and the new side are followed apart, from each hunk.
fn with_syntax(mut lines: Vec<Line>) -> Vec<Line> {
    let font = FontId::monospace(1.0);
    let colors = CodeColors::of(&Theme::dark());
    let mut scratch = LayoutJob::default();
    let mut language = None;
    let (mut old, mut new) = (State::Code, State::Code);
    for line in &mut lines {
        match line.kind {
            Kind::File => language = highlight::language(std::path::Path::new(&line.text)),
            Kind::Hunk => (old, new) = (State::Code, State::Code),
            Kind::Added | Kind::Removed | Kind::Context => {
                let at = if line.kind == Kind::Removed { old } else { new };
                scratch.sections.clear();
                scratch.text.clear();
                let after =
                    highlight::append_line(&mut scratch, language, &line.text, at, &font, &colors);
                match line.kind {
                    Kind::Removed => old = after,
                    Kind::Added => new = after,
                    _ => (old, new) = (after, after),
                }
                (line.language, line.start) = (language, at);
            }
        }
    }
    lines
}

pub struct CommitView {
    pub hash: String,
    pub subject: String,
    lines: Vec<Line>,
    /// The length of the longest line, in characters, for the horizontal scroll.
    longest: usize,
    files: usize,
}

/// What the view asks the app to do.
pub enum Asked {
    Nothing,
    CopyHash,
}

/// What every row of one frame is drawn with.
struct Look<'a> {
    theme: &'a Theme,
    font: FontId,
    char_w: f32,
    /// How far a line's text sits below its row's top ([`design::CodeRow::inset`]).
    inset: f32,
    /// One line-number column; two of them and the sign make the gutter.
    number_w: f32,
    gutter: f32,
    file_band: Color32,
    hunk_band: Color32,
    code: CodeColors,
}

impl Look<'_> {
    /// One line of the commit's diff in `rect`.
    fn line(&self, ui: &Ui, rect: Rect, line: &Line) {
        let theme = self.theme;
        let tint = |color: Color32| tiny_ui::theme::tint(color, design::LINE_WASH);
        let (background, color, sign) = match line.kind {
            Kind::File => (Some(self.file_band), theme.text, ""),
            Kind::Hunk => (Some(self.hunk_band), theme.weak_text, ""),
            Kind::Added => (Some(tint(theme.added)), theme.text, "+"),
            Kind::Removed => (Some(tint(theme.removed)), theme.text, "-"),
            Kind::Context => (None, theme.text, ""),
        };
        if let Some(background) = background {
            ui.painter().rect_filled(rect, 0.0, background);
        }
        let top = rect.top() + self.inset;
        // Headers span the row; code lines sit after the gutter.
        let is_header = matches!(line.kind, Kind::File | Kind::Hunk);
        let numbers = [
            (line.old_no, rect.left() + self.number_w - self.char_w),
            (line.new_no, rect.left() + 2.0 * self.number_w - self.char_w),
        ];
        for (number, right) in numbers {
            if let Some(number) = number {
                ui.painter().text(
                    pos2(right, top),
                    Align2::RIGHT_TOP,
                    number.to_string(),
                    self.font.clone(),
                    theme.weak_text,
                );
            }
        }
        ui.painter().text(
            pos2(rect.left() + 2.0 * self.number_w, top),
            Align2::LEFT_TOP,
            sign,
            self.font.clone(),
            theme.weak_text,
        );
        let left = if is_header { self.char_w } else { self.gutter };
        let at = pos2(rect.left() + left, top);
        if is_header {
            ui.painter()
                .text(at, Align2::LEFT_TOP, &line.text, self.font.clone(), color);
        } else {
            // Code in its syntax colors, as the editor and the diff show it.
            let mut job = LayoutJob::default();
            highlight::append_line(
                &mut job,
                line.language,
                &line.text,
                line.start,
                &self.font,
                &self.code,
            );
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
            ui.painter().galley(at, galley, color);
        }
    }
}

impl CommitView {
    /// Reads the text of `git show` for the commit.
    pub fn new(hash: String, subject: String, diff: &str) -> Self {
        let mut lines = Vec::new();
        let mut in_hunk = false;
        let (mut old_no, mut new_no) = (1, 1);
        let plain = |kind, text: &str| Line {
            kind,
            text: text.to_owned(),
            old_no: None,
            new_no: None,
            language: None,
            start: State::Code,
        };
        for line in diff.lines() {
            if let Some(names) = line.strip_prefix("diff --git ") {
                // "a/old b/new": the new name is what the file is called now.
                let path = names.rsplit_once(" b/").map_or(names, |(_, new)| new);
                lines.push(plain(Kind::File, path));
                in_hunk = false;
            } else if line.starts_with("@@") {
                lines.push(plain(Kind::Hunk, line));
                (old_no, new_no) = hunk_start(line);
                in_hunk = true;
            } else if !in_hunk {
                // The lines between a file's header and its first hunk (index, modes, the
                // "---" and "+++" names) repeat what the header says.
                if line.starts_with("Binary files ") {
                    lines.push(plain(Kind::Context, "Binary file"));
                }
            } else if let Some(added) = line.strip_prefix('+') {
                lines.push(Line {
                    new_no: Some(new_no),
                    ..plain(Kind::Added, added)
                });
                new_no += 1;
            } else if let Some(removed) = line.strip_prefix('-') {
                lines.push(Line {
                    old_no: Some(old_no),
                    ..plain(Kind::Removed, removed)
                });
                old_no += 1;
            } else if !line.starts_with('\\') {
                lines.push(Line {
                    old_no: Some(old_no),
                    new_no: Some(new_no),
                    ..plain(Kind::Context, line.strip_prefix(' ').unwrap_or(line))
                });
                old_no += 1;
                new_no += 1;
            }
        }
        Self {
            longest: lines
                .iter()
                .map(|line| line.text.chars().count())
                .max()
                .unwrap_or(0),
            files: lines.iter().filter(|line| line.kind == Kind::File).count(),
            hash,
            subject,
            lines: with_syntax(lines),
        }
    }

    pub fn title(&self) -> String {
        format!("{} {}", self.hash, self.subject)
    }

    /// Draws the commit. Only the lines in view are laid out.
    pub fn show(&self, ui: &mut Ui, theme: &Theme) -> Asked {
        let mut asked = Asked::Nothing;
        ui.horizontal(|ui| {
            ui.strong(&self.subject);
            ui.weak(match self.files {
                1 => format!("{} · 1 file", self.hash),
                files => format!("{} · {files} files", self.hash),
            });
            if ui.small_button("Copy hash").clicked() {
                asked = Asked::CopyHash;
            }
        });
        ui.add_space(design::UNIT);
        if self.lines.is_empty() {
            ui.weak("This commit changes no files.");
            return asked;
        }

        let font: FontId = TextStyle::Monospace.resolve(ui.style());
        let char_w = ui.fonts_mut(|fonts| fonts.glyph_width(&font, '0'));
        let code_row = design::code_row(ui, &font);
        let row_h = code_row.height;
        // Two number columns and the sign, as in the working-tree diff.
        let number_w = NUMBER_CHARS * char_w;
        let look = Look {
            theme,
            font,
            char_w,
            inset: code_row.inset,
            number_w,
            gutter: 2.0 * number_w + 2.0 * char_w,
            // Bands that show on dark and light themes alike.
            file_band: mix(theme.background, theme.text, 0.14),
            hunk_band: mix(theme.background, theme.text, 0.06),
            code: CodeColors::of(theme),
        };
        let content = look.gutter + (points(self.longest) + 2.0) * char_w;
        let previous = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        let config = tiny_ui::list::ListConfig::new(
            Id::unique(("commit", &self.hash)),
            row_h,
            self.lines.len(),
        )
        .horizontal(true);
        tiny_ui::list::virtual_list_with(ui, config, |ui, range| {
            let width = content.max(ui.available_width());
            for line in &self.lines[range] {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());
                look.line(ui, rect, line);
            }
        });
        ui.spacing_mut().item_spacing = previous;
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_files_hunks_and_lines() {
        let diff = "\
diff --git a/old name.rs b/src/new name.rs
similarity index 90%
rename from old name.rs
rename to src/new name.rs
index 111..222 100644
--- a/old name.rs
+++ b/src/new name.rs
@@ -1,3 +1,3 @@ fn main
 keep
-gone
+here
\\ No newline at end of file
diff --git a/pic.png b/pic.png
Binary files a/pic.png and b/pic.png differ
";
        let view = CommitView::new("abc1234".into(), "Rename".into(), diff);
        assert_eq!(view.files, 2);
        assert_eq!(view.title(), "abc1234 Rename");
        let kinds: Vec<(Kind, &str)> = view
            .lines
            .iter()
            .map(|line| (line.kind, line.text.as_str()))
            .collect();
        // Numbers follow the hunk header: a removed line has only an old one, an added only a new.
        let numbers: Vec<_> = view
            .lines
            .iter()
            .map(|line| (line.old_no, line.new_no))
            .collect();
        assert_eq!(
            numbers[2..5],
            [(Some(1), Some(1)), (Some(2), None), (None, Some(2))]
        );
        assert_eq!(hunk_start("@@ -12,3 +14,4 @@ fn main"), (12, 14));
        assert_eq!(hunk_start("@@ -7 +9 @@"), (7, 9));
        assert_eq!(
            kinds,
            [
                (Kind::File, "src/new name.rs"),
                (Kind::Hunk, "@@ -1,3 +1,3 @@ fn main"),
                (Kind::Context, "keep"),
                (Kind::Removed, "gone"),
                (Kind::Added, "here"),
                (Kind::File, "pic.png"),
                (Kind::Context, "Binary file"),
            ]
        );
        assert!(
            CommitView::new(String::new(), String::new(), "")
                .lines
                .is_empty()
        );
    }
}
