//! `operation: "commit"`: one commit's header and its changed-file page.
use super::file_page::{
    DiffSides, FilePage, Lead, empty_scope_warning, first_page, lead_first, patch_needle,
    shape_file_page,
};
use super::filter::{FileFilter, FileScope, FilteredPage};
use super::inventory::file_page_size;
use super::patch_hop::{DiffCursors, attach_diff_continuations, commit_query};
use super::util::{str_at, string};
use super::window::{
    COMMIT_FILE_BATCH, MAX_COMMIT_FILE_BATCHES, WindowSpec, commit_file_items, fit_patches,
    load_window_with,
};
use super::{HistoryItemRequest, ItemOperation, validation};
use crate::gh_get_history_item::Source;
use crate::gh_get_history_item::gh_get_history_item_query;
use crate::gh_get_history_item::sections::Section;
use crate::gh_shared::commit::commit_pull_request;
use crate::gh_shared::dates::utc_date;
use octocode_github::{GitHubProvider, ProviderError, RequestContext};
use octocode_runtime_base::response::paging::push_warnings;
use octocode_runtime_base::response::result::{ToolData, remove_nulls};
use serde_json::{Value, json};

pub(super) async fn commit(
    provider: &GitHubProvider,
    source: &Source<'_>,
    query: &HistoryItemRequest,
    context: &RequestContext,
) -> Result<ToolData, ProviderError> {
    let reference =
        gh_get_history_item_query::reference(query).ok_or_else(|| validation("ref is required"))?;
    let scope = FileScope::from_query(query).map_err(|message| validation(&message))?;
    let path = scope.as_ref();
    let needle = patch_needle(query);
    let filter = FileFilter {
        needle: needle.as_deref(),
        scope: path,
    };
    // File batches derive from saved page×pageSize state; a scope or a literal
    // hides files, so a filtered read scans from the first batch.
    let spec = WindowSpec {
        batch_size: COMMIT_FILE_BATCH,
        max_batches: MAX_COMMIT_FILE_BATCHES,
        page: gh_get_history_item_query::page(query).unwrap_or(1),
        page_size: file_page_size(query, query.include_diff()),
        filtered: !filter.is_trivial(),
        provider_total: None,
        prefetched: None,
    };
    // A movable ref is pinned before a read of several batches, so a branch
    // that moves between them cannot mix two commits.
    // A page one batch holds reads the commit by its name: the answer names
    // the commit, which pins every continuation.
    let pinned = if octocode_github::is_full_sha(reference) || !spec.spans_batches() {
        reference.to_owned()
    } else {
        provider
            .resolve_reference(
                gh_get_history_item_query::owner(query),
                gh_get_history_item_query::repo(query),
                Some(reference),
                context,
            )
            .await?
    };
    let mut loaded = load_window_with(
        source,
        &[
            "repos",
            gh_get_history_item_query::owner(query),
            gh_get_history_item_query::repo(query),
            "commits",
            &pinned,
        ],
        spec,
        |file| filter.matches(file),
        commit_file_items,
        context,
    )
    .await?;
    loaded.mark_commit_file_limit();
    let state = loaded.state;
    let raw = &loaded.first;
    let unmatched = path
        .is_some()
        .then(|| empty_scope_warning(&loaded.items, path, query, state.exhausted && !state.capped))
        .flatten();
    let listed = state.skipped + loaded.items.len();
    let commit = CommitFacts::of(raw);
    // No list (no section, or `stats` alone), no file filter and no literal
    // asks about the commit, not its files: the summary row (its facts and
    // counts), each list one section away, as a comparison's summary is. A
    // file filter or a `matchString` asks about files and answers with its
    // file page.
    let summary = query.sections().is_summary()
        && !gh_get_history_item_query::has_file_filter(query)
        && gh_get_history_item_query::match_strings(query).is_none();
    // A walk states the commit once, on its first page: a later file page
    // or patch window names the commit and carries its rows. A read that
    // names its lists asks for them alone: it names the commit beside them,
    // never the summary's facts, unless it names `stats` too.
    let read = if !first_page(query) {
        Header::Continuation
    } else if summary {
        Header::Summary
    } else if gh_get_history_item_query::has_sections(query)
        && !query.sections().has(Section::Stats)
    {
        Header::Named
    } else {
        Header::Section
    };
    let continued = read == Header::Continuation;
    let named_pr = commit_pull_request(
        commit.message,
        gh_get_history_item_query::owner(query),
        gh_get_history_item_query::repo(query),
    );
    let linked_pr = if read.states_commit() && named_pr.is_none() {
        linked_pull_request(source, query, &commit.sha, context).await?
    } else {
        None
    };
    let pull_request = named_pr.or(linked_pr);
    // The row's patch window fits its share as the row publishes: shaping
    // the loaded page again costs no request.
    let out = fit_patches(query, |query| {
        let mut out = commit_header(&commit, reference, read, listed);
        // The patches a sections read shows number their removed lines on
        // the parent's side: the parents are what cites them.
        if read == Header::Named && query.include_diff() {
            out["parentCommitShas"] = json!(commit.parents());
        }
        // The files read so far are a floor until the list is read whole, and
        // GitHub's cap ends it early: a count is stated only when exact, and the
        // cap is said in words where it is reached. A later page states the
        // count only when the first could not: the list spans provider batches.
        let exact = state.exhausted && !state.capped;
        if (!exact || (continued && listed <= COMMIT_FILE_BATCH))
            && let Some(fields) = out.as_object_mut()
        {
            fields.remove("changedFileCount");
        }
        if state.capped {
            push_warnings(
                &mut out,
                [format!(
                    "GitHub lists at most {} changed files of a commit and ends the list there: files past them are not listed, so no file count is stated.",
                    super::window::MAX_COMMIT_FILE_BATCHES * super::window::COMMIT_FILE_BATCH
                )],
            );
        }
        if read.states_commit() {
            out["pullRequest"] = json!(pull_request);
        }
        // A filter that left no file is an empty answer, not a bare `files: []`:
        // the row says so and its leads show.
        let scope_removed_all = unmatched.is_some();
        push_warnings(&mut out, unmatched.clone());
        let page = if summary && !continued {
            // The summary lists no file: `changedFileCount` states how many
            // there are (when the count is exact) and `next.files` opens the
            // list from its first page.
            // A single supplied patch can be opened directly at this commit.
            // The provider may omit a binary patch or withhold a renamed path.
            if exact
                && let [file] = loaded.items.as_slice()
                && file
                    .get("patch")
                    .and_then(Value::as_str)
                    .is_some_and(|text| !text.is_empty())
                && let Some(path) = file.get("filename").and_then(Value::as_str)
                && !query.withheld_text(path, file.get("previous_filename").and_then(Value::as_str))
            {
                let mut patch = commit_query(query, &commit.sha);
                patch["sections"] = json!(["patches"]);
                if let Some(call) = super::pr_menu::continuation(patch) {
                    octocode_runtime_base::response::collection::insert_walk(
                        &mut out["next"],
                        octocode_runtime_base::id::ToolId::GhGetHistoryItem,
                        Some("patches"),
                        call,
                    );
                }
            }
            FilePage {
                cursors: DiffCursors {
                    file_page: (listed > 0).then_some(1),
                    ..DiffCursors::default()
                },
                side_reads: Vec::new(),
                without_match: None,
            }
        } else {
            let files = filter.page(loaded.items.clone(), state, query, query.include_diff());
            commit_file_page(&mut out, files, query, &commit)
        };
        attach_diff_continuations(
            &mut out,
            query,
            ItemOperation::Commit,
            Some(&commit.sha),
            page.cursors,
        );
        if scope_removed_all {
            out["status"] = json!("empty");
        }
        let leads = commit_leads(query, &commit, page, read, pull_request);
        // A message or one merged association can identify a related PR.
        // Otherwise the reader still needs the SHA search ([`find_pull_request`]).
        if leads.iter().any(|(name, _)| name == FIND_PULL_REQUEST) {
            push_warnings(&mut out, [no_pull_request_named(commit.message)]);
        }
        lead_first(&mut out, leads);
        remove_nulls(&mut out);
        Ok::<_, ProviderError>(out)
    })?;
    Ok(ToolData::from(out))
}

