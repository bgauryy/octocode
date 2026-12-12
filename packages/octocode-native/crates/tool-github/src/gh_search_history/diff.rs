//! Diff search (`operation: "diff"`): the commits whose change made the
//! count of `matchString` in a file differ, newest first — `git log -S`
//! (with `--pickaxe-regex` for a regex engine), case-sensitive, renames as
//! a removal and an addition, merges not diffed, binary files skipped.
//!
//! The history is a repository's clone store (every commit and tree, no
//! blob), pinned and fetched by ghCloneRepo's machinery and handed over as a
//! [`PinnedHistory`]; the blobs one wave of commits
//! changed are fetched into a throwaway store ([`crate::gh_git::blobs`]) and
//! counted as they stream, so no blob enters the shared store and a file the
//! path policy withholds is never fetched or searched.
//!
//! A page walks commits until it holds `limit` matches, the history ends,
//! or half the call's time is spent ([`halfway`]); its `next` resumes the
//! same pinned commit where the walk stopped (`offset`: commits walked).
//! `searched` states the commit, path and commits walked so far: without a
//! `next`, the walk read every commit touching the scope.
//!
//! [`halfway`]: octocode_runtime_base::execution::cancel::halfway
use crate::gh_git::blobs::{BlobSource, Frame};
use crate::gh_git::step::{run as git_step, scoped, step_timeout};
use crate::gh_git::{GitContext, GitError, GitSetup, PinnedHistory};
use crate::gh_shared::GhFailure;
use octocode_contract_types::{
    ErrorCode, GhSearchHistoryQuery, GhSearchHistoryQueryDiff, LocalFetchQuery,
};
use octocode_github::{ProviderError, ProviderErrorKind};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::paging::{PartialReason, mark_partial};
use octocode_runtime_base::response::result::Continuation;
use octocode_runtime_base::security::scan::ContentScan;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// Commits one wave lists and fetches blobs for: a batching size, never a
/// bound. The walk goes on wave after wave until its page fills, the
/// history ends or half the call's time is spent.
const WAVE_COMMITS: usize = octocode_github::MAX_PER_PAGE;

/// Bytes git reads of one blob before naming it by size instead: one
/// provider response's limit, the size any GitHub read of a file stops at.
const BLOB_LIMIT: usize = octocode_io::budget::PROVIDER_BODY_BYTES;

/// Bytes git inspects for a NUL to call a file binary (git's own
/// `FIRST_FEW_BYTES`): a binary file's count is not searched, as `git log
/// -S` skips it.
const BINARY_PROBE: usize = 8000;

/// The all-zero id `--raw` names the absent side of an added or removed file.
const ABSENT: &str = "0000000000000000000000000000000000000000";

/// Why a diff search failed: GitHub refused it, or git did.
#[derive(Debug)]
pub enum DiffFailure {
    Provider(GhFailure),
    Git(GitError),
}

impl DiffFailure {
    /// GitHub's refusal of a read the search needed (the ref's commit),
    /// worded as a history search's.
    pub fn provider(error: ProviderError) -> Self {
        Self::Provider(crate::gh_shared::history::history_tool_failure(
            error, false,
        ))
    }
}

impl From<GitError> for DiffFailure {
    /// A git step a provider failure stopped (the shared limiter's rate
    /// limit) is that provider failure.
    fn from(error: GitError) -> Self {
        match error.upstream {
            Some(upstream) => Self::provider(*upstream),
            None => Self::Git(error),
        }
    }
}

/// The refusal of a diff search no runtime handed git: it walks a history
/// clone, which needs ghCloneRepo's storage.
pub(crate) fn needs_git() -> GhFailure {
    crate::gh_shared::history::history_tool_failure(
        ProviderError::new(
            ProviderErrorKind::Configuration,
            "operation diff searches a history clone: it runs where ghCloneRepo is available (storage.mode=\"persistent\"; on MCP, tools.enableClone or OCTOCODE_ENABLE_CLONE=true).",
        ),
        false,
    )
}

/// A diff search whose `matchString` the engine accepted: checked before
/// any provider or git work.
pub struct Search {
    counter: Counter,
}

