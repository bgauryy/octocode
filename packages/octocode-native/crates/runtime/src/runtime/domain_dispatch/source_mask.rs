//! The secrets a code-shape or language-server row shows of the files it cites.
//!
//! structureSearch code shape and lspSearch match a source as written, so
//! every hit, line and column is the file's. What their row shows of it is
//! masked here, once, for the agent's reply and for a provider's request
//! alike: a value secret only by its context (a credential's name beside it,
//! the lines of a key block) is hidden even where the row shows it alone.
use octocode_runtime_base::{
    policy::path::PathPolicy,
    response::paging::push_warnings,
    security::{ContentSecurity, JudgedText, is_call, mark_redacted, withhold_text},
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::time::Duration;
use std::time::SystemTime;

/// Hides in `data`, the row `query` answered, every value a read of the
/// files it cites hides, and flags the row when it hid any. What the row
/// shows of a file that could not be read and judged, or that changed since
/// the row `started` (its text may be of either version), is withheld whole, and
/// the row names that file.
pub(super) fn mask_sources(
    query: &Value,
    data: &mut Value,
    paths: &PathPolicy,
    security: &ContentSecurity,
    started: SystemTime,
) {
    // Counts and path lists show no source.
    if matches!(query["view"].as_str(), Some("paths" | "countMatches")) {
        return;
    }
    let root = data["root"].as_str().map(PathBuf::from);
    let mut cited = CitedFiles::read(query, data, paths, security, started);
    let mut withheld = BTreeMap::new();
    // A row shows text of the file its query names anywhere.
    if let Some(path) = query["path"].as_str()
        && let Some(why) = cited.unjudged(&[PathBuf::from(path)])
        && withhold_text(data)
    {
        withheld.insert(path.to_owned(), why);
    }
    cited.withhold(data, root.as_deref(), None, &mut withheld);
    let mut masked = !withheld.is_empty();
    // Apply span-aware masking per cited file object first so clipped long
    // lines (`head_of_long`) and AST sub-node captures overlapping a redacted
    // span are masked against their own file's line spans, then run global
    // whole-value masking for any remaining cross-referenced fields.
    masked |= cited.mask_scoped(query, data, root.as_deref(), None);
    for file in cited.files.values() {
        if let Cited::Judged(Some(source)) = file {
            masked |= source.mask_row(data);
        }
    }
    if masked {
        mark_redacted(data);
    }
    push_warnings(
        data,
        withheld.into_iter().map(|(path, why)| match why {
            Unjudged::Unread => format!("The text of {path} is withheld: the file could not be read again to check it for secrets."),
            Unjudged::Changed => format!("The text of {path} is withheld: the file changed while it was read, so it was not checked for secrets. Ask again."),
        }),
    );
}

/// What the read of a cited file for its judgment came to.
enum Cited {
    /// Judged whole; the judgment when it hides any of the file.
    Judged(Option<Box<JudgedText>>),
    /// A folder: it has no text of its own.
    Folder,
    Unjudged(Unjudged),
}

/// Why a cited file has no judgment.
#[derive(Clone, Copy)]
enum Unjudged {
    /// Its text could not be read, decoded or admitted.
    Unread,
    /// It changed since the row started.
    Changed,
}

/// The files one row cites, by canonical path, each read and judged once.
struct CitedFiles<'a> {
    paths: &'a PathPolicy,
    security: &'a ContentSecurity,
    started: SystemTime,
    files: BTreeMap<PathBuf, Cited>,
}

impl<'a> CitedFiles<'a> {
    /// Every file `query` and `data` cite, read and judged.
    fn read(
        query: &Value,
        data: &Value,
        paths: &'a PathPolicy,
        security: &'a ContentSecurity,
        started: SystemTime,
    ) -> Self {
        let mut cited = Self {
            paths,
            security,
            started,
            files: BTreeMap::new(),
        };
        for path in cited_paths(query, data) {
            cited.unjudged(&[path]);
        }
        cited
    }

    /// Why the file `guesses` name is not judged; `None` when one of them is
    /// (or is a folder) and none is a file that could not be.
    fn unjudged(&mut self, guesses: &[PathBuf]) -> Option<Unjudged> {
        let mut any = false;
        for guess in guesses {
            // A guess that names nothing the policy admits shows no text.
            let Ok(place) = self.paths.validate(guess) else {
                continue;
            };
            let (paths, security, started) = (self.paths, self.security, self.started);
            match self
                .files
                .entry(place.canonical)
                .or_insert_with_key(|canonical| judge(canonical, paths, security, started))
            {
                Cited::Unjudged(why) => return Some(*why),
                Cited::Judged(_) | Cited::Folder => any = true,
            }
        }
        (!any).then_some(Unjudged::Unread)
    }

    /// Applies span-aware [`JudgedText::mask_row_spans`] to every object in
    /// `value` whose own `path` (or the top-level query `path`) resolves to a
    /// judged redacted file.
    fn mask_scoped(
        &self,
        query: &Value,
        data: &mut Value,
        root: Option<&Path>,
        parent: Option<&Path>,
    ) -> bool {
        let mut masked = false;
        if let Some(path) = query["path"].as_str()
            && let Some(source) = self.judged_for(&[PathBuf::from(path)])
        {
            masked |= source.mask_row_spans(data);
        }
        masked |= self.mask_objects(data, root, parent);
        masked
    }

    fn judged_for(&self, guesses: &[PathBuf]) -> Option<&JudgedText> {
        for guess in guesses {
            let Ok(place) = self.paths.validate(guess) else {
                continue;
            };
            if let Some(Cited::Judged(Some(source))) = self.files.get(&place.canonical) {
                return Some(source.as_ref());
            }
        }
        None
    }