/// A complete, unambiguous association identifies the merged PR.
async fn linked_pull_request(
    source: &Source<'_>,
    query: &HistoryItemRequest,
    sha: &str,
    context: &RequestContext,
) -> Result<Option<u64>, ProviderError> {
    let owner = gh_get_history_item_query::owner(query);
    let repo = gh_get_history_item_query::repo(query);
    let rows = match super::fetch(
        source,
        &["repos", owner, repo, "commits", sha, "pulls"],
        &[],
        context,
    )
    .await
    {
        Err(error) if error.is_cancelled_or_timed_out() => return Err(error),
        Ok((Value::Array(rows), false)) => rows,
        _ => return Ok(None),
    };
    let repository = format!("{owner}/{repo}");
    let mut matches = rows
        .iter()
        .filter(|row| {
            str_at(row, "/merged_at").is_some_and(|date| !date.is_empty())
                && str_at(row, "/base/repo/full_name")
                    .is_some_and(|name| name.eq_ignore_ascii_case(&repository))
        })
        .filter_map(|row| row.get("number").and_then(Value::as_u64).filter(|n| *n > 0));
    let first = matches.next();
    Ok(first.filter(|_| matches.next().is_none()))
}

/// The facts of one commit a read names it by.
struct CommitFacts<'a> {
    raw: &'a Value,
    sha: String,
    message: &'a str,
    /// The first parent: the old side of the commit's diff.
    parent: Option<String>,
}