impl Search {
    /// The search of `query` (a `diff` row), or the refusal of its pattern.
    pub fn of(query: &GhSearchHistoryQuery) -> Result<Self, GhFailure> {
        let GhSearchHistoryQuery::Diff(q) = query else {
            return Err(needs_git());
        };
        Ok(Self {
            counter: Counter::of(q)?,
        })
    }

    /// One page of the search of `query` over `history` (its repository's
    /// clone store pinned at the commit `query.ref` names), its blobs
    /// fetched with `setup`'s git and credential.
    pub async fn run(
        &self,
        query: &GhSearchHistoryQuery,
        history: &PinnedHistory,
        setup: &Arc<GitSetup>,
        security: &impl ContentScan,
    ) -> Result<Value, DiffFailure> {
        let GhSearchHistoryQuery::Diff(q) = query else {
            return Err(DiffFailure::Provider(needs_git()));
        };
        let blobs = BlobSource::new(Arc::clone(setup)).ok_or_else(|| {
            GitError::new(
                ErrorCode::PersistentStorageDisabled,
                "operation diff reads blobs through git, which needs storage.mode=\"persistent\" and a GitHub endpoint with git URLs.",
            )
        })?;
        let session = blobs.open(&history.owner, &history.repo).await?;
        let ends = octocode_runtime_base::execution::cancel::halfway(setup.cancellation.as_ref());
        let path = q.path.as_ref().map(|path| path.as_str());
        let mut walk = Walk {
            offset: q.offset.map_or(0, octocode_engine::num::saturating_usize),
            limit: super::gh_search_history_query::limit(query),
            path: path.map(|path| path.trim_end_matches('/').to_owned()),
            ..Walk::default()
        };
        let mut slowest = Duration::ZERO;
        loop {
            let started = Instant::now();
            if ends.is_some_and(|ends| started + slowest >= ends) && walk.waves > 0 {
                break;
            }
            let window = list_wave(setup, history, path, walk.offset).await?;
            if window.is_empty() {
                walk.ended = true;
                break;
            }
            let ended = window.len() < WAVE_COMMITS;
            let counts = count_blobs(&session, &window, setup, &self.counter).await?;
            walk.take(window, &counts, &|path| {
                setup.path_policy.withholds_repository_file(path)
            });
            walk.waves += 1;
            slowest = slowest.max(started.elapsed());
            if walk.rows.len() >= walk.limit {
                // A full page that stopped at the wave's last commit, on the
                // history's last wave, has walked everything.
                walk.ended = ended && walk.stopped_at_wave_end;
                break;
            }
            if ended {
                walk.ended = true;
                break;
            }
        }
        // Headlines and author names are provider text, redacted as a
        // commit listing's are.
        super::rows::sanitize_items(&mut walk.rows, security).map_err(DiffFailure::provider)?;
        let mut data = walk.shape(q, history);
        if history.renamed {
            octocode_runtime_base::response::paging::push_notice(
                &mut data,
                crate::gh_shared::renamed_warning(
                    q.owner.as_str(),
                    q.repo.as_str(),
                    &(history.owner.clone(), history.repo.clone()),
                ),
            );
        }
        octocode_runtime_base::response::result::finish_calls(&mut data);
        Ok(data)
    }
}

/// How a diff search counts `matchString` in one text: the engine every
/// text matcher shares, case-sensitive (git's `-S` is).
struct Counter {
    queries: Vec<(usize, Term)>,
}

enum Term {
    Literal(String),
    Regex(Box<LocalFetchQuery>),
}

impl Counter {
    fn of(q: &GhSearchHistoryQueryDiff) -> Result<Self, GhFailure> {
        let invalid = |message: String| {
            crate::gh_shared::history::history_tool_failure(
                ProviderError::new(ProviderErrorKind::Validation, message),
                false,
            )
        };
        let mut queries = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (index, term) in q.match_string.iter().enumerate() {
            if !seen.insert(term.as_str()) {
                continue;
            }
            if matches!(
                q.regex_engine,
                None | Some(octocode_contract_types::RegexEngine::Literal)
            ) {
                queries.push((index, Term::Literal(term.as_str().to_owned())));
                continue;
            }
            let query: LocalFetchQuery = serde_json::from_value(json!({
                "path": "history.diff",
                "matchString": [term],
                "caseMode": "sensitive",
                "regexEngine": q.regex_engine,
            }))
            .map_err(|error| invalid(error.to_string()))?;
            octocode_tools_shared::source_view::match_spans(&query, "")
                .map_err(|error| invalid(format!("Invalid `matchString`: {}", error.detail)))?;
            queries.push((index, Term::Regex(Box::new(query))));
        }
        Ok(Self { queries })
    }

