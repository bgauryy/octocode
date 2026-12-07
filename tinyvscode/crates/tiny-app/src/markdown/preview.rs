//! Markdown to a page for the preview tab.
//!
//! The Markdown is parsed by `pulldown-cmark` (`CommonMark` with tables, strikethrough, task
//! lists and footnotes) and written as HTML in the theme's colors. The page is shown in a
//! web view, so it is made safe to show a file from anywhere: raw HTML in the Markdown is
//! shown as text and never becomes markup, links keep only web and in-page targets, and a
//! content security policy forbids scripts outright.

use std::fmt::Write as _;

use eframe::egui::Color32;
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html};

use crate::look::theme::{Theme, mix};

/// Source anchor of one rendered top-level Markdown block.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockAnchor {
    /// 1-based line number in the Markdown source.
    pub line: usize,
    /// 0-based UTF-8 byte offset in the Markdown source.
    pub byte: usize,
}

fn hex(color: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
}

fn line_starts(markdown: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (idx, byte) in markdown.bytes().enumerate() {
        if byte == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn line_at_byte(starts: &[usize], byte_offset: usize) -> usize {
    starts.partition_point(|&start| start <= byte_offset).max(1)
}

fn is_anchor_start(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::Paragraph
            | Tag::Heading { .. }
            | Tag::BlockQuote(_)
            | Tag::CodeBlock(_)
            | Tag::List(_)
            | Tag::Table(_)
            | Tag::FootnoteDefinition(_)
    )
}

fn is_anchor_end(tag: TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::BlockQuote(_)
            | TagEnd::CodeBlock
            | TagEnd::List(_)
            | TagEnd::Table
            | TagEnd::FootnoteDefinition
    )
}

/// Whether a link or image target is one the preview keeps: a web address, a mail address
/// or a place in the same page. Anything else (`javascript:`, `file:`, `data:` …) is dropped.
fn is_safe_target(target: &str) -> bool {
    let lower = target.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with('#')
}

fn sanitize_event(event: Event<'_>) -> Event<'_> {
    match event {
        // Raw HTML becomes text: the writer escapes it, so it is seen, not run.
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) if !is_safe_target(&dest_url) => Event::Start(Tag::Link {
            link_type,
            dest_url: CowStr::Borrowed("#"),
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) if !is_safe_target(&dest_url) => Event::Start(Tag::Image {
            link_type,
            dest_url: CowStr::Borrowed(""),
            title,
            id,
        }),
        other => other,
    }
}

/// Resolves which block in a refreshed document corresponds to `target_line` (1-based):
/// exact match when present, otherwise the last block at or before `target_line` (or the
/// first block when edits removed earlier lines).
#[cfg(test)]
pub fn resolve_block_anchor(blocks: &[BlockAnchor], target_line: usize) -> Option<BlockAnchor> {
    if blocks.is_empty() {
        return None;
    }
    if let Some(&exact) = blocks.iter().find(|b| b.line == target_line) {
        return Some(exact);
    }
    blocks
        .iter()
        .rev()
        .find(|b| b.line <= target_line)
        .copied()
        .or_else(|| blocks.first().copied())
}

/// Extracts all top-level [`BlockAnchor`] markers emitted into an HTML preview page.
#[cfg(test)]
pub fn extract_block_anchors(rendered_html: &str) -> Vec<BlockAnchor> {
    let mut out = Vec::new();
    let needle = "<div data-source-line=\"";
    let mut rest = rendered_html;
    while let Some(pos) = rest.find(needle) {
        rest = &rest[pos + needle.len()..];
        let Some(end_line) = rest.find('"') else {
            break;
        };
        let line_ok = rest[..end_line].parse::<usize>().ok();
        rest = &rest[end_line + 1..];
        let byte_prefix = " data-source-byte=\"";
        if let Some(rest_after) = rest.strip_prefix(byte_prefix)
            && let Some(end_byte) = rest_after.find('"')
            && let (Some(line), Ok(byte)) = (line_ok, rest_after[..end_byte].parse::<usize>())
        {
            out.push(BlockAnchor { line, byte });
            rest = &rest_after[end_byte + 1..];
        }
    }
    out
}

/// The Markdown as a complete HTML page titled `title`, with `data-source-line` and
/// `data-source-byte` anchors on every top-level block for scroll restoration.
pub fn to_html(markdown: &str, title: &str, theme: &Theme) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let starts = line_starts(markdown);
    let mut anchored: Vec<Event<'_>> = Vec::new();
    let mut block_depth = 0usize;
    for (raw_event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        let safe = sanitize_event(raw_event);
        match &safe {
            Event::Start(tag) if is_anchor_start(tag) => {
                if block_depth == 0 {
                    let line = line_at_byte(&starts, range.start);
                    let mut open_div = String::with_capacity(56);
                    let _ = write!(
                        open_div,
                        "<div data-source-line=\"{line}\" data-source-byte=\"{}\">",
                        range.start
                    );
                    anchored.push(Event::Html(CowStr::Boxed(open_div.into_boxed_str())));
                }
                block_depth += 1;
                anchored.push(safe);
            }
            Event::End(tag_end) if is_anchor_end(*tag_end) => {
                anchored.push(safe);
                if block_depth > 0 {
                    block_depth -= 1;
                    if block_depth == 0 {
                        anchored.push(Event::Html(CowStr::Borrowed("</div>")));
                    }
                }
            }
            Event::Rule if block_depth == 0 => {
                let line = line_at_byte(&starts, range.start);
                let mut rule_div = String::with_capacity(64);
                let _ = write!(
                    rule_div,
                    "<div data-source-line=\"{line}\" data-source-byte=\"{}\"><hr /></div>",
                    range.start
                );
                anchored.push(Event::Html(CowStr::Boxed(rule_div.into_boxed_str())));
            }
            _ => anchored.push(safe),
        }
    }
    let mut body = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut body, anchored.into_iter());

    let safe_title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;");
    let code = mix(theme.background, theme.text, 0.08);
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         img-src https: http: data:; style-src 'unsafe-inline'\">\
         <title>{safe_title}</title><style>\
         body{{background:{background};color:{text};font:15px/1.6 -apple-system,\"Segoe UI\",\
         sans-serif;max-width:860px;margin:0 auto;padding:24px 32px}}\
         a{{color:{accent}}}h1,h2{{border-bottom:1px solid {border};padding-bottom:.3em}}\
         code,pre{{background:{code};border-radius:4px;font:13px ui-monospace,Menlo,Consolas,\
         monospace}}code{{padding:.15em .35em}}pre{{padding:12px 14px;overflow:auto}}\
         pre code{{padding:0;background:none}}\
         blockquote{{margin:0;padding:0 1em;color:{weak};border-left:3px solid {border}}}\
         table{{border-collapse:collapse}}th,td{{border:1px solid {border};padding:4px 10px}}\
         hr{{border:0;border-top:1px solid {border}}}img{{max-width:100%}}\
         </style></head><body>{body}</body></html>",
        background = hex(theme.background),
        text = hex(theme.text),
        accent = hex(theme.accent),
        border = hex(theme.border),
        weak = hex(theme.weak_text),
        code = hex(code),
    )
}