impl<'a> CommitFacts<'a> {
    /// Every parent's SHA, first parent first: a merge's old sides.
    fn parents(&self) -> Vec<String> {
        self.raw
            .get("parents")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|parent| str_at(parent, "/sha").map(str::to_owned))
            .collect()
    }

    fn of(raw: &'a Value) -> Self {
        let message = str_at(raw, "/commit/message").unwrap_or("");
        Self {
            raw,
            sha: string(raw.get("sha")),
            message,
            parent: raw
                .pointer("/parents/0/sha")
                .and_then(Value::as_str)
                .map(str::to_owned),
        }
    }
}

/// Which page of a commit read a header opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Header {
    /// No section asked: the commit whole, with who wrote and committed it.
    Summary,
    /// The first page of a files or patches read a file filter or a
    /// literal asked for, naming no list, or that names `stats` beside
    /// its lists: the commit whole beside them.
    Section,
    /// The first page of a read naming its sections: what they ask for,
    /// beside the commit's SHA and its file count (and, beside patches,
    /// the parents whose side numbers a removed line).
    Named,
    /// A later file page or patch window of a walk: the first page stated
    /// the commit, so this one only names it.
    Continuation,
}

impl Header {
    /// Whether the page states the commit itself (message, people,
    /// parents, line counts, pull request), not only names it.
    fn states_commit(self) -> bool {
        matches!(self, Self::Summary | Self::Section)
    }
}

