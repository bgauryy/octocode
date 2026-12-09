//! The running text of a plugin view: the inline marks of Markdown (`**strong**`, `*emphasis*`,
//! `_emphasis_`, `` `code` ``) drawn as styles, never as their punctuation.

use eframe::egui::text::LayoutJob;
use eframe::egui::{Color32, FontFamily, FontId, TextFormat};

use tiny_ui::design;

/// A run of the text and how it is drawn.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Style {
    Plain,
    Strong,
    Emphasis,
    Code,
}

/// Splits `text` at its inline marks. A mark that never closes stays as written.
pub(super) fn runs(text: &str) -> Vec<(Style, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut plain_from = 0;
    let mut at = 0;
    while at < rest.len() {
        let tail = &rest[at..];
        let mark = [
            ("**", Style::Strong),
            ("`", Style::Code),
            ("*", Style::Emphasis),
        ]
        .into_iter()
        .chain(
            // An underscore inside a word (`snake_case`) is not a mark.
            (!rest[..at].ends_with(char::is_alphanumeric)).then_some(("_", Style::Emphasis)),
        )
        .find(|(mark, _)| tail.starts_with(mark));
        let closed = mark.and_then(|(mark, style)| {
            let inner = &tail[mark.len()..];
            let end = inner.find(mark)?;
            (end > 0 && !inner[..end].contains('\n')).then_some((mark, style, end))
        });
        let Some((mark, style, end)) = closed else {
            at += tail.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        if at > plain_from {
            out.push((Style::Plain, &rest[plain_from..at]));
        }
        let inner = &tail[mark.len()..mark.len() + end];
        out.push((style, inner));
        rest = &tail[2 * mark.len() + end..];
        (plain_from, at) = (0, 0);
    }
    if plain_from < rest.len() {
        out.push((Style::Plain, &rest[plain_from..]));
    }
    out
}

/// The text laid out for a view: strong in the strong color, emphasis in italics, code in
/// the monospace font, all on `line`-high lines.
pub(super) fn job(text: &str, color: Color32, strong: Color32, line: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (style, run) in runs(text) {
        let mut format = TextFormat {
            font_id: FontId::proportional(design::TEXT),
            color,
            line_height: Some(line),
            ..TextFormat::default()
        };
        match style {
            Style::Plain => {}
            Style::Strong => format.color = strong,
            Style::Emphasis => format.italics = true,
            Style::Code => {
                format.font_id = FontId::new(design::TEXT - 1.0, FontFamily::Monospace);
            }
        }
        job.append(run, 0.0, format);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::{Style, runs};

    #[test]
    fn inline_marks_become_styles_and_unclosed_ones_stay_text() {
        assert_eq!(
            runs("_Waiting for events…_"),
            [(Style::Emphasis, "Waiting for events…")]
        );
        assert_eq!(
            runs("a **b** `c_d` *e*!"),
            [
                (Style::Plain, "a "),
                (Style::Strong, "b"),
                (Style::Plain, " "),
                (Style::Code, "c_d"),
                (Style::Plain, " "),
                (Style::Emphasis, "e"),
                (Style::Plain, "!"),
            ]
        );
        assert_eq!(
            runs("snake_case and 2 * 3"),
            [(Style::Plain, "snake_case and 2 * 3")]
        );
        assert_eq!(runs("an *open mark"), [(Style::Plain, "an *open mark")]);
        assert_eq!(runs(""), []);
    }
}
