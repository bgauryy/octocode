//! localSearch `keyPath`: hits kept to the value at a key path of JSON and
//! TOML documents. A line is kept when a member or element inside the key
//! path starts on it (also inside a one-line object or array), or when it
//! continues that value without starting a member of its own; `*` stands for
//! any one key or index (`contributes.commands[*].command`). The scope keeps
//! whole lines: a kept line that also starts a member outside the key path
//! (a one-line object, a minified document) is disclosed ([`shared_note`]).
//! Every other file is left out unread.
use octocode_engine::types::LineScope;
use octocode_tools_shared::match_keys;
use std::path::Path;

/// One step of a key path: a key, or an array index (`[0]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Key(String),
    Index(String),
}

/// The steps of a key path as [`match_keys`] spells one: plain keys joined by
/// `.`, a quoted key as `["…"]`, an index as `[N]`.
fn steps(path: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut rest = path;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            rest = after;
            continue;
        }
        if let Some(inner) = rest.strip_prefix('[') {
            // A quoted key is one JSON string: its end is the first unescaped quote.
            if inner.starts_with('"') {
                let mut stream = serde_json::Deserializer::from_str(inner).into_iter::<String>();
                if let Some(Ok(key)) = stream.next() {
                    let after = inner.get(stream.byte_offset()..).unwrap_or_default();
                    steps.push(Step::Key(key));
                    rest = after.strip_prefix(']').unwrap_or(after);
                    continue;
                }
            }
            let (index, after) = inner.split_once(']').unwrap_or((inner, ""));
            steps.push(Step::Index(index.to_owned()));
            rest = after;
            continue;
        }
        let (key, after) = rest.split_at(rest.find(['.', '[']).unwrap_or(rest.len()));
        steps.push(Step::Key(key.to_owned()));
        rest = after;
    }
    steps
}

/// Whether `line` (a hit line's key path) is `scope` or lies inside it.
fn inside(scope: &[Step], line: &[Step]) -> bool {
    let any = |step: &Step| matches!(step, Step::Key(key) | Step::Index(key) if key == "*");
    line.len() >= scope.len()
        && scope
            .iter()
            .zip(line)
            .all(|(want, have)| any(want) || want == have)
}

/// Whether `path` (a member's key path) holds `scope`: a container the
/// scope lies below.
pub fn holds(path: &[Step], scope: &[Step]) -> bool {
    path.len() < scope.len() && inside(&scope[..path.len()], path)
}

/// The lines of one document a scope keeps, and of them the lines that
/// also hold members outside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ScopeLines {
    /// 1-based inclusive spans of the kept lines, merged, in line order.
    spans: std::sync::Arc<Vec<[u32; 2]>>,
    /// Kept lines where a member or element outside the scope starts too
    /// (a one-line object or array, a minified document): a line is kept
    /// whole, so a hit there may lie outside the scope.
    shared: Vec<u32>,
}

static STAMPED_SCOPES: octocode_tools_shared::page_memo::PageMemo<(
    octocode_engine::stamp::SourceStamp,
    std::sync::Arc<ScopeLines>,
)> = octocode_tools_shared::page_memo::PageMemo::reusable();

/// How each line stands to a scope, as the document scan tells it.
struct LineJudge<'a> {
    scope: &'a [Step],
    /// The current line: its number, whether it begins inside the scope,
    /// whether a member starts on it, inside the scope or outside it.
    line: Option<(usize, bool, bool, bool, bool)>,
    lines: ScopeLines,
}

impl LineJudge<'_> {
    fn flush(&mut self) {
        let Some((line, begins_inside, started, inside, outside)) = self.line.take() else {
            return;
        };
        // A line is kept when the scope's value starts on it, or when it
        // continues that value without a member of its own.
        if !(inside || (begins_inside && !started)) {
            return;
        }
        let line = octocode_engine::num::saturating_u32(line);
        let spans = std::sync::Arc::make_mut(&mut self.lines.spans);
        match spans.last_mut() {
            Some([_, end]) if end.saturating_add(1) == line => *end = line,
            _ => spans.push([line, line]),
        }
        if outside {
            self.lines.shared.push(line);
        }
    }
}

impl match_keys::LineVisitor for LineJudge<'_> {
    fn line(&mut self, line: usize, container: &str) {
        self.flush();
        let begins_inside = !container.is_empty() && inside(self.scope, &steps(container));
        self.line = Some((line, begins_inside, false, false, false));
    }

    fn start(&mut self, path: &str) -> bool {
        let Some((_, _, started, inside_scope, outside)) = self.line.as_mut() else {
            return false;
        };
        let path = steps(path);
        *started = true;
        if inside(self.scope, &path) {
            *inside_scope = true;
        } else if !holds(&path, self.scope) || matches!(path.last(), Some(Step::Key(_))) {
            // A container above the scope opens here without text of its
            // own (`{`, `[`, an element); a key above it is text outside.
            *outside = true;
        }
        // Both facts known: the rest of the line changes nothing.
        !(*inside_scope && *outside)
    }
}

/// The lines of `text`, a document at `path`, that `scope` keeps: each
/// line a member or element inside the scope starts on (one inside a
/// one-line object or array among them), and each line inside its value
/// that starts no member.
fn scope_lines(scope: &[Step], path: &Path, text: &str) -> ScopeLines {
    // Each line a hit can be on; none past a final line end.
    let lines = (1..=text.lines().count()).collect::<Vec<_>>();
    let mut judge = LineJudge {
        scope,
        line: None,
        lines: ScopeLines::default(),
    };
    match_keys::visit_lines(path, text, &lines, &mut judge);
    judge.flush();
    judge.lines
}