    /// The count of matches in one blob's bytes.
    fn count(&self, bytes: &[u8]) -> Count {
        if memchr::memchr(0, &bytes[..bytes.len().min(BINARY_PROBE)]).is_some() {
            return Count::Binary;
        }
        let text = String::from_utf8_lossy(bytes);
        // One total would cancel a removal against an equally frequent
        // replacement. Keep the original slots, skipping repeated terms.
        let mut counts = Vec::with_capacity(self.queries.len());
        for (index, query) in &self.queries {
            let count = match query {
                // The same non-overlapping matches as sensitive_ranges,
                // without allocating a byte range for every occurrence.
                Term::Literal(term) => text.matches(term.as_str()).count(),
                Term::Regex(query) => {
                    match octocode_tools_shared::source_view::match_spans(query, &text) {
                        Ok(found) if !found.truncated => found.spans.len(),
                        Ok(_) => return Count::MatchLimit,
                        Err(_) => return Count::Unread,
                    }
                }
            };
            counts.resize(*index, 0);
            counts.push(count);
        }
        Count::Text(counts)
    }
}

/// What one blob's text says to a count.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Count {
    Text(Vec<usize>),
    /// A NUL among its first bytes: git skips it.
    Binary,
    /// Larger than [`BLOB_LIMIT`].
    TooLarge,
    /// The regex engine stopped at its match limit.
    MatchLimit,
    /// The remote did not send it.
    Unread,
}

/// One changed file of a listed commit, as `--raw` names it.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Change {
    old: String,
    new: String,
    path: String,
    /// A submodule pointer (mode 160000): no text to search.
    submodule: bool,
}

/// One commit of the walk with its changes in scope.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Listed {
    sha: String,
    /// The git email, which `filters.author` takes back (a history clone
    /// knows no GitHub login); the git name when the commit has no email.
    author: String,
    /// The committer date in UTC, as every history row states a date.
    committed_at: String,
    headline: String,
    changes: Vec<Change>,
}

/// Up to [`WAVE_COMMITS`] commits touching the scope, from position `skip`
/// of the pinned commit's history (newest first), read from the store
/// under its lock. `--raw` compares trees alone, so no blob is needed.
async fn list_wave(
    setup: &Arc<GitSetup>,
    history: &PinnedHistory,
    path: Option<&str>,
    skip: usize,
) -> Result<Vec<Listed>, GitError> {
    let (dir, commit, lock) = (
        history.store.clone(),
        history.commit.clone(),
        Arc::clone(&history.lock),
    );
    let path = path.map(str::to_owned);
    setup
        .off_runtime(move |context| {
            let _guard = lock(context)?;
            list(context, &dir, &commit, path.as_deref(), skip)
        })
        .await
}

fn list(
    context: &GitContext<'_>,
    store: &std::path::Path,
    commit: &str,
    path: Option<&str>,
    skip: usize,
) -> Result<Vec<Listed>, GitError> {
    let skip = format!("--skip={skip}");
    let count = format!("--max-count={WAVE_COMMITS}");
    let mut args = scoped(
        store,
        &[
            "log",
            "--raw",
            "-z",
            "--no-abbrev",
            "--no-renames",
            "--no-color",
            "--format=%x1e%H%x1f%ae%x1f%an%x1f%cI%x1f%s",
            &skip,
            &count,
            commit,
            "--",
        ],
    );
    if let Some(path) = path {
        args.push(format!(":(literal){}", path.trim_end_matches('/')).into());
    }
    let output = git_step(
        context,
        args,
        step_timeout(context),
        "list commit changes",
        None,
    )?;
    Ok(parse_log(&output.stdout))
}