/// Whether a file is Markdown, by its extension.
pub fn is_markdown(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["md", "markdown", "mdown"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(markdown: &str) -> String {
        to_html(markdown, "notes.md", &Theme::dark())
    }

    #[test]
    fn common_markdown_becomes_html() {
        let html = page(
            "# Title\n\nSome *emphasis* and `code`.\n\n- [x] done\n- [ ] todo\n\n\
             | a | b |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n\n~~gone~~\n",
        );
        for expected in [
            "<h1>Title</h1>",
            "<em>emphasis</em>",
            "<code>code</code>",
            "type=\"checkbox\"",
            "<table>",
            "<td>2</td>",
            "<pre><code class=\"language-rust\">fn main() {}",
            "<del>gone</del>",
        ] {
            assert!(html.contains(expected), "{expected} missing in:\n{html}");
        }
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains(&hex(Theme::dark().background)));
    }

    #[test]
    fn nothing_in_the_markdown_can_run() {
        let html = page(
            "<script>alert(1)</script>\n\ninline <img src=x onerror=alert(2)> html\n\n\
             [click](javascript:alert(3)) [ok](https://example.com) [here](#top)\n\n\
             ![pic](file:///etc/passwd)\n",
        );
        let body = html.split("<body>").nth(1).unwrap();
        assert!(!body.contains("<script"), "{body}");
        assert!(!body.contains("<img src=x"), "{body}");
        assert!(
            body.contains("&lt;script&gt;"),
            "raw HTML is shown as text: {body}"
        );
        assert!(!body.contains("javascript:"), "{body}");
        assert!(!body.contains("file:///etc/passwd"), "{body}");
        assert!(body.contains("href=\"https://example.com\"") && body.contains("href=\"#top\""));
        // And if something slipped through, the page's policy forbids scripts.
        assert!(html.contains("Content-Security-Policy"));
        assert!(html.contains("default-src 'none'"));

        let titled = to_html("x", "<b>&\"quotes\"", &Theme::light());
        assert!(
            titled.contains("<title>&lt;b&gt;&amp;&quot;quotes&quot;</title>"),
            "{titled}"
        );
    }

    #[test]
    fn markdown_files_go_by_extension() {
        for name in ["README.md", "notes.MARKDOWN", "a/b.mdown"] {
            assert!(is_markdown(std::path::Path::new(name)), "{name}");
        }
        for name in ["md", "notes.txt", "x.mdx"] {
            assert!(!is_markdown(std::path::Path::new(name)), "{name}");
        }
    }

    #[test]
    fn block_anchors_track_source_lines_and_resolve_across_edits() {
        let md_v1 = "# Intro\n\nFirst paragraph.\n\n## Section Two\n\nTarget paragraph here.\n";
        let html_v1 = page(md_v1);
        let anchors_v1 = extract_block_anchors(&html_v1);
        assert_eq!(
            anchors_v1,
            vec![
                BlockAnchor { line: 1, byte: 0 },
                BlockAnchor { line: 3, byte: 9 },
                BlockAnchor { line: 5, byte: 27 },
                BlockAnchor { line: 7, byte: 43 },
            ]
        );
        assert_eq!(
            resolve_block_anchor(&anchors_v1, 7),
            Some(BlockAnchor { line: 7, byte: 43 })
        );

        // Editing lines inside or below Section Two resolves cleanly to the nearest block <= target.
        let md_v2 = "# Intro\n\nFirst paragraph.\n\n## Section Two\nInserted note.\n\nTarget paragraph here.\n";
        let anchors_v2 = extract_block_anchors(&page(md_v2));
        let resolved = resolve_block_anchor(&anchors_v2, 7).unwrap();
        assert_eq!(resolved.line, 6);
        assert_eq!(anchors_v2.last().map(|a| a.line), Some(8));
    }
}
