//! ACP `diff` content for applied `edit` / `write` calls, built from text the turn already saw:
//! complete `read` pages at a revision give the pre-image, so a diff costs no extra editor call.
use std::fmt::Write as _;

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

/// Above this many bytes of old plus new text a card gets a one-hunk excerpt instead.
pub(in crate::agent) const MAX_DIFF_BYTES: usize = 256 * 1024;
const CONTEXT_LINES: usize = 3;

struct Seen {
    revision: String,
    text: String,
    /// The next 1-based line a contiguous `read` page must start at; `None` once complete.
    next: Option<u64>,
}

/// File texts observed in this turn, keyed by workspace path.
#[derive(Default)]
pub(in crate::agent) struct Texts(BTreeMap<String, Seen>);

impl Texts {
    /// Records a `read` result page (`[{metadata}, {text}]`); contiguous pages build the file.
    pub(in crate::agent) fn observe_read(&mut self, result: &Value) {
        let Some(meta) = result["content"][0]["text"]
            .as_str()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        else {
            return;
        };
        let (Some(path), Some(revision), Some(line), Some(text)) = (
            meta["path"].as_str(),
            meta["revision"].as_str(),
            meta["line"].as_u64(),
            result["content"][1]["text"].as_str(),
        ) else {
            return;
        };
        let next = meta["nextLine"].as_u64();
        if line == 1 {
            self.0.insert(
                path.to_owned(),
                Seen {
                    revision: revision.to_owned(),
                    text: text.to_owned(),
                    next,
                },
            );
        } else if let Some(seen) = self.0.get_mut(path)
            && seen.revision == revision
            && seen.next == Some(line)
            && seen.text.len() <= MAX_DIFF_BYTES
        {
            seen.text.push_str(text);
            seen.next = next;
        }
    }

    fn full(&self, path: &str, revision: Option<&str>) -> Option<&str> {
        let seen = self.0.get(path)?;
        (seen.next.is_none() && Some(seen.revision.as_str()) == revision)
            .then_some(seen.text.as_str())
    }

    /// Remembers the full text at `revision`, or forgets the path when the text is unknown.
    fn record(&mut self, path: &str, revision: Option<String>, text: String) {
        match revision {
            Some(revision) => {
                self.0.insert(
                    path.to_owned(),
                    Seen {
                        revision,
                        text,
                        next: None,
                    },
                );
            }
            None => {
                self.0.remove(path);
            }
        }
    }
}

fn new_revision(result: &Value) -> Option<String> {
    result["content"]
        .as_array()?
        .iter()
        .filter_map(|part| part["text"].as_str())
        .find_map(|text| {
            let rest = &text[text.find("revision=")? + "revision=".len()..];
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            Some(rest[..end].to_owned())
        })
}

/// Content items for a completed `edit` (`replace`) or `write`, or `None` when the old text is
/// unknown (an overwrite whose pre-image this turn never read in full).
pub(in crate::agent) fn applied(
    name: &str,
    args: &Value,
    result: &Value,
    cwd: &str,
    texts: &mut Texts,
) -> Option<Vec<Value>> {
    let raw = args["path"].as_str()?;
    // Reads report root-relative paths; an absolute edit path inside the root is the same file.
    let path = Path::new(raw)
        .strip_prefix(cwd)
        .ok()
        .and_then(|rest| crate::paths::normalize_relative(&rest.to_string_lossy()).ok())
        .unwrap_or_else(|| {
            crate::paths::normalize_relative(raw).unwrap_or_else(|_| raw.to_owned())
        });
    let path = path.as_str();
    let expected = args["expectedRevision"].as_str();
    let revision = new_revision(result);
    // `whole`: `new` is the complete file text after the call, so it seeds the next diff.
    let (old, new, whole) = match name {
        "edit" => {
            let (old_text, new_text) = (args["oldText"].as_str()?, args["newText"].as_str()?);
            match texts.full(path, expected) {
                Some(full) => {
                    let after = full.replacen(old_text, new_text, 1);
                    (Some(full.to_owned()), after, true)
                }
                None => (Some(old_text.to_owned()), new_text.to_owned(), false),
            }
        }
        "write" => {
            let content = args["content"].as_str()?.to_owned();
            let old = if expected == Some(crate::window::ABSENT_REVISION) {
                None
            } else {
                Some(texts.full(path, expected)?.to_owned())
            };
            (old, content, true)
        }
        _ => return None,
    };
    texts.record(path, revision.filter(|_| whole), new.clone());
    let abs = Path::new(cwd).join(path).to_string_lossy().into_owned();
    Some(vec![item(&abs, old.as_deref(), &new)])
}