/// The commit row before its files. A summary read (no `sections`) is the
/// commit whole: its message, who wrote and committed it and its parents. A
/// section read's first page answers with its files or patches: the row
/// names the commit by its SHA and whole message (issue and pull request
/// references live past the first line) and dates it (the author, whole,
/// and the date). Both keep the upstream parent SHAs: they identify
/// the old source of a patch, including every parent of a merge, and the
/// commit's own line counts. A read naming its lists without `stats` and a
/// continuation page state none of it: they name the commit (`ref`, `commitSha`) and
/// count its files (a continuation only when the first page could not).
fn commit_header(commit: &CommitFacts<'_>, reference: &str, read: Header, listed: usize) -> Value {
    let raw = commit.raw;
    if !read.states_commit() {
        let mut out = json!({"ref":reference,"commitSha":commit.sha,"changedFileCount":listed});
        if reference.eq_ignore_ascii_case(&commit.sha)
            && let Some(fields) = out.as_object_mut()
        {
            fields.remove("ref");
        }
        return out;
    }
    let author = identity(raw, "author");
    let committer = committer(raw, &author);
    let parents = raw.get("parents").is_some().then(|| commit.parents());
    let mut out = json!({
        "ref":reference,"commitSha":commit.sha,
        "message":commit.message,
        "author":who(&author),
        "authoredAt":author.get(DATE),
        "committer":committer.as_ref().map(who),
        "committedAt":committer.as_ref().and_then(|committer| committer.get(DATE)),
        "parentCommitShas":parents,
        // Top-level counts always describe the whole commit; a path scope's
        // own count is `sectionPagination.files.total`, and the file
        // page's `countScope` says when this count is a floor. The counts
        // keep one order on every read, as a pull request's do.
        "changedFileCount":listed,
        // The commit's own line counts are exact on every read: a files or
        // patches walk states them from its first page.
        "additions":raw.pointer("/stats/additions"),
        "deletions":raw.pointer("/stats/deletions"),
    });
    // A caller-supplied SHA is not restated as the ref it already names.
    if reference.eq_ignore_ascii_case(&commit.sha)
        && let Some(fields) = out.as_object_mut()
    {
        // `shift_remove`: a plain `remove` swaps the last key into the
        // first place, leading the row with `deletions`.
        fields.shift_remove("ref");
    }
    out
}

/// The key a person's date is read under; the row states the author's as
/// `authoredAt` and the committer's as `committedAt`.
const DATE: &str = "date";

/// A person whole, in one line: the GitHub login every other row names
/// one by, then the git name and email the login does not already say,
/// `login (Name <email>)`; without a login, `Name <email>`. The commit read
/// is where a commit's identity is stated in full, so nothing GitHub sent
/// is left out, and nothing it did not send is invented.
fn who(identity: &Value) -> Value {
    let text = |key: &str| identity.get(key).and_then(Value::as_str);
    let (login, name, email) = (text("login"), text("name"), text("email"));
    let git = match (name, email) {
        (Some(name), Some(email)) => Some(format!("{name} <{email}>")),
        (Some(name), None) => Some(name.to_owned()),
        (None, Some(email)) => Some(format!("<{email}>")),
        (None, None) => None,
    };
    match (login, git) {
        (Some(login), Some(_)) if email.is_none() && name == Some(login) => json!(login),
        (Some(login), Some(git)) => json!(format!("{login} ({git})")),
        (Some(login), None) => json!(login),
        (None, Some(git)) => json!(git),
        (None, None) => Value::Null,
    }
}

/// One page of a commit's changed files on `out`: its window of the
/// commit's file batches, then the shared file-page shaping.
fn commit_file_page(
    out: &mut Value,
    files: FilteredPage,
    query: &HistoryItemRequest,
    commit: &CommitFacts<'_>,
) -> FilePage {
    // A first page that lists every changed file keeps `changedFileCount`:
    // its rows group by directory, so the count a claim cites is the field.
    shape_file_page(
        out,
        files,
        query,
        DiffSides {
            new: Some(commit.sha.as_str()),
            old: commit.parent.as_deref(),
        },
        || commit_query(query, &commit.sha),
    )
}

/// The lead that searches for the pull request of a commit whose message
/// names none.
const FIND_PULL_REQUEST: &str = "findPullRequest";

/// The note beside [`FIND_PULL_REQUEST`]. It states only what
/// [`commit_pull_request`]
/// checks: a message may still mention other pull requests in prose
/// ("submitted as part of PR #2483"), which say nothing of the one that
/// holds the commit.
pub(in crate::gh_get_history_item) const NO_PULL_REQUEST_NAMED: &str =
    "No clear PR in message. related[] searches by SHA. A miss is inconclusive.";

