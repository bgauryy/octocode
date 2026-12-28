//! The provider seam of one history-item read: the transport and the scanner
//! that redacts every `body` GitHub returns, once, where it enters, then
//! keeps of it what a reader sees ([`crate::gh_shared::shown_body`]). Order is
//! redact -> show -> reduce (`matchString`) -> paginate: a filter, a preview
//! or a character window sees only the redacted, shown text, so a secret is
//! never shown in part by a window edge, a match never lands inside one, and
//! no view holds text a rendered body hides.
use super::SCAN_PATH;
use octocode_github::{GitHubTransport, ProviderError};
use octocode_providers::scan::sanitize_provider_text;
use octocode_runtime_base::security::scan::ContentScan;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

// Internal to a body as it moves through REST/GraphQL projection, filtering
// and pagination. Only the final page can say which bodies it actually shows.
const OMITTED: &str = "_omittedHtmlComments";

pub(super) fn carry_body_note(raw: &Value, row: &mut Value) {
    if raw.get(OMITTED) == Some(&Value::Bool(true)) {
        row[OMITTED] = Value::Bool(true);
    }
}

/// Consume every marker, including those after the first omission.
pub(super) fn take_body_notes(row: &mut Value) -> bool {
    fn take(value: &mut Value) -> bool {
        value
            .as_object_mut()
            .and_then(|fields| fields.remove(OMITTED))
            .is_some()
    }
    let mut omitted = take(row);
    for section in ["comments", "reviewComments", "reviews"] {
        for item in row
            .get_mut(section)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            omitted |= take(item);
        }
    }
    omitted
}

/// The row's decision on whether the text of a changed file is withheld, by
/// its path and a rename's previous path.
pub(super) type Withholds<'a> = &'a (dyn Fn(&str, Option<&str>) -> bool + Sync);

/// The transport of a read (reached through `Deref`) and its body scanner.
pub(crate) struct Source<'a> {
    transport: &'a GitHubTransport,
    scan: &'a (dyn ContentScan + Sync),
    redacted: AtomicUsize,
    /// Whether the row's policy withholds the text of a file by its names
    /// (`path`, a rename's `previous`); `None`: the default policy.
    withholds: Option<Withholds<'a>>,
}

impl std::ops::Deref for Source<'_> {
    type Target = GitHubTransport;
    fn deref(&self) -> &GitHubTransport {
        self.transport
    }
}

impl<'a> Source<'a> {
    pub(super) fn new(transport: &'a GitHubTransport, scan: &'a (dyn ContentScan + Sync)) -> Self {
        Self {
            transport,
            scan,
            redacted: AtomicUsize::new(0),
            withholds: None,
        }
    }

    /// This source with the row's own decision on which files' patches it
    /// shows: the call's unconditional credential denylist.
    pub(super) fn withholding(mut self, withholds: Withholds<'a>) -> Self {
        self.withholds = Some(withholds);
        self
    }

    /// Whether the patch of the changed file `file` (a REST file entry) is
    /// withheld: its name or a rename's old name is a credential file.
    fn withholds_patch(&self, file: &serde_json::Map<String, Value>) -> bool {
        let name = |key: &str| file.get(key).and_then(Value::as_str);
        let Some(path) = name("filename").or_else(|| name("path")) else {
            return false;
        };
        let previous = name("previous_filename");
        match self.withholds {
            Some(withholds) => withholds(path, previous),
            None => {
                octocode_runtime_base::policy::path::withheld_text_by_default(path, previous, None)
            }
        }
    }

    /// Placeholders this source put into bodies so far, on any page and in
    /// files a filter leaves out: whether the read's `redactedContent`
    /// warning counts the placeholders its page shows.
    pub(super) fn redacted(&self) -> usize {
        self.redacted.load(Ordering::Relaxed)
    }