/// The commits of `git log --raw -z` in the [`list`] format: a header
/// record (`\x1e` sha, author email, author name, date, headline joined by
/// `\x1f`) per commit, then its `:<modes> <old> <new> <status>` records,
/// each followed by its path.
fn parse_log(stdout: &str) -> Vec<Listed> {
    let mut listed = Vec::new();
    let mut current: Option<Listed> = None;
    let mut fields = stdout
        .split('\0')
        .map(|field| field.trim_start_matches('\n'));
    while let Some(field) = fields.next() {
        if let Some(header) = field.strip_prefix('\u{1e}') {
            listed.extend(current.take());
            let mut parts = header.splitn(5, '\u{1f}');
            let sha = parts.next().unwrap_or_default().to_owned();
            let (email, name) = (
                parts.next().unwrap_or_default(),
                parts.next().unwrap_or_default(),
            );
            let author = if email.trim().is_empty() { name } else { email };
            current = Some(Listed {
                sha,
                author: author.to_owned(),
                committed_at: crate::gh_shared::dates::utc_date(parts.next()),
                headline: parts.next().unwrap_or_default().to_owned(),
                changes: Vec::new(),
            });
        } else if let Some(raw) = field.strip_prefix(':') {
            let path = fields.next().unwrap_or_default().to_owned();
            let parts = raw.split(' ').collect::<Vec<_>>();
            if let ([old_mode, new_mode, old, new, ..], Some(commit)) =
                (parts.as_slice(), current.as_mut())
            {
                commit.changes.push(Change {
                    old: (*old).to_owned(),
                    new: (*new).to_owned(),
                    path,
                    submodule: *old_mode == "160000" || *new_mode == "160000",
                });
            }
        }
    }
    listed.extend(current);
    listed
}

/// The counts of every blob `window` changed in scope that the policy lets
/// the search read, fetched in one transfer and counted as they stream.
async fn count_blobs(
    session: &crate::gh_git::blobs::BlobSession,
    window: &[Listed],
    setup: &GitSetup,
    counter: &Counter,
) -> Result<HashMap<String, Count>, GitError> {
    let mut oids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for change in window.iter().flat_map(|commit| &commit.changes) {
        if change.submodule || setup.path_policy.withholds_repository_file(&change.path) {
            continue;
        }
        for oid in [&change.old, &change.new] {
            if oid.as_str() != ABSENT && seen.insert(oid.clone()) {
                oids.push(oid.clone());
            }
        }
    }
    let mut counts = HashMap::with_capacity(oids.len());
    session
        .stream_wave(oids, BLOB_LIMIT, |_, frame| {
            let (oid, count) = match frame {
                Frame::Blob { oid, bytes } => {
                    let count = counter.count(&bytes);
                    (oid, count)
                }
                Frame::Oversized { oid, .. } => (oid, Count::TooLarge),
                Frame::Missing { oid } => (oid, Count::Unread),
            };
            counts.insert(oid, count);
            Ok(())
        })
        .await?;
    Ok(counts)
}

/// One page's walk: the matched commits, and what it read and skipped.
#[derive(Default)]
struct Walk {
    /// Commits walked before this page and in it: where the next page resumes.
    offset: usize,
    limit: usize,
    /// The searched path, without a trailing `/`: a change to it is named
    /// by its count alone.
    path: Option<String>,
    rows: Vec<Value>,
    waves: usize,
    /// The walk read the pinned commit's whole history in scope.
    ended: bool,
    /// The page filled at the last commit of its wave.
    stopped_at_wave_end: bool,
    /// File changes the policy withholds: never fetched, never searched.
    withheld: usize,
    binary: usize,
    too_large: usize,
    match_limit: usize,
    unread: usize,
}

