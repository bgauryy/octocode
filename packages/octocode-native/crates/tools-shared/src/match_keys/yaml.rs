//! YAML key paths: indentation-scoped mappings, sequence items (`[0]`, `[1]`),
//! quoted keys, block scalars (`|`, `>`), and multi-line quoted scalars.

use super::{FirstKey, LineVisitor, push_key};

enum Continued {
    Block { parent_indent: usize },
    Quoted(char),
}

enum Frame {
    Key { indent: usize, segment: String },
    Seq { indent: usize, index: usize },
}

fn render_frames(frames: &[Frame]) -> String {
    let mut out = String::new();
    for frame in frames {
        match frame {
            Frame::Key { segment, .. } => push_key(&mut out, segment),
            Frame::Seq { index, .. } => {
                out.push('[');
                out.push_str(&index.to_string());
                out.push(']');
            }
        }
    }
    out
}

pub(super) fn line_key_paths(text: &str, lines: &[usize]) -> Vec<(usize, String)> {
    let mut first = FirstKey::default();
    visit_lines(text, lines, &mut first);
    first.into_paths()
}

pub(super) fn visit_lines(text: &str, lines: &[usize], visitor: &mut dyn LineVisitor) {
    if lines.is_empty() {
        return;
    }
    let mut target_idx = 0usize;
    let mut frames: Vec<Frame> = Vec::new();
    let mut continued: Option<Continued> = None;

    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        while target_idx < lines.len() && lines[target_idx] < line_no {
            target_idx += 1;
        }
        if target_idx >= lines.len() {
            break;
        }
        let wanted = lines[target_idx] == line_no;
        if wanted {
            target_idx += 1;
        }

        let trimmed_cr = raw.strip_suffix('\r').unwrap_or(raw);
        let body = trimmed_cr.trim_start_matches(' ');
        let raw_indent = trimmed_cr.len() - body.len();

        match &continued {
            Some(Continued::Block { parent_indent }) => {
                if body.is_empty() || raw_indent > *parent_indent {
                    if wanted {
                        visitor.line(line_no, &render_frames(&frames));
                    }
                    continue;
                }
                continued = None;
            }
            Some(Continued::Quoted(quote)) => {
                let closes = quote_closes(trimmed_cr, *quote);
                if wanted {
                    visitor.line(line_no, &render_frames(&frames));
                }
                if closes {
                    continued = None;
                }
                continue;
            }
            None => {}
        }

        if body.starts_with("---") || body == "..." {
            frames.clear();
            if wanted {
                visitor.line(line_no, "");
            }
            continue;
        }

        if body.is_empty() || body.starts_with('#') {
            if wanted {
                visitor.line(line_no, &render_frames(&frames));
            }
            continue;
        }

        // Pop frames that cannot contain an item starting at `raw_indent`.
        pop_for_line(
            &mut frames,
            raw_indent,
            body.starts_with("- ") || body == "-",
        );
        let container_before = if wanted {
            Some(render_frames(&frames))
        } else {
            None
        };
        if let Some(container) = container_before.as_deref() {
            visitor.line(line_no, container);
        }

        let mut want_more = wanted;
        let mut indent = raw_indent;
        let mut rest = body;
        let mut had_dash = false;

        while rest == "-" || rest.starts_with("- ") {
            had_dash = true;
            advance_seq(&mut frames, indent);
            if want_more {
                want_more = visitor.start(&render_frames(&frames));
            }
            if rest == "-" {
                rest = "";
                break;
            }
            let after_dash = rest.get(2..).unwrap_or_default();
            let extra = after_dash.len() - after_dash.trim_start_matches(' ').len();
            indent += 2 + extra;
            rest = after_dash.trim_start_matches(' ');
        }

        if rest.is_empty() || rest.starts_with('#') {
            continue;
        }

        if let Some((key_name, value_after)) = parse_yaml_key(rest) {
            while frames.last().is_some_and(|f| match f {
                Frame::Key { indent: fi, .. } => *fi >= indent,
                Frame::Seq { indent: fi, .. } => *fi > indent,
            }) {
                frames.pop();
            }
            frames.push(Frame::Key {
                indent,
                segment: key_name,
            });
            if want_more {
                let _ = visitor.start(&render_frames(&frames));
            }
            continued = continues(value_after, indent);
        } else if had_dash {
            let parent_indent = frames.last().map_or(raw_indent, |f| match f {
                Frame::Key { indent: fi, .. } | Frame::Seq { indent: fi, .. } => *fi,
            });
            continued = continues(rest, parent_indent);
        }
    }
}

