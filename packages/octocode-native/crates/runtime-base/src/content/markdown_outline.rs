/// One heading of a Markdown file (ATX `# Text` or setext, a paragraph
/// underlined with `===` or `---`): its 1-based first line, its level
/// (1–6), its text (`(untitled heading)` for none) and the last line of its
/// section, the line before the next heading of its level or higher, else
/// the file's last line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkdownHeading {
    pub line: usize,
    pub level: usize,
    pub text: String,
    pub end: usize,
}

/// The `symbols` outline of a Markdown file: one row per heading,
/// `line<TAB>` (`line-end` for a section of more than its heading line, the
/// gutter a declaration's row carries) then the heading indented by its
/// level. These are outline source rows, as a code outline's are: the
/// published outline gutter (`response::numbered::outline_gutter`) writes
/// them as outline rows.
pub fn markdown_heading_outline(content: &str, path: &str) -> Option<String> {
    let output = markdown_headings(content, path)?
        .into_iter()
        .map(|heading| {
            let gutter = if heading.end > heading.line {
                format!("{}-{}", heading.line, heading.end)
            } else {
                heading.line.to_string()
            };
            format!(
                "{gutter}\t{}{} {}",
                "  ".repeat(heading.level - 1),
                "#".repeat(heading.level),
                heading.text
            )
        })
        .collect::<Vec<_>>();
    (!output.is_empty()).then(|| output.join("\n"))
}

/// The paragraph a setext underline would make a heading: its first line,
/// its text, and whether it sits in a container (a list item, block quote
/// or table) whose underline-shaped line is a thematic break instead.
struct Paragraph {
    line: usize,
    text: String,
    contained: bool,
}

/// The headings of a Markdown file in line order, none inside a fenced
/// code block or the front matter; `None` for a path that is no Markdown
/// file.
pub fn markdown_headings(content: &str, path: &str) -> Option<Vec<MarkdownHeading>> {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    if super::DocumentFormat::of(path) != Some(super::DocumentFormat::Markdown) {
        return None;
    }
    let mut output = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut paragraph: Option<Paragraph> = None;
    let skipped = front_matter_lines(content);
    for (index, line) in content.lines().enumerate().skip(skipped) {
        let trimmed = line.trim_start_matches(' ');
        if line.len() - trimmed.len() > 3 || trimmed.starts_with('\t') {
            // An indented line continues an open paragraph, else it is code.
            if fence.is_none()
                && let Some(open) = paragraph.as_mut()
            {
                push_text(&mut open.text, trimmed);
            }
            continue;
        }
        if let Some((marker, length)) = fence {
            let count = trimmed.bytes().take_while(|&byte| byte == marker).count();
            if count >= length
                && trimmed
                    .get(count..)
                    .is_some_and(|tail| tail.trim_matches([' ', '\t']).is_empty())
            {
                fence = None;
            }
            continue;
        }
        let body = trimmed.trim_end_matches([' ', '\t']);
        if body.is_empty() {
            paragraph = None;
            continue;
        }
        if let Some(marker @ (b'`' | b'~')) = trimmed.bytes().next() {
            let count = trimmed.bytes().take_while(|&byte| byte == marker).count();
            if count >= 3
                && (marker != b'`' || trimmed.get(count..).is_some_and(|tail| !tail.contains('`')))
            {
                fence = Some((marker, count));
                paragraph = None;
                continue;
            }
        }
        if let Some(level @ (1 | 2)) = setext_level(body) {
            match paragraph.take() {
                Some(open) if !open.contained => {
                    output.push(MarkdownHeading {
                        line: open.line,
                        level,
                        text: open.text,
                        end: 0,
                    });
                    continue;
                }
                // `---` under no paragraph of its own is a thematic break.
                _ if level == 2 => continue,
                // `===` under none is paragraph text.
                open => paragraph = open,
            }
        }
        if thematic_break(body) {
            paragraph = None;
            continue;
        }
        if let Some((level, text)) = atx_heading(trimmed) {
            paragraph = None;
            output.push(MarkdownHeading {
                line: index + 1,
                level,
                text: text.to_owned(),
                end: 0,
            });
            continue;
        }
        if opens_container(body) {
            paragraph = Some(Paragraph {
                line: index + 1,
                text: String::new(),
                contained: true,
            });
            continue;
        }
        match paragraph.as_mut() {
            Some(open) => push_text(&mut open.text, body),
            None => {
                paragraph = Some(Paragraph {
                    line: index + 1,
                    text: body.to_owned(),
                    contained: false,
                });
            }
        }
    }
    let last = content.lines().count();
    let ends: Vec<usize> = output
        .iter()
        .enumerate()
        .map(|(at, heading)| {
            output[at + 1..]
                .iter()
                .find(|next| next.level <= heading.level)
                .map_or(last, |next| next.line - 1)
        })
        .collect();
    for (heading, end) in output.iter_mut().zip(ends) {
        heading.end = end;
    }
    Some(output)
}