/// Keep prose references separate from evidence of association.
fn no_pull_request_named(message: &str) -> String {
    let mentioned = mentioned_numbers(message);
    if mentioned.is_empty() {
        return NO_PULL_REQUEST_NAMED.to_owned();
    }
    let listed = mentioned
        .iter()
        .map(|number| format!("#{number}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{NO_PULL_REQUEST_NAMED} Unconfirmed issue or PR references: {listed}.")
}

/// The same-repository references a message makes, in order, once each, in
/// GitHub's autolink form: `#` with no word character, `&` (an HTML
/// entity) or `/` before it, then digits no word character follows. A
/// cross-repository `owner/repo#N` names another repository's item.
fn mentioned_numbers(message: &str) -> Vec<u64> {
    let joined = |c: char| c.is_alphanumeric() || c == '_';
    let mut numbers = Vec::new();
    let mut before = None;
    let mut chars = message.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '#' || before.is_some_and(|b: char| joined(b) || b == '&' || b == '/') {
            before = Some(c);
            continue;
        }
        let mut digits = String::new();
        while let Some(digit) = chars.next_if(char::is_ascii_digit) {
            digits.push(digit);
        }
        before = digits.chars().next_back().or(Some(c));
        if chars.peek().copied().is_some_and(joined) {
            continue;
        }
        if let Ok(number) = digits.parse::<u64>()
            && number > 0
            && !numbers.contains(&number)
        {
            numbers.push(number);
        }
    }
    numbers
}

/// A commit read's leads in rank order: the unfiltered read when a
/// `matchString` hit nothing, GitHub's pull-request search by the commit's
/// SHA when its message names no pull request (a named one is the row's
/// `pullRequest`), then both sides of the diff; the response keeps the first
/// ones its lead cap allows.
fn commit_leads(
    query: &HistoryItemRequest,
    commit: &CommitFacts<'_>,
    page: FilePage,
    read: Header,
    linked_pr: Option<u64>,
) -> Vec<Lead> {
    let mut leads = Vec::from_iter(page.without_match);
    // The page that states the commit states which pull request holds it,
    // or the search for it: a later page and a sections read carry neither.
    let pull_request = (linked_pr.is_none() && read.states_commit())
        .then(|| find_pull_request(query, &commit.sha))
        .flatten()
        .map(|find| (FIND_PULL_REQUEST, find));
    leads.extend(pull_request.map(|(name, lead)| (name.to_owned(), lead)));
    leads.extend(page.side_reads);
    leads
}

/// GitHub's pull-request search for `sha` in the read's repository: the
/// pull request holding a commit whose message names none (ghSearchHistory
/// leads its commit rows the same way).
fn find_pull_request(query: &HistoryItemRequest, sha: &str) -> Option<Value> {
    if sha.is_empty() {
        return None;
    }
    let search = octocode_runtime_base::response::result::wire_query::<
        octocode_contract_types::GhSearchHistoryQuery,
    >(json!({
        "operation": "pullRequest",
        "owner": gh_get_history_item_query::owner(query),
        "repo": gh_get_history_item_query::repo(query),
        "keywords": [sha],
    }))?;
    // No field of a commit row names the pull request that holds it.
    Some(
        octocode_runtime_base::response::result::Continuation::related_query(search)
            .required()
            .build(),
    )
}

/// The committer, unless GitHub's web-flow committed for the author (a
/// merge or edit in the web UI: that identity says nothing of the change)
/// or it repeats the author whole. A committer that differs in any field
/// (date or email after a rebase, cherry-pick or web merge) is evidence and
/// stays.
fn committer(raw: &Value, author: &Value) -> Option<Value> {
    if str_at(raw, "/committer/login") == Some(WEB_FLOW_LOGIN) {
        return None;
    }
    Some(identity(raw, "committer")).filter(|committer| committer != author)
}

fn identity(raw: &Value, kind: &str) -> Value {
    let p = format!("/commit/{kind}");
    let login = format!("/{kind}/login");
    let present = |at: &str| str_at(raw, at).filter(|value| !value.is_empty());
    let mut out = json!({"name":present(&format!("{p}/name")),"email":present(&format!("{p}/email")),"login":present(&login),"date":str_at(raw,&format!("{p}/date")).map(|date| utc_date(Some(date)))});
    remove_nulls(&mut out);
    out
}

/// The login GitHub commits under for changes made in its web UI.
const WEB_FLOW_LOGIN: &str = "web-flow";

#[cfg(test)]
mod tests;