fn cached_or_compute_scope_lines(
    key_path: &str,
    scope: &[Step],
    path: &Path,
    in_memory_bytes: Option<&[u8]>,
) -> Option<std::sync::Arc<ScopeLines>> {
    use octocode_engine::stamp::{SourceStamp, settle_clock};

    let path_key = path.to_string_lossy();
    let settled = std::fs::symlink_metadata(path)
        .ok()
        .filter(|m| m.file_type().is_file())
        .and_then(|m| SourceStamp::settled(&m, settle_clock()));

    if let Some(stamp) = settled
        && let Some((cached_stamp, cached)) =
            STAMPED_SCOPES.get(path_key.as_ref(), key_path, Clone::clone)
        && cached_stamp == stamp
    {
        return Some(cached);
    }

    let text: std::borrow::Cow<'_, str> = match in_memory_bytes {
        Some(bytes) => String::from_utf8_lossy(bytes),
        None => std::borrow::Cow::Owned(document(path)?),
    };
    let computed = std::sync::Arc::new(scope_lines(scope, path, &text));

    if let Some(stamp) = settled
        && in_memory_bytes.is_none_or(|b| b.len() as u64 == stamp.size)
    {
        let weight = std::mem::size_of::<(SourceStamp, ScopeLines)>()
            + computed.spans.len() * std::mem::size_of::<[u32; 2]>()
            + computed.shared.len() * std::mem::size_of::<u32>();
        STAMPED_SCOPES.put(
            path_key.into_owned(),
            key_path.to_owned(),
            weight,
            (stamp, std::sync::Arc::clone(&computed)),
        );
    }
    Some(computed)
}

/// The disclosure of the hits in `files` (paths under `output_root`) that lie
/// on lines `key_path` keeps but shares with members outside it: their
/// lines are kept whole, so they may lie outside the key path. `None` when
/// no hit does. Each file is read once the read policy passes it.
pub(super) fn shared_note(
    key_path: &str,
    (paths, output_root): (&octocode_runtime_base::policy::path::PathPolicy, &Path),
    files: &[octocode_engine::types::TextSearchFile],
) -> Option<String> {
    let scope = steps(key_path);
    let (mut hits, mut lines, mut holders) = (0usize, 0usize, 0usize);
    for file in files {
        let source = output_root.join(&file.path);
        if !match_keys::is_keyed_path(&source) || paths.validate_read(&source).is_err() {
            continue;
        }
        let Some(scoped) = cached_or_compute_scope_lines(key_path, &scope, &source, None) else {
            continue;
        };
        let shared = &scoped.shared;
        let on_shared = |line: u32, last: Option<u32>| {
            let at = shared.partition_point(|shared| *shared < line);
            shared
                .get(at)
                .is_some_and(|shared| *shared <= last.unwrap_or(line))
        };
        let held = file
            .matches
            .iter()
            .filter(|hit| on_shared(hit.line, hit.last_line))
            .collect::<Vec<_>>();
        if held.is_empty() {
            continue;
        }
        hits += held.len();
        let mut held_lines = held.iter().map(|hit| hit.line).collect::<Vec<_>>();
        held_lines.sort_unstable();
        held_lines.dedup();
        lines += held_lines.len();
        holders += 1;
    }
    (hits > 0).then(|| {
        format!(
            "keyPath {key_path}: {hits} hit(s) on {lines} line(s) in {holders} file(s) share their line with members outside it (a one-line object or array, a minified document); a line is kept whole, so those hits may lie outside {key_path}."
        )
    })
}

/// The text of the document at `path`, read as far as a search opens a
/// file (a larger one is never searched); `None` when it cannot be read.
fn document(path: &Path) -> Option<String> {
    let ceiling = octocode_engine::search::text_search::DEFAULT_MAX_LINE_SEARCH_FILE_BYTES;
    octocode_engine::text::read_regular(path, ceiling)
        .ok()
        .map(|source| String::from_utf8_lossy(&source.bytes).into_owned())
}

/// The engine scope of `keyPath`: JSON, TOML, and YAML files, each kept to
/// the lines of the value at the key path.
pub(super) fn line_scope(key_path: &str) -> LineScope {
    let key_owned = std::sync::Arc::<str>::from(key_path);
    let scope = std::sync::Arc::new(steps(key_path));
    let key_for_path = std::sync::Arc::clone(&key_owned);
    let scope_for_path = std::sync::Arc::clone(&scope);
    let key_for_bytes = key_owned;
    let scope_for_bytes = scope;
    LineScope {
        holds: std::sync::Arc::new(match_keys::is_keyed_path),
        spans: std::sync::Arc::new(move |path: &Path| {
            cached_or_compute_scope_lines(&key_for_path, &scope_for_path, path, None).map_or_else(
                || std::sync::Arc::new(Vec::new()),
                |s| std::sync::Arc::clone(&s.spans),
            )
        }),
        spans_of_bytes: Some(std::sync::Arc::new(move |path: &Path, bytes: &[u8]| {
            cached_or_compute_scope_lines(&key_for_bytes, &scope_for_bytes, path, Some(bytes))
                .map_or_else(
                    || std::sync::Arc::new(Vec::new()),
                    |s| std::sync::Arc::clone(&s.spans),
                )
        })),
    }
}

#[cfg(test)]
mod tests;