/// The lines a YAML front matter takes at the file's start (`---` through
/// its closing `---` or `...`); 0 for none.
fn front_matter_lines(content: &str) -> usize {
    let mut lines = content.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return 0;
    }
    lines
        .position(|line| matches!(line.trim_end(), "---" | "..."))
        .map_or(0, |closing| closing + 2)
}

/// A paragraph line appended to the paragraph's text, one space apart.
fn push_text(text: &mut String, line: &str) {
    let line = line.trim_matches([' ', '\t']);
    if line.is_empty() {
        return;
    }
    if !text.is_empty() {
        text.push(' ');
    }
    text.push_str(line);
}

/// The level of a setext underline: a run of `=` (1) or `-` (2) alone.
fn setext_level(body: &str) -> Option<usize> {
    let first = body.bytes().next()?;
    let level = match first {
        b'=' => 1,
        b'-' => 2,
        _ => return None,
    };
    body.bytes().all(|byte| byte == first).then_some(level)
}

/// A thematic break: three or more of one of `-`, `*`, `_`, spaces and
/// tabs between them allowed.
fn thematic_break(body: &str) -> bool {
    let Some(first @ (b'-' | b'*' | b'_')) = body.bytes().next() else {
        return false;
    };
    body.bytes()
        .all(|byte| matches!(byte, b' ' | b'\t') || byte == first)
        && body.bytes().filter(|&byte| byte == first).count() >= 3
}

/// A line that opens a container whose lines no setext underline reaches:
/// a list item (`-`, `*`, `+` or `1.`/`1)` then a space), a block quote
/// (`>`) or a table row (`|`).
fn opens_container(body: &str) -> bool {
    let marker_then_space = |rest: &str| rest.is_empty() || rest.starts_with([' ', '\t']);
    if body.starts_with(['>', '|']) {
        return true;
    }
    if let Some(rest) = body.strip_prefix(['-', '*', '+']) {
        return marker_then_space(rest);
    }
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    (1..=9).contains(&digits)
        && body
            .get(digits..)
            .and_then(|rest| rest.strip_prefix(['.', ')']))
            .is_some_and(marker_then_space)
}

/// An ATX heading's level and text (`(untitled heading)` for none), its
/// closing `#` run removed.
fn atx_heading(trimmed: &str) -> Option<(usize, &str)> {
    let level = trimmed.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = trimmed.get(level..)?;
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    let text = rest.trim_matches([' ', '\t']);
    let closing = text.trim_end_matches('#');
    let text =
        if closing.len() < text.len() && (closing.is_empty() || closing.ends_with([' ', '\t'])) {
            closing.trim_end_matches([' ', '\t'])
        } else {
            text
        };
    Some((
        level,
        if text.is_empty() {
            "(untitled heading)"
        } else {
            text
        },
    ))
}

#[cfg(test)]
mod tests;
