//! Self-contained, non-recursive HTML5 subset tokenizer and arena DOM builder.

use super::PARSE_CHUNK_BYTES;
use super::dom::{Data, Node};
use super::entities::normalize_and_decode;

/// Parse `source` into a DOM node arena, polling `stop` once per
/// `PARSE_CHUNK_BYTES` window. Returns `None` if `stop` returns `true`.
pub(super) fn parse(source: &str, stop: &dyn Fn() -> bool) -> Option<Vec<Node>> {
    let mut parser = Parser {
        source,
        bytes: source.as_bytes(),
        pos: 0,
        next_stop_at: 0,
        nodes: vec![Node {
            parent: None,
            children: Vec::new(),
            data: Data::Document,
        }],
        open: vec![0],
    };
    parser.run(stop)?;
    Some(parser.nodes)
}

struct Parser<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
    next_stop_at: usize,
    nodes: Vec<Node>,
    open: Vec<usize>,
}

enum RawKind {
    /// Rawtext: no entity decoding (`script`, `style`, `xmp`, `iframe`, `noembed`, `noframes`, `noscript`).
    RawText,
    /// RCDATA: decode entities (`title`, `textarea`).
    RcData,
}

impl<'a> Parser<'a> {
    fn poll_stop(&mut self, at: usize, stop: &dyn Fn() -> bool) -> bool {
        if at >= self.next_stop_at {
            if stop() {
                return true;
            }
            self.next_stop_at = at.saturating_add(PARSE_CHUNK_BYTES);
        }
        false
    }

    fn run(&mut self, stop: &dyn Fn() -> bool) -> Option<()> {
        while self.pos < self.bytes.len() {
            if self.poll_stop(self.pos, stop) {
                return None;
            }
            if self.bytes.get(self.pos) != Some(&b'<') {
                self.consume_text(stop)?;
                continue;
            }
            self.consume_markup(stop)?;
        }
        Some(())
    }

