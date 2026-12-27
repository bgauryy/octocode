//! `.json` and `.jsonc`: no grammar is needed to drop their spare layout.
//! A JSON string cannot span lines, so a line's leading and trailing spaces
//! are never string content. A JSONC block comment can span lines, and its
//! lines stay as they are. Lines are never joined.

/// Which of the two documents a source is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Data {
    /// `//` and `/* */` comments are possible.
    comments: bool,
}

impl Data {
    pub(super) fn of(extension: &str) -> Option<Self> {
        match extension {
            "json" => Some(Self { comments: false }),
            "jsonc" => Some(Self { comments: true }),
            _ => None,
        }
    }
}

/// Where a line ends: inside a block comment or not.
fn ends_in_block_comment(line: &str, data: Data, mut in_block: bool) -> bool {
    let bytes = line.as_bytes();
    let (mut index, mut in_string) = (0, false);
    while index < bytes.len() {
        let byte = bytes[index];
        let next = bytes.get(index + 1).copied();
        if in_block {
            if byte == b'*' && next == Some(b'/') {
                in_block = false;
                index += 1;
            }
        } else if in_string {
            match byte {
                b'\\' => index += 1,
                b'"' => in_string = false,
                _ => {}
            }
        } else if byte == b'"' {
            in_string = true;
        } else if data.comments && byte == b'/' && next == Some(b'/') {
            break;
        } else if data.comments && byte == b'/' && next == Some(b'*') {
            in_block = true;
            index += 1;
        }
        index += 1;
    }
    in_block
}

pub(super) fn visit(content: &str, data: Data, mut emit: impl FnMut(usize, &str)) {
    let mut in_block = false;
    let mut row = String::new();
    for (index, raw) in content.split_inclusive('\n').enumerate() {
        let (body, newline) = match raw.strip_suffix('\n') {
            Some(body) => (body.strip_suffix('\r').unwrap_or(body), "\n"),
            None => (raw, ""),
        };
        let starts_in_block = in_block;
        in_block = data.comments && ends_in_block_comment(body, data, in_block);
        let mut kept = body;
        if !starts_in_block {
            kept = kept.trim_start_matches([' ', '\t']);
        }
        if !in_block {
            kept = kept.trim_end_matches([' ', '\t']);
        }
        if kept.is_empty() && !starts_in_block {
            continue;
        }
        row.clear();
        row.push_str(kept);
        row.push_str(newline);
        emit(index + 1, &row);
    }
}