impl Walk {
    /// Walks `window` in order until the page holds `limit` rows; a change
    /// to a file `withholds` names is never searched.
    fn take(
        &mut self,
        window: Vec<Listed>,
        counts: &HashMap<String, Count>,
        withholds: &dyn Fn(&str) -> bool,
    ) {
        let last = window.len();
        for (at, commit) in window.into_iter().enumerate() {
            self.offset += 1;
            let mut files = Vec::new();
            for change in &commit.changes {
                if change.submodule {
                    continue;
                }
                if withholds(&change.path) {
                    self.withheld += 1;
                    continue;
                }
                static EMPTY: Count = Count::Text(Vec::new());
                let side = |oid: &str| {
                    if oid == ABSENT {
                        &EMPTY
                    } else {
                        counts.get(oid).unwrap_or(&Count::Unread)
                    }
                };
                match (side(&change.old), side(&change.new)) {
                    (Count::Text(before), Count::Text(after)) => {
                        if let Some(delta) = self.changed(&change.path, before, after) {
                            files.push(delta);
                        }
                    }
                    (Count::Binary, _) | (_, Count::Binary) => self.binary += 1,
                    (Count::TooLarge, _) | (_, Count::TooLarge) => self.too_large += 1,
                    (Count::MatchLimit, _) | (_, Count::MatchLimit) => self.match_limit += 1,
                    (Count::Unread, _) | (_, Count::Unread) => self.unread += 1,
                }
            }
            if !files.is_empty() {
                self.rows.push(json!({
                    "commitSha": commit.sha,
                    "committedAt": commit.committed_at,
                    "author": commit.author,
                    "messageHeadline": commit.headline,
                    "files": files,
                }));
            }
            if self.rows.len() >= self.limit {
                self.stopped_at_wave_end = at + 1 == last;
                return;
            }
        }
    }

    /// A single term keeps the original signed count. Multiple terms
    /// prefix changed counts with their 1-based matchString position.
    fn changed(&self, path: &str, before: &[usize], after: &[usize]) -> Option<String> {
        if before == after {
            return None;
        }
        let terms = before.len().max(after.len());
        let mut delta = String::new();
        for i in 0..terms {
            let old = before.get(i).copied().unwrap_or_default();
            let new = after.get(i).copied().unwrap_or_default();
            if old == new {
                continue;
            }
            if !delta.is_empty() {
                delta.push(',');
            }
            if terms > 1 {
                delta.push_str(&format!("{}:", i + 1));
            }
            delta.push(if new > old { '+' } else { '-' });
            delta.push_str(&new.abs_diff(old).to_string());
        }
        if delta.is_empty() {
            return None;
        }
        if self.path.as_deref() != Some(path) {
            delta.push('=');
            delta.push_str(path);
        }
        Some(delta)
    }

    /// The page: its rows, what the walk read, what it could not search,
    /// and the call that resumes it.
    fn shape(self, q: &GhSearchHistoryQueryDiff, store: &PinnedHistory) -> Value {
        let mut searched = json!({"ref": store.label, "commits": self.offset});
        if let Some(path) = &q.path {
            searched["path"] = json!(path.as_str());
        }
        let shown = self.rows.len();
        let rows = self
            .rows
            .into_iter()
            .map(super::lines::commit)
            .collect::<Vec<_>>();
        let mut data = json!({
            "commits": rows,
            "owner": store.owner,
            "repo": store.repo,
            "commitSha": store.commit,
            "searched": searched,
        });
        if self.withheld > 0 {
            octocode_runtime_base::response::paging::push_warnings(
                &mut data,
                [format!(
                    "{} change(s) to credential-named files the path policy withholds were not searched.",
                    self.withheld
                )],
            );
        }
        if self.binary > 0 {
            octocode_runtime_base::response::paging::push_warnings(
                &mut data,
                [format!(
                    "{} change(s) to binary files were not searched, as git log -S skips them.",
                    self.binary
                )],
            );
        }
        for (count, reason, what) in [
            (
                self.too_large,
                PartialReason::FileTooLarge,
                "to files larger than one provider response",
            ),
            (
                self.match_limit,
                PartialReason::RegexMatchLimit,
                "where the regex reached its match limit",
            ),
            (
                self.unread,
                PartialReason::FilesSkipped,
                "whose text the remote did not send",
            ),
        ] {
            if count > 0 {
                mark_partial(
                    &mut data,
                    reason,
                    &[format!("{count} change(s) {what} were not searched.")],
                );
            }
        }
        if !self.ended {
            let mut next = serde_json::to_value(q).unwrap_or_default();
            next["ref"] = json!(store.commit);
            next["offset"] = json!(self.offset);
            next["owner"] = json!(store.owner);
            next["repo"] = json!(store.repo);
            octocode_runtime_base::response::collection::insert_walk(
                &mut data["calls"],
                ToolId::GhSearchHistory,
                None,
                Continuation::continued(ToolId::GhSearchHistory, next),
            );
        } else if shown == 0 {
            data["status"] = json!("empty");
        }
        data
    }
}