    /// Every `body` string under `value` (an item, or a list of them) redacted
    /// whole, by the scanner that guards the response, then cut to what a
    /// reader sees of it ([`crate::gh_shared::shown_body::body`]), and every changed
    /// file's raw `patch` redacted as that file's text (its `filename` is the
    /// path, so the file's own rules apply) before any view numbers its lines:
    /// redaction reads source text, never formatted text.
    pub(super) fn redact_bodies(&self, value: &mut Value) -> Result<(), ProviderError> {
        match value {
            Value::Object(fields) => {
                // A credential file's patch is its text: it never enters, so
                // no later view, window or match can show it. The row keeps
                // its path, status and counts.
                // Also gate patchless REST files: fallback searches would
                // otherwise lead to a withheld path on either revision.
                let changed_file = fields.get("patch").is_some_and(Value::is_string)
                    || (fields.contains_key("filename") && fields.contains_key("sha"));
                if changed_file && self.withholds_patch(fields) {
                    fields.remove("patch");
                    fields.insert("withheld".to_owned(), Value::Bool(true));
                }
                let filename = fields
                    .get("filename")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let mut omitted = false;
                fields.remove(OMITTED);
                for (key, child) in fields.iter_mut() {
                    match child {
                        Value::String(text) if key == "body" => {
                            self.redact(text, SCAN_PATH)?;
                            let (shown, hidden) = crate::gh_shared::shown_body::render(text);
                            omitted = hidden;
                            if let std::borrow::Cow::Owned(shown) = shown {
                                *text = shown;
                            }
                        }
                        Value::String(text) if key == "patch" => {
                            self.redact(text, filename.as_deref().unwrap_or(SCAN_PATH))?;
                        }
                        Value::Object(_) | Value::Array(_) => self.redact_bodies(child)?,
                        _ => {}
                    }
                }
                if omitted {
                    fields.insert(OMITTED.into(), Value::Bool(true));
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.redact_bodies(item)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// `text`, the source text of `path`, redacted in place by the scanner
    /// that guards the response, with that path's rules; each placeholder it
    /// adds counts toward [`Self::redacted`].
    pub(super) fn redact(&self, text: &mut String, path: &str) -> Result<(), ProviderError> {
        let clean = sanitize_provider_text(self.scan, text, Path::new(path))?;
        if clean != *text {
            let added = octocode_runtime_base::security::placeholders(&clean)
                .saturating_sub(octocode_runtime_base::security::placeholders(text));
            self.redacted.fetch_add(added.max(1), Ordering::Relaxed);
            *text = clean;
        }
        Ok(())
    }

    /// Redacts `shown` together with an unshown `prefix` (ending on a line
    /// boundary) so multi-line secrets such as PEM key blocks whose header
    /// precedes `shown` are still hidden inside `shown`.
    pub(super) fn redact_tail(
        &self,
        prefix: &str,
        shown: &mut String,
        path: &str,
    ) -> Result<(), ProviderError> {
        if prefix.is_empty() || shown.is_empty() {
            return self.redact(shown, path);
        }
        let combined = format!("{prefix}{shown}");
        let clean_combined = sanitize_provider_text(self.scan, &combined, Path::new(path))?;
        if clean_combined == combined {
            return Ok(());
        }
        let clean_prefix = sanitize_provider_text(self.scan, prefix, Path::new(path))?;
        let clean_tail = if let Some(tail) = clean_combined.strip_prefix(&clean_prefix) {
            tail.to_owned()
        } else {
            let common_chars_bytes = clean_combined
                .char_indices()
                .zip(clean_prefix.char_indices())
                .take_while(|((i1, c1), (i2, c2))| i1 == i2 && c1 == c2)
                .last()
                .map_or(0, |((idx, ch), _)| idx + ch.len_utf8());
            let line_anchor = clean_prefix
                .get(..common_chars_bytes)
                .unwrap_or_default()
                .rfind('\n')
                .map_or(0, |idx| idx + 1);
            let rem_prefix_lines = clean_prefix
                .get(line_anchor..)
                .unwrap_or_default()
                .split_inclusive('\n')
                .count();
            let combined_lines = combined.split_inclusive('\n').count();
            let clean_lines = clean_combined.split_inclusive('\n').count();
            let collapsed = combined_lines.saturating_sub(clean_lines);
            let skip_lines = rem_prefix_lines.saturating_sub(collapsed);
            clean_combined
                .get(line_anchor..)
                .unwrap_or_default()
                .split_inclusive('\n')
                .skip(skip_lines)
                .collect::<String>()
        };
        if clean_tail != *shown {
            let added = octocode_runtime_base::security::placeholders(&clean_tail)
                .saturating_sub(octocode_runtime_base::security::placeholders(shown));
            self.redacted.fetch_add(added.max(1), Ordering::Relaxed);
            *shown = clean_tail;
        }
        Ok(())
    }
}
