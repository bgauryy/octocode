//! JSON with comments edits preserve every byte outside the changed members.
use serde_json::Value;
use std::collections::BTreeSet;
#[derive(Debug)]
struct Member {
    key: String,
    start: usize,
    end: usize,
    comma: Option<usize>,
    node: Node,
}
#[derive(Debug)]
struct Node {
    start: usize,
    end: usize,
    members: Option<Vec<Member>>,
}
struct Parser<'a> {
    text: &'a str,
    pos: usize,
}
const ERROR: &str = "Configuration must be valid JSON with comments and unique object keys.";

/// Why parsing or editing a JSONC configuration document failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JsonEditError {
    InvalidJsonc,
    NotObject,
    ParentNotObject,
    EmptyPath,
}

impl JsonEditError {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidJsonc => ERROR,
            Self::NotObject => "Configuration must be an object.",
            Self::ParentNotObject => "Setting parent must be an object.",
            Self::EmptyPath => "Setting path cannot be empty.",
        }
    }
}

impl std::fmt::Display for JsonEditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for JsonEditError {}

impl From<JsonEditError> for String {
    fn from(error: JsonEditError) -> Self {
        error.as_str().to_owned()
    }
}

impl Parser<'_> {
    fn skip(&mut self) -> Result<(), JsonEditError> {
        loop {
            while self
                .text
                .as_bytes()
                .get(self.pos)
                .is_some_and(u8::is_ascii_whitespace)
            {
                self.pos += 1;
            }
            let tail = self.text.get(self.pos..).unwrap_or_default();
            if tail.starts_with("//") {
                while self.pos < self.text.len() && self.text.as_bytes()[self.pos] != b'\n' {
                    self.pos += 1;
                }
            } else if let Some(after_open) = tail.strip_prefix("/*") {
                let end = after_open.find("*/").ok_or(JsonEditError::InvalidJsonc)?;
                self.pos += end + 4;
            } else {
                return Ok(());
            }
        }
    }
    fn string(&mut self) -> Result<String, JsonEditError> {
        let start = self.pos;
        if self.text.as_bytes().get(self.pos) != Some(&b'"') {
            return Err(JsonEditError::InvalidJsonc);
        }
        self.pos += 1;
        loop {
            match self.text.as_bytes().get(self.pos) {
                Some(b'\\') => self.pos += 2,
                Some(b'"') => {
                    self.pos += 1;
                    let slice = self
                        .text
                        .get(start..self.pos)
                        .ok_or(JsonEditError::InvalidJsonc)?;
                    return serde_json::from_str(slice).map_err(|_| JsonEditError::InvalidJsonc);
                }
                Some(_) => self.pos += 1,
                None => return Err(JsonEditError::InvalidJsonc),
            }
        }
    }
    fn node(&mut self, depth: usize) -> Result<Node, JsonEditError> {
        if depth > 128 {
            return Err(JsonEditError::InvalidJsonc);
        }
        self.skip()?;
        let start = self.pos;
        let mut members = None;
        match self.text.as_bytes().get(self.pos) {
            Some(b'{') => {
                self.pos += 1;
                self.skip()?;
                let mut found = BTreeSet::new();
                let mut entries = vec![];
                while self.text.as_bytes().get(self.pos) != Some(&b'}') {
                    let member_start = self.pos;
                    let key = self.string()?;
                    if !found.insert(key.clone()) {
                        return Err(JsonEditError::InvalidJsonc);
                    }
                    self.skip()?;
                    if self.text.as_bytes().get(self.pos) != Some(&b':') {
                        return Err(JsonEditError::InvalidJsonc);
                    }
                    self.pos += 1;
                    let node = self.node(depth + 1)?;
                    let end = self.pos;
                    self.skip()?;
                    let comma = if self.text.as_bytes().get(self.pos) == Some(&b',') {
                        let p = self.pos;
                        self.pos += 1;
                        Some(p)
                    } else {
                        None
                    };
                    entries.push(Member {
                        key,
                        start: member_start,
                        end,
                        comma,
                        node,
                    });
                    self.skip()?;
                    if comma.is_none() && self.text.as_bytes().get(self.pos) != Some(&b'}') {
                        return Err(JsonEditError::InvalidJsonc);
                    }
                }
                self.pos += 1;
                members = Some(entries);
            }
            Some(b'[') => {
                self.pos += 1;
                self.skip()?;
                while self.text.as_bytes().get(self.pos) != Some(&b']') {
                    self.node(depth + 1)?;
                    self.skip()?;
                    match self.text.as_bytes().get(self.pos) {
                        Some(b',') => {
                            self.pos += 1;
                            self.skip()?;
                        }
                        Some(b']') => (),
                        _ => return Err(JsonEditError::InvalidJsonc),
                    }
                }
                self.pos += 1;
            }
            Some(b'"') => {
                self.string()?;
            }
            Some(_) => {
                while self.text.as_bytes().get(self.pos).is_some_and(|b| {
                    !b.is_ascii_whitespace() && !matches!(b, b',' | b'}' | b']' | b'/')
                }) {
                    self.pos += 1;
                }
                if self.pos == start
                    || self
                        .text
                        .get(start..self.pos)
                        .is_none_or(|slice| serde_json::from_str::<Value>(slice).is_err())
                {
                    return Err(JsonEditError::InvalidJsonc);
                }
            }
            None => return Err(JsonEditError::InvalidJsonc),
        }
        Ok(Node {
            start,
            end: self.pos,
            members,
        })
    }
}
fn tree(text: &str) -> Result<Node, JsonEditError> {
    let mut p = Parser { text, pos: 0 };
    let n = p.node(0)?;
    p.skip()?;
    if p.pos != text.len() {
        return Err(JsonEditError::InvalidJsonc);
    }
    Ok(n)
}
fn value(text: &str, n: &Node) -> Result<Value, JsonEditError> {
    // The existing loader owns JSONC syntax; the span parser adds duplicate checks.
    if n.members.is_some() {
        let loaded = super::load_config(&super::FileInput::Read {
            path: std::path::PathBuf::new(),
            text: text.into(),
        });
        loaded.config.ok_or(JsonEditError::InvalidJsonc)
    } else {
        Err(JsonEditError::NotObject)
    }
}
pub fn parse_config_json(text: &str) -> Result<Value, JsonEditError> {
    if text.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    value(text, &tree(text)?)
}
fn apply(
    text: &str,
    node: &Node,
    path: &[&str],
    replacement: Option<&Value>,
) -> Result<String, JsonEditError> {
    let members = node
        .members
        .as_ref()
        .ok_or(JsonEditError::ParentNotObject)?;
    let key = path.first().ok_or(JsonEditError::EmptyPath)?;
    if let Some((index, member)) = members.iter().enumerate().find(|(_, m)| m.key == *key) {
        if path.len() > 1 {
            return apply(text, &member.node, &path[1..], replacement);
        }
        let mut out = text.to_owned();
        if let Some(v) = replacement {
            out.replace_range(
                member.node.start..member.node.end,
                &serde_json::to_string(v).map_err(|_| JsonEditError::InvalidJsonc)?,
            );
        } else {
            // Remove punctuation independently to retain comments between members.
            if let Some(comma) = member.comma {
                out.replace_range(comma..comma + 1, "");
            }
            out.replace_range(member.start..member.end, "");
            if member.comma.is_none()
                && index > 0
                && let Some(comma) = members[index - 1].comma
            {
                out.replace_range(comma..comma + 1, "");
            }
        }
        Ok(out)
    } else if let Some(v) = replacement {
        let mut nested = v.clone();
        for part in path[1..].iter().rev() {
            nested = serde_json::json!({*part:nested});
        }
        let property = format!(
            "\n  {}: {}\n",
            serde_json::to_string(key).map_err(|_| JsonEditError::InvalidJsonc)?,
            serde_json::to_string(&nested).map_err(|_| JsonEditError::InvalidJsonc)?
        );
        let mut out = text.to_owned();
        out.insert_str(node.end - 1, &property);
        if let Some(last) = members.last()
            && last.comma.is_none()
        {
            out.insert(last.end, ',');
        }
        Ok(out)
    } else {
        Ok(text.into())
    }
}
pub fn edit_config_json(
    text: &str,
    path: &[&str],
    replacement: Option<&Value>,
) -> Result<String, JsonEditError> {
    let text = if text.trim().is_empty() { "{}" } else { text };
    let node = tree(text)?;
    value(text, &node)?;
    let out = apply(text, &node, path, replacement)?;
    parse_config_json(&out)?;
    Ok(out)
}
#[cfg(test)]
mod tests;