    fn consume_text(&mut self, stop: &dyn Fn() -> bool) -> Option<()> {
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b == b'<' {
                break;
            }
            if self.poll_stop(self.pos, stop) {
                return None;
            }
            self.pos += 1;
        }
        if let Some(raw) = self.source.get(start..self.pos) {
            let decoded = normalize_and_decode(raw, true, false);
            self.append_text(&decoded);
        }
        Some(())
    }

    fn consume_markup(&mut self, stop: &dyn Fn() -> bool) -> Option<()> {
        let after_lt = self.pos + 1;
        let Some(&next) = self.bytes.get(after_lt) else {
            // Trailing `<` at EOF.
            self.pos += 1;
            self.append_text("<");
            return Some(());
        };

        if next == b'!' {
            self.consume_bang(stop)?;
            return Some(());
        }

        if next == b'?' {
            self.pos = after_lt + 1;
            self.skip_until_gt(stop)?;
            return Some(());
        }

        if next == b'/' {
            self.consume_end_tag(stop)?;
            return Some(());
        }

        if next.is_ascii_alphabetic() {
            self.consume_start_tag(stop)?;
            return Some(());
        }

        // Not a valid tag opener (e.g. `<3` or `< a`): emit literal `<`.
        self.pos += 1;
        self.append_text("<");
        Some(())
    }

    fn consume_bang(&mut self, stop: &dyn Fn() -> bool) -> Option<()> {
        // Comment: `<!-- ... -->` (with HTML5 `<!-->` and `<!--->`).
        if self.bytes.get(self.pos..self.pos + 4) == Some(b"<!--") {
            self.pos += 4;
            if self.bytes.get(self.pos) == Some(&b'>') {
                self.pos += 1;
                return Some(());
            }
            if self.bytes.get(self.pos..self.pos + 2) == Some(b"->") {
                self.pos += 2;
                return Some(());
            }
            while self.pos < self.bytes.len() {
                if self.poll_stop(self.pos, stop) {
                    return None;
                }
                if self.bytes.get(self.pos..self.pos + 3) == Some(b"-->") {
                    self.pos += 3;
                    return Some(());
                }
                self.pos += 1;
            }
            return Some(());
        }

        // CDATA: case-sensitive `<![CDATA[ ... ]]>` only inside foreign content (`<svg>`/`<math>`).
        // Outside foreign content (or wrong-case `<![cdata[`), HTML5 §13.2.5.42 treats it as a bogus comment to `>`.
        if self.in_foreign_content() && self.bytes.get(self.pos..self.pos + 9) == Some(b"<![CDATA[")
        {
            self.pos += 9;
            let start = self.pos;
            let mut end = self.bytes.len();
            while self.pos < self.bytes.len() {
                if self.poll_stop(self.pos, stop) {
                    return None;
                }
                if self.bytes.get(self.pos..self.pos + 3) == Some(b"]]>") {
                    end = self.pos;
                    self.pos += 3;
                    break;
                }
                self.pos += 1;
            }
            if let Some(raw) = self.source.get(start..end) {
                let text = normalize_and_decode(raw, false, false);
                self.append_text(&text);
            }
            return Some(());
        }

        // Doctype or bogus declaration: skip to `>`.
        self.pos += 2;
        self.skip_until_gt(stop)
    }

    fn skip_until_gt(&mut self, stop: &dyn Fn() -> bool) -> Option<()> {
        while let Some(&b) = self.bytes.get(self.pos) {
            if self.poll_stop(self.pos, stop) {
                return None;
            }
            self.pos += 1;
            if b == b'>' {
                break;
            }
        }
        Some(())
    }

    fn consume_end_tag(&mut self, stop: &dyn Fn() -> bool) -> Option<()> {
        let name_start = self.pos + 2;
        let Some(&first) = self.bytes.get(name_start) else {
            // `</` at EOF.
            self.pos = self.bytes.len();
            self.append_text("</");
            return Some(());
        };
        if first == b'>' {
            // Empty end tag `</>`.
            self.pos = name_start + 1;
            return Some(());
        }
        if !first.is_ascii_alphabetic() {
            // Bogus comment `</...>` per HTML5.
            self.pos = name_start;
            return self.skip_until_gt(stop);
        }

        self.pos = name_start;
        while let Some(&b) = self.bytes.get(self.pos) {
            if is_ascii_whitespace(b) || b == b'/' || b == b'>' {
                break;
            }
            self.pos += 1;
        }
        let name = self
            .source
            .get(name_start..self.pos)
            .unwrap_or("")
            .to_ascii_lowercase();

        let mut closed = false;
        while let Some(&b) = self.bytes.get(self.pos) {
            if self.poll_stop(self.pos, stop) {
                return None;
            }
            self.pos += 1;
            if b == b'>' {
                closed = true;
                break;
            }
        }
        if closed {
            self.handle_end_tag(&name);
        }
        Some(())
    }

    fn consume_start_tag(&mut self, stop: &dyn Fn() -> bool) -> Option<()> {
        let name_start = self.pos + 1;
        self.pos = name_start;
        while let Some(&b) = self.bytes.get(self.pos) {
            if is_ascii_whitespace(b) || b == b'/' || b == b'>' {
                break;
            }
            self.pos += 1;
        }
        let name = self
            .source
            .get(name_start..self.pos)
            .unwrap_or("")
            .to_ascii_lowercase();

        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;
        let mut closed = false;

        loop {
            self.skip_ascii_whitespace();
            let Some(&b) = self.bytes.get(self.pos) else {
                break;
            };
            if self.poll_stop(self.pos, stop) {
                return None;
            }
            if b == b'>' {
                self.pos += 1;
                closed = true;
                break;
            }
            if b == b'/' {
                self.pos += 1;
                if self.bytes.get(self.pos) == Some(&b'>') {
                    self.pos += 1;
                    self_closing = true;
                    closed = true;
                    break;
                }
                continue;
            }

            // Attribute name.
            let attr_start = self.pos;
            while let Some(&ab) = self.bytes.get(self.pos) {
                if is_ascii_whitespace(ab) || ab == b'=' || ab == b'/' || ab == b'>' {
                    break;
                }
                self.pos += 1;
            }
            let attr_name = self
                .source
                .get(attr_start..self.pos)
                .unwrap_or("")
                .to_ascii_lowercase();

            self.skip_ascii_whitespace();
            let attr_value = if self.bytes.get(self.pos) == Some(&b'=') {
                self.pos += 1;
                self.skip_ascii_whitespace();
                self.consume_attr_value(stop)?
            } else {
                String::new()
            };

            if !attr_name.is_empty() && !attrs.iter().any(|(k, _)| k == &attr_name) {
                attrs.push((attr_name, attr_value));
            }
        }

        if !closed {
            // Unterminated start tag at EOF: discarded per HTML5.
            return Some(());
        }

        let raw_kind = raw_element_kind(&name);
        let pushed = self.handle_start_tag(name.clone(), attrs, self_closing);

        if pushed && let Some(kind) = raw_kind {
            self.consume_raw_element(&name, kind, stop)?;
        }

        Some(())
    }

    fn consume_attr_value(&mut self, stop: &dyn Fn() -> bool) -> Option<String> {
        let Some(&quote) = self.bytes.get(self.pos) else {
            return Some(String::new());
        };
        if quote == b'"' || quote == b'\'' {
            self.pos += 1;
            let start = self.pos;
            while let Some(&b) = self.bytes.get(self.pos) {
                if b == quote {
                    break;
                }
                if self.poll_stop(self.pos, stop) {
                    return None;
                }
                self.pos += 1;
            }
            let raw = self.source.get(start..self.pos).unwrap_or("");
            if self.bytes.get(self.pos) == Some(&quote) {
                self.pos += 1;
            }
            return Some(normalize_and_decode(raw, true, true));
        }

        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if is_ascii_whitespace(b) || b == b'>' {
                break;
            }
            if self.poll_stop(self.pos, stop) {
                return None;
            }
            self.pos += 1;
        }
        let raw = self.source.get(start..self.pos).unwrap_or("");
        Some(normalize_and_decode(raw, true, true))
    }

    fn consume_raw_element(
        &mut self,
        tag: &str,
        kind: RawKind,
        stop: &dyn Fn() -> bool,
    ) -> Option<()> {
        let content_start = self.pos;
        let tag_bytes = tag.as_bytes();
        let mut found_end = false;

        while self.pos < self.bytes.len() {
            if self.poll_stop(self.pos, stop) {
                return None;
            }
            if self.bytes.get(self.pos) == Some(&b'<')
                && self.bytes.get(self.pos + 1) == Some(&b'/')
                && self
                    .bytes
                    .get(self.pos + 2..self.pos + 2 + tag_bytes.len())
                    .is_some_and(|candidate| candidate.eq_ignore_ascii_case(tag_bytes))
                && self
                    .bytes
                    .get(self.pos + 2 + tag_bytes.len())
                    .is_some_and(|&after| {
                        is_ascii_whitespace(after) || after == b'/' || after == b'>'
                    })
            {
                found_end = true;
                break;
            }
            self.pos += 1;
        }

        if let Some(raw) = self.source.get(content_start..self.pos) {
            let decode_refs = matches!(kind, RawKind::RcData);
            let text = normalize_and_decode(raw, decode_refs, false);
            self.append_text(&text);
        }

        if found_end {
            self.pos += 2 + tag_bytes.len();
            self.skip_until_gt(stop)?;
            self.handle_end_tag(tag);
        }
        Some(())
    }

    fn skip_ascii_whitespace(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if !is_ascii_whitespace(b) {
                break;
            }
            self.pos += 1;
        }
    }

    // --- Tree builder ---

    fn push_node(&mut self, data: Data) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            parent: None,
            children: Vec::new(),
            data,
        });
        id
    }

    fn element_name(&self, id: usize) -> &str {
        match self.nodes.get(id).map(|node| &node.data) {
            Some(Data::Element { name, .. }) => name.as_str(),
            _ => "",
        }
    }

    fn in_foreign_content(&self) -> bool {
        for &id in self.open.iter().rev() {
            match self.element_name(id) {
                "svg" | "math" => return true,
                "foreignobject" | "desc" | "title" | "body" | "html" | "template" => return false,
                _ => {}
            }
        }
        false
    }

    fn current_parent(&self) -> usize {
        let top = self.open.last().copied().unwrap_or(0);
        match self.nodes.get(top).map(|node| &node.data) {
            Some(Data::Element {
                contents: Some(fragment),
                ..
            }) => *fragment,
            _ => top,
        }
    }

    fn append_element(&mut self, name: String, attrs: Vec<(String, String)>) -> usize {
        let contents = (name == "template").then(|| self.push_node(Data::Document));
        let id = self.push_node(Data::Element {
            name,
            attrs,
            contents,
        });
        let parent = self.current_parent();
        if let Some(parent_node) = self.nodes.get_mut(parent) {
            parent_node.children.push(id);
        }
        if let Some(child_node) = self.nodes.get_mut(id) {
            child_node.parent = Some(parent);
        }
        id
    }

    fn append_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        // Non-whitespace text implicitly closes an open `<head>`.
        if self.open.last().copied().map(|id| self.element_name(id)) == Some("head")
            && text.bytes().any(|b| !is_ascii_whitespace(b))
        {
            self.open.pop();
        }
        let parent = self.current_parent();
        if let Some(last_child) = self
            .nodes
            .get(parent)
            .and_then(|node| node.children.last().copied())
            && let Some(Data::Text(existing)) = self.nodes.get_mut(last_child).map(|n| &mut n.data)
        {
            existing.push_str(text);
            return;
        }
        let id = self.push_node(Data::Text(text.to_owned()));
        if let Some(parent_node) = self.nodes.get_mut(parent) {
            parent_node.children.push(id);
        }
        if let Some(child_node) = self.nodes.get_mut(id) {
            child_node.parent = Some(parent);
        }
    }

    /// Returns `true` if the new element was pushed onto `self.open`.
    fn handle_start_tag(
        &mut self,
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    ) -> bool {
        // Implicitly close `<head>` when a non-metadata element opens.
        if self.open.last().copied().map(|id| self.element_name(id)) == Some("head")
            && !is_head_element(&name)
        {
            self.open.pop();
        }

        // Implicit `<p>` close in button scope.
        if closes_p(&name) {
            self.close_p_in_button_scope();
        }

        // Heading implicit close.
        if is_heading(&name)
            && self
                .open
                .last()
                .copied()
                .is_some_and(|id| is_heading(self.element_name(id)))
        {
            self.open.pop();
        }

        // List item implicit close.
        if name == "li" {
            self.close_in_scope(
                &["li"],
                &[
                    "ul", "ol", "menu", "template", "table", "td", "th", "caption", "html",
                ],
            );
        }

        // Definition list implicit close.
        if name == "dt" || name == "dd" {
            self.close_in_scope(
                &["dt", "dd"],
                &["dl", "template", "table", "td", "th", "caption", "html"],
            );
        }

        // Table implicit structure rules.
        self.apply_table_rules(&name);

        let foreign_self_close =
            self_closing && (name == "svg" || name == "math" || self.in_foreign_content());
        let void = is_void(&name);
        let id = self.append_element(name, attrs);
        if void || foreign_self_close {
            false
        } else {
            self.open.push(id);
            true
        }
    }

    #[cfg_attr(
        octocode_clippy_ratchet,
        expect(
            clippy::disallowed_methods,
            reason = "Only the stack of open element IDs shrinks. The DOM arena retains every node, its text and its children."
        )
    )]
    fn close_from(&mut self, index: usize) {
        self.open.truncate(index);
    }

    fn close_p_in_button_scope(&mut self) {
        for idx in (1..self.open.len()).rev() {
            let Some(&id) = self.open.get(idx) else {
                break;
            };
            let open_name = self.element_name(id);
            if open_name == "p" {
                self.close_from(idx);
                return;
            }
            if is_button_scope_boundary(open_name) {
                return;
            }
        }
    }

    fn close_in_scope(&mut self, targets: &[&str], boundaries: &[&str]) {
        for idx in (1..self.open.len()).rev() {
            let Some(&id) = self.open.get(idx) else {
                break;
            };
            let open_name = self.element_name(id);
            if targets.contains(&open_name) {
                self.close_from(idx);
                return;
            }
            if boundaries.contains(&open_name) {
                return;
            }
        }
    }

    fn apply_table_rules(&mut self, name: &str) {
        match name {
            "tbody" | "thead" | "tfoot" => {
                for idx in (1..self.open.len()).rev() {
                    let Some(&id) = self.open.get(idx) else {
                        break;
                    };
                    match self.element_name(id) {
                        "table" => {
                            self.close_from(idx + 1);
                            return;
                        }
                        "template" | "html" => return,
                        _ => {}
                    }
                }
            }
            "tr" => {
                for idx in (1..self.open.len()).rev() {
                    let Some(&id) = self.open.get(idx) else {
                        break;
                    };
                    match self.element_name(id) {
                        "tbody" | "thead" | "tfoot" => {
                            self.close_from(idx + 1);
                            return;
                        }
                        "table" => {
                            self.close_from(idx + 1);
                            let tbody = self.append_element("tbody".into(), Vec::new());
                            self.open.push(tbody);
                            return;
                        }
                        "template" | "html" => return,
                        _ => {}
                    }
                }
            }
            "td" | "th" => {
                for idx in (1..self.open.len()).rev() {
                    let Some(&id) = self.open.get(idx) else {
                        break;
                    };
                    match self.element_name(id) {
                        "tr" => {
                            self.close_from(idx + 1);
                            return;
                        }
                        "tbody" | "thead" | "tfoot" => {
                            self.close_from(idx + 1);
                            let tr = self.append_element("tr".into(), Vec::new());
                            self.open.push(tr);
                            return;
                        }
                        "table" => {
                            self.close_from(idx + 1);
                            let tbody = self.append_element("tbody".into(), Vec::new());
                            self.open.push(tbody);
                            let tr = self.append_element("tr".into(), Vec::new());
                            self.open.push(tr);
                            return;
                        }
                        "template" | "html" => return,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_end_tag(&mut self, name: &str) {
        let is_table_part = matches!(
            name,
            "table" | "tbody" | "thead" | "tfoot" | "tr" | "td" | "th" | "caption"
        );
        for idx in (1..self.open.len()).rev() {
            let Some(&id) = self.open.get(idx) else {
                break;
            };
            let open_name = self.element_name(id);
            if open_name == name || (is_heading(name) && is_heading(open_name)) {
                self.close_from(idx);
                return;
            }
            if matches!(open_name, "template" | "html") {
                return;
            }
            if is_table_part {
                if open_name == "table" {
                    return;
                }
            } else if matches!(open_name, "table" | "td" | "th" | "caption") {
                return;
            }
        }
    }
}

fn is_ascii_whitespace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn raw_element_kind(name: &str) -> Option<RawKind> {
    match name {
        "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript" => {
            Some(RawKind::RawText)
        }
        "title" | "textarea" => Some(RawKind::RcData),
        _ => None,
    }
}

fn is_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn is_head_element(name: &str) -> bool {
    matches!(
        name,
        "base"
            | "basefont"
            | "bgsound"
            | "link"
            | "meta"
            | "noframes"
            | "noscript"
            | "script"
            | "style"
            | "template"
            | "title"
    )
}

fn closes_p(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "details"
            | "dialog"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hgroup"
            | "hr"
            | "main"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "search"
            | "section"
            | "table"
            | "ul"
    )
}

fn is_button_scope_boundary(name: &str) -> bool {
    matches!(
        name,
        "applet"
            | "caption"
            | "html"
            | "table"
            | "td"
            | "th"
            | "marquee"
            | "object"
            | "template"
            | "button"
    )
}