    fn mask_objects(&self, value: &mut Value, root: Option<&Path>, parent: Option<&Path>) -> bool {
        match value {
            Value::Object(fields) => {
                if is_call(fields) {
                    return false;
                }
                let own = fields
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let guesses = own
                    .as_deref()
                    .map_or_else(Vec::new, |path| guesses(path, root, parent));
                let below = guesses.last().map(PathBuf::as_path).or(parent);
                let mut masked = false;
                for (key, field) in fields.iter_mut() {
                    if !matches!(key.as_str(), "next" | "related" | "resume") {
                        masked |= self.mask_objects(field, root, below);
                    }
                }
                if own.is_some()
                    && let Some(source) = self.judged_for(&guesses)
                {
                    masked |= source.mask_row_spans(value);
                }
                masked
            }
            Value::Array(items) => {
                let mut masked = false;
                for item in items {
                    masked |= self.mask_objects(item, root, parent);
                }
                masked
            }
            _ => false,
        }
    }

    /// Withholds the text of every object of `value` whose own `path` (named
    /// as in [`cited_paths`]) is no judged file, and adds that path to
    /// `withheld`. A call is no evidence: it stays as it is.
    fn withhold(
        &mut self,
        value: &mut Value,
        root: Option<&Path>,
        parent: Option<&Path>,
        withheld: &mut BTreeMap<String, Unjudged>,
    ) {
        match value {
            Value::Object(fields) => {
                if is_call(fields) {
                    return;
                }
                let own = fields
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let guesses = own
                    .as_deref()
                    .map_or_else(Vec::new, |path| guesses(path, root, parent));
                let below = guesses.last().map(PathBuf::as_path).or(parent);
                for (key, field) in fields.iter_mut() {
                    if !matches!(key.as_str(), "next" | "related" | "resume") {
                        self.withhold(field, root, below, withheld);
                    }
                }
                if let Some(path) = own
                    && let Some(why) = self.unjudged(&guesses)
                    && withhold_text(value)
                {
                    withheld.insert(path, why);
                }
            }
            Value::Array(items) => {
                for item in items {
                    self.withhold(item, root, parent, withheld);
                }
            }
            _ => {}
        }
    }
}

/// Where the file a row names `path` can be: from `root`, the row's when it
/// states one (an allowed root outside the workspace, a clone), else from the
/// workspace; then, inside an object that states its own `path`, from that
/// one (`parent`).
fn guesses(path: &str, root: Option<&Path>, parent: Option<&Path>) -> Vec<PathBuf> {
    let from_root = root.map_or_else(|| PathBuf::from(path), |root| root.join(path));
    std::iter::once(from_root)
        .chain(parent.map(|parent| parent.join(path)))
        .collect()
}

/// Where every file a row cites can be ([`guesses`]): each `path` its query
/// and its data state, its calls included, named as rows name them
/// ([`octocode_runtime_base::response::paths::shown_paths`]).
fn cited_paths(query: &Value, data: &Value) -> Vec<PathBuf> {
    fn cited(value: &Value, root: Option<&Path>, parent: Option<&Path>, out: &mut Vec<PathBuf>) {
        match value {
            Value::Object(fields) => {
                let own = fields
                    .get("path")
                    .and_then(Value::as_str)
                    .map_or_else(Vec::new, |path| guesses(path, root, parent));
                let below = own.last().map(PathBuf::as_path).or(parent);
                for field in fields.values() {
                    cited(field, root, below, out);
                }
                out.extend(own);
            }
            Value::Array(items) => {
                for item in items {
                    cited(item, root, parent, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    cited(query, None, None, &mut out);
    cited(data, data["root"].as_str().map(Path::new), None, &mut out);
    out
}

/// The judgment of what is at `canonical`: a regular file the read policy
/// admits, read whole as a structureSearch parse or a language server sync
/// reads it.
fn judge(
    canonical: &Path,
    paths: &PathPolicy,
    security: &ContentSecurity,
    started: SystemTime,
) -> Cited {
    if canonical.is_dir() {
        return Cited::Folder;
    }
    let limit = octocode_lsp::MAX_LSP_SOURCE_BYTES
        .max(u64::try_from(security.limits().whole_source).unwrap_or(u64::MAX));
    let read = || {
        let canonical = paths.validate_read(canonical).ok()?.canonical;
        let bytes = octocode_engine::text::read_source(&canonical, limit)
            .ok()?
            .bytes;
        let text = octocode_engine::text::admit(&bytes, octocode_engine::text::Decoding::Lenient)
            .ok()?
            .text;
        Some(octocode_tools_shared::judged_rows::judged_text(
            &text, &canonical, security,
        ))
    };
    let Some(judged) = read() else {
        return Cited::Unjudged(Unjudged::Unread);
    };
    // After the read: a change during it counts. A time still to come (a
    // file dated ahead) is no change of now.
    if changed_at(canonical).is_none_or(|at| started <= at && at <= SystemTime::now()) {
        return Cited::Unjudged(Unjudged::Changed);
    }
    Cited::Judged(judged.is_redacted().then(|| Box::new(judged)))
}

/// When the file at `path` last changed: on Unix the time the system keeps,
/// which no program sets, elsewhere its modification time.
fn changed_at(path: &Path) -> Option<SystemTime> {
    let meta = std::fs::metadata(path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let since = Duration::new(
            u64::try_from(meta.ctime()).ok()?,
            u32::try_from(meta.ctime_nsec()).ok()?,
        );
        SystemTime::UNIX_EPOCH.checked_add(since)
    }
    #[cfg(not(unix))]
    {
        meta.modified().ok()
    }
}

#[cfg(test)]
mod tests;