fn item(path: &str, old: Option<&str>, new: &str) -> Value {
    let old_len = old.map_or(0, str::len);
    if old_len + new.len() <= MAX_DIFF_BYTES {
        return json!({"type":"diff","path":path,"oldText":old,"newText":new});
    }
    let note = format!(
        "\nFull diff not shown: {old_len} bytes before, {} bytes after.",
        new.len()
    );
    json!({"type":"content","content":{"type":"text","text":format!("{}{note}", excerpt(old.unwrap_or_default(), new))}})
}

/// One unified hunk around the changed region (common leading and trailing lines trimmed),
/// itself bounded to [`MAX_DIFF_BYTES`].
fn excerpt(old: &str, new: &str) -> String {
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let from = head.saturating_sub(CONTEXT_LINES);
    let (a_end, b_end) = (a.len() - tail, b.len() - tail);
    let a_ctx = (a_end + CONTEXT_LINES).min(a.len());
    let mut out = format!(
        "@@ -{},{} +{},{} @@\n",
        from + 1,
        a_ctx - from,
        from + 1,
        (b_end + CONTEXT_LINES).min(b.len()) - from
    );
    let lines = a[from..head]
        .iter()
        .map(|l| (' ', *l))
        .chain(a[head..a_end].iter().map(|l| ('-', *l)))
        .chain(b[head..b_end].iter().map(|l| ('+', *l)))
        .chain(a[a_end..a_ctx].iter().map(|l| (' ', *l)));
    let mut omitted = 0usize;
    for (mark, line) in lines {
        if out.len() + line.len() + 2 > MAX_DIFF_BYTES {
            omitted += 1;
            continue;
        }
        out.push(mark);
        out.push_str(line.strip_suffix('\n').unwrap_or(line));
        out.push('\n');
    }
    if omitted > 0 {
        let _ = writeln!(out, "… {omitted} more changed lines");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(path: &str, text: &str, line: u64, next: Option<u64>) -> Value {
        let revision = crate::window::file_revision(b"v0\nkeep\n");
        let mut meta = json!({"path":path,"line":line,"revision":revision});
        if let Some(next) = next {
            meta["nextLine"] = json!(next);
        }
        json!({"content":[{"type":"text","text":meta.to_string()},{"type":"text","text":text}]})
    }

    fn saved(revision: &str) -> Value {
        json!({"content":[{"type":"text","text":format!("Edited a.rs. revision={revision}")}]})
    }

    #[test]
    fn a_read_file_gives_whole_file_diffs_that_chain_across_edits_and_writes() {
        let mut texts = Texts::default();
        texts.observe_read(&page("a.rs", "v0\n", 1, Some(2)));
        texts.observe_read(&page("a.rs", "keep\n", 2, None));
        let rev0 = crate::window::file_revision(b"v0\nkeep\n");
        let edit = json!({"path":"a.rs","oldText":"v0","newText":"v1","expectedRevision":rev0});
        let items = applied("edit", &edit, &saved("r1"), "/ws", &mut texts).unwrap();
        assert_eq!(
            items[0],
            json!({"type":"diff","path":"/ws/a.rs","oldText":"v0\nkeep\n","newText":"v1\nkeep\n"})
        );
        let write = json!({"path":"a.rs","content":"v2\n","expectedRevision":"r1"});
        let items = applied("write", &write, &saved("r2"), "/ws", &mut texts).unwrap();
        assert_eq!(items[0]["oldText"], "v1\nkeep\n");
        assert_eq!(items[0]["newText"], "v2\n");
    }

    #[test]
    fn unknown_pre_images_fall_back_to_the_edit_region_or_no_diff() {
        let mut texts = Texts::default();
        let edit = json!({"path":"b.rs","oldText":"x","newText":"y","expectedRevision":"r0"});
        let items = applied("edit", &edit, &saved("r1"), "/ws", &mut texts).unwrap();
        assert_eq!(items[0]["oldText"], "x");
        let created = json!({"path":"c.rs","content":"new\n","expectedRevision":"absent"});
        let items = applied("write", &created, &saved("r1"), "/ws", &mut texts).unwrap();
        assert!(items[0]["oldText"].is_null());
        let overwrite = json!({"path":"d.rs","content":"z","expectedRevision":"never-read"});
        assert!(applied("write", &overwrite, &saved("r1"), "/ws", &mut texts).is_none());
    }

    #[test]
    fn oversized_changes_send_a_bounded_hunk_and_name_the_full_size() {
        let body = "same line\n".repeat(MAX_DIFF_BYTES / 10);
        let old = format!("{body}old tail\n");
        let new = format!("{body}new tail\n");
        let item = item("/ws/big.txt", Some(&old), &new);
        assert_eq!(item["type"], "content");
        let text = item["content"]["text"].as_str().unwrap();
        assert!(text.len() < MAX_DIFF_BYTES);
        assert!(text.contains("-old tail\n+new tail\n"));
        assert!(text.contains(&format!("{} bytes before", old.len())));
    }
}