fn pop_for_line(frames: &mut Vec<Frame>, raw_indent: usize, starts_with_dash: bool) {
    while let Some(top) = frames.last() {
        let drop_top = match top {
            Frame::Key { indent, .. } => {
                *indent >= raw_indent && !(starts_with_dash && *indent == raw_indent)
            }
            Frame::Seq { indent, .. } => {
                if starts_with_dash {
                    *indent > raw_indent
                } else {
                    *indent >= raw_indent
                }
            }
        };
        if drop_top {
            frames.pop();
        } else {
            break;
        }
    }
}

fn advance_seq(frames: &mut Vec<Frame>, dash_indent: usize) {
    while let Some(top) = frames.last() {
        match top {
            Frame::Key { indent, .. } if *indent > dash_indent => {
                frames.pop();
            }
            Frame::Seq { indent, .. } if *indent > dash_indent => {
                frames.pop();
            }
            _ => break,
        }
    }
    if let Some(Frame::Seq { indent, index }) = frames.last_mut()
        && *indent == dash_indent
    {
        *index += 1;
        return;
    }
    frames.push(Frame::Seq {
        indent: dash_indent,
        index: 0,
    });
}

fn continues(value: &str, parent_indent: usize) -> Option<Continued> {
    let head = value.split(" #").next().unwrap_or(value).trim_end();
    if let Some(indicators) = head.strip_prefix(['|', '>'])
        && indicators
            .chars()
            .all(|c| c.is_ascii_digit() || c == '+' || c == '-')
    {
        return Some(Continued::Block { parent_indent });
    }
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let tail = value.get(quote.len_utf8()..).unwrap_or_default();
    (!quote_closes(tail, quote)).then_some(Continued::Quoted(quote))
}

fn quote_closes(text: &str, quote: char) -> bool {
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quote == '"' => {
                chars.next();
            }
            '\'' if quote == '\'' && chars.peek() == Some(&'\'') => {
                chars.next();
            }
            c if c == quote => return true,
            _ => {}
        }
    }
    false
}

fn parse_yaml_key(item: &str) -> Option<(String, &str)> {
    if item.starts_with(['{', '[', '|', '>', '&', '*', '!', '%', '@', '`']) {
        return None;
    }
    if let Some(quote @ ('"' | '\'')) = item.chars().next() {
        let rest = item.get(quote.len_utf8()..)?;
        let mut escaped = false;
        let mut chars = rest.char_indices().peekable();
        while let Some((idx, ch)) = chars.next() {
            if escaped {
                escaped = false;
                continue;
            }
            if quote == '"' && ch == '\\' {
                escaped = true;
                continue;
            }
            if quote == '\'' && ch == '\'' && chars.peek().is_some_and(|(_, next)| *next == '\'') {
                chars.next();
                continue;
            }
            if ch == quote {
                let raw_key = rest.get(..idx)?;
                let after_quote = rest.get(idx + ch.len_utf8()..)?.trim_start_matches(' ');
                let after_colon = after_quote.strip_prefix(':')?;
                if after_colon.is_empty()
                    || after_colon.starts_with(' ')
                    || after_colon.starts_with('\t')
                {
                    let key = unescape_yaml_quoted(raw_key, quote);
                    return Some((key, after_colon.trim_start()));
                }
                return None;
            }
        }
        return None;
    }
    let body = item.split(" #").next().unwrap_or(item).trim_end();
    let colon_pos = body
        .find(": ")
        .or_else(|| body.ends_with(':').then(|| body.len() - 1))?;
    if colon_pos == 0 {
        return None;
    }
    let key = body.get(..colon_pos)?.trim_end();
    if key.is_empty() {
        return None;
    }
    let after_colon = item.get(colon_pos + 1..).unwrap_or_default().trim_start();
    Some((key.to_owned(), after_colon))
}

fn unescape_yaml_quoted(raw: &str, quote: char) -> String {
    if quote == '\'' {
        return raw.replace("''", "'");
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}
