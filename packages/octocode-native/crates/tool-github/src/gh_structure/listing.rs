//! One listing page: the pinned ref, the page window, the entries and
//! their continuations.
use super::*;

/// Pin the listing to one commit: an explicit ref that does not resolve is
/// an error (like ghGetFileContent), never a silent default-branch listing,
/// and every page of one listing reads the same tree. The recursive tree is
/// fetched by the resolved commit SHA, never by the ref name.
pub(super) async fn resolve_listing_ref(
    provider: &GitHubProvider,
    query: &GhStructureQueryTree,
    context: &RequestContext,
) -> Result<(String, String), ProviderError> {
    let (owner, repo) = (query.owner.as_str(), query.repo.as_str());
    match query.ref_.as_deref() {
        Some(branch) => {
            let sha = provider
                .resolve_reference(owner, repo, Some(branch), context)
                .await
                .map_err(|error| missing_ref(error, owner, repo, branch))?;
            Ok((branch.to_owned(), sha))
        }
        None => Ok(tokio::try_join!(
            default_branch(provider, owner, repo, context),
            provider.resolve_reference(owner, repo, None, context),
        )?),
    }
}

/// One page of a sorted listing: the entries from the query's row offset
/// that fit the row's share of the response page ([`crate::gh_shared::search::fit_rows`]), at most
/// `limit` of them. A streamed walk's window ([`Walked::Window`]) is paged
/// so too: `before` rows came on earlier windows, and an open window
/// (`next_walk`, the reads made) is followed by the walk's next one.
pub(super) struct ListingPage<'a> {
    /// The listing's row the page starts at, in its window.
    pub(super) start: usize,
    pub(super) total_entries: usize,
    pub(super) entries: &'a [TreeEntry],
    /// Rows the windows before this one listed.
    pub(super) before: usize,
    /// The walk goes on past this window: the reads the next one replays.
    pub(super) next_walk: Option<usize>,
}

impl<'a> ListingPage<'a> {
    /// The `shown` entries of `all` from the query's row offset.
    pub(super) fn of(query: &GhStructureQueryTree, all: &'a [TreeEntry], shown: usize) -> Self {
        let start = row_offset(query).min(all.len());
        let end = start.saturating_add(shown).min(all.len());
        Self {
            start,
            total_entries: all.len(),
            entries: &all[start..end],
            before: 0,
            next_walk: None,
        }
    }

    /// The same page of a streamed walk's window.
    pub(super) fn in_window(self, before: usize, next_walk: Option<usize>) -> Self {
        Self {
            before,
            next_walk,
            ..self
        }
    }

    /// Rows of this window follow the page.
    pub(super) fn window_has_more(&self) -> bool {
        self.start + self.entries.len() < self.total_entries
    }

    pub(super) fn has_more(&self) -> bool {
        self.window_has_more() || self.next_walk.is_some()
    }

    /// The listing's first page: it states the facts of the whole listing.
    pub(super) fn first(&self) -> bool {
        self.before == 0 && self.start == 0
    }

    /// The first page of the listing's whole selection: what a summary of
    /// it is stated on (the first page of a streamed walk's last window).
    pub(super) fn states_listing(&self) -> bool {
        self.start == 0 && self.next_walk.is_none()
    }

    /// The requested row lies past the end of the listing.
    pub(super) fn past_end(&self) -> bool {
        self.start > 0 && self.start >= self.total_entries
    }

    /// The `pagination` block: shown when the listing has another page or
    /// this one is not its first (the response layer words a page past the
    /// end and leads back to the first). An open window states no total.
    pub(super) fn paginate(&self, value: &mut Value) {
        if self.has_more() || !self.first() {
            let offset = self.before + self.start;
            let facts = if self.next_walk.is_some() {
                octocode_runtime_base::response::pages::PageFacts::open(
                    offset,
                    self.entries.len(),
                    true,
                )
            } else {
                octocode_runtime_base::response::pages::PageFacts::counted(
                    offset,
                    self.entries.len(),
                    self.before + self.total_entries,
                )
            };
            value["pagination"] = facts.out_of_range(self.past_end()).to_value();
        }
    }
}

/// Where the query's page starts: its `rowOffset`, the first row without
/// one.
pub(super) fn row_offset(query: &GhStructureQueryTree) -> usize {
    query.row_offset.map_or(0, |offset| {
        octocode_engine::num::saturating_usize(offset.get())
    })
}

/// Rows from the start of `rest` that may fit `window`: through the first
/// one past it when each is priced at the least its entry can cost (its name
/// as one JSON string); the page lists fewer.
pub(super) fn fit_candidates(rest: &[TreeEntry], window: usize) -> usize {
    let mut used = 0usize;
    for (at, entry) in rest.iter().enumerate() {
        used = used.saturating_add(entry_cost(entry));
        if used > window {
            return at + 1;
        }
    }
    rest.len()
}

/// File and folder counts of the whole listing (never one page's share), and
/// the bytes of the files whose size the provider states. A symlink counts
/// as a file, as in every listing of this tool.
pub(super) fn summary<'a>(entries: impl IntoIterator<Item = &'a TreeEntry>) -> Value {
    let (mut files, mut dirs) = (0usize, 0usize);
    let mut bytes = Some(0u64);
    for entry in entries {
        if entry.kind == EntryKind::Dir {
            dirs += 1;
        } else {
            files += 1;
            bytes = bytes.and_then(|total| total.checked_add(entry.size?));
        }
    }
    let mut summary = json!({"fileCount": files, "dirCount": dirs});
    if let Some(bytes) = bytes {
        summary["bytes"] = json!(bytes);
    }
    summary
}

/// Provider limits and skipped entries of the walk, stated on the page. A
/// limit's `terminalLimitReached` code is the shared coverage code
/// ([`octocode_runtime_base::response::paging::terminal_limit`]), never restated here.
pub(super) fn disclose_limits(traversal: &Traversal, page: &ListingPage<'_>, value: &mut Value) {
    use octocode_runtime_base::response::paging::{mark_partial, terminal_limit};
    if traversal.contents_limit {
        terminal_limit(
            value,
            octocode_runtime_base::response::paging::PartialReason::ProviderContentsLimit,
            &[],
        );
        // The limit's value: `partialReasons` already names the reason.
        value["providerLimit"] = json!({"maxEntriesPerDirectory": CONTENTS_LIMIT});
    }
    if !traversal.omitted.is_empty() && page.start == 0 {
        // A submodule has no listable content: name it instead of silently
        // dropping it, once per listing.
        value["omitted"] = json!(traversal.omitted);
    }
    if traversal.missed() {
        mark_partial(
            value,
            octocode_runtime_base::response::paging::PartialReason::PartialTreeFailures,
            &[],
        );
    }
    // What stays unread, counted: the retry is the row's `next`, unrepeated.
    if traversal.failed_subtrees > 0 {
        octocode_runtime_base::response::paging::push_warnings(
            value,
            [format!(
                "{} folder(s) could not be read: their entries are missing.",
                traversal.failed_subtrees
            )],
        );
    }
    if traversal.unchecked > 0 {
        octocode_runtime_base::response::paging::push_warnings(
            value,
            [format!(
                "{} file(s) left out: their folder's git tree did not answer.",
                traversal.unchecked
            )],
        );
    }
}

/// A directory past GitHub's Contents listing limit is complete only in a
/// checkout: the clone of the listed path at the listed commit.
pub(super) fn clone_lead(query: &GhStructureQueryTree, scope: &Scope, commit_sha: &str) -> Value {
    crate::gh_shared::RepoPath {
        owner: query.owner.as_str(),
        repo: query.repo.as_str(),
        path: &scope.path,
        reference: Some(commit_sha),
    }
    .lead(ToolId::GhCloneRepo)
    .build()
}

/// Whether the listing ranks its files by size. Ranking still determines
/// traversal depth even when the result offers no optional read advice.
pub(super) fn ranks_by_size(query: &GhStructureQueryTree) -> bool {
    sort_key(&query.sort).0 == SortKey::Bytes
}

/// What a tree listing ranks by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SortKey {
    Path,
    Bytes,
}

/// The key and order of `sort`, whichever form states them: each form holds
/// its keys and the order the contract gives an omitted `order` for them.
pub(super) fn sort_key(
    sort: &octocode_contract_types::GhStructureTreeSort,
) -> (SortKey, octocode_contract_types::SortOrder) {
    use octocode_contract_types::GhStructureTreeSort as Sort;
    match sort {
        Sort::Ascending(path) => (SortKey::Path, path.order),
        Sort::Descending(bytes) => (SortKey::Bytes, bytes.order),
    }
}

/// Listing rows by directory, built in one pass in the folder-group form
/// every listing publishes (structureSearch's `named_rows`): each entry is
/// named by its repository path, never from the row's `path`. An entry at
/// the repository root is its name; a directory with several entries on the
/// page is a `{dir, files}` group whose `dir` is its repository path (the
/// response states it as `{"<dir>/": [names]}`, entry path = folder +
/// name), and a directory with one is that entry's repository path
/// ([`response_groups`]). The root's entries lead; the other directories follow
/// in path order, and names sort within each. Each
/// listed entry carries its facts in the structureSearch entry form,
/// `"<name> (<fields>)"` (the last `" ("` opens them): a file its size in
/// bytes; a folder is named `"<name>/"`, with its count when it has one
/// ([`folder_counts`]).
pub(super) fn build_structure(
    entries: &[TreeEntry],
    targets: &LinkTargets,
    counts: &FolderCounts,
) -> Vec<Value> {
    let mut named = entries
        .iter()
        .map(|entry| {
            let (dir, name) = named(&entry.path);
            (dir, name, entry)
        })
        .collect::<Vec<_>>();
    named.sort_unstable_by(|left, right| {
        (left.0 != ".")
            .cmp(&(right.0 != "."))
            .then(left.0.cmp(right.0))
            .then(left.1.cmp(right.1))
    });
    response_groups(
        named
            .into_iter()
            .map(|(dir, name, entry)| (dir, entry_line(entry, name, targets, counts))),
    )
}

/// A repository path's directory (`"."` at the repository root) and its
/// name.
fn named(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or((".", path))
}

/// Already in display order. A normal listing sorted siblings together,
/// while a ranked listing must keep non-adjacent runs separate. Borrow
/// directory names and allocate a group only for a run with two or more rows.
fn response_groups<'a>(entries: impl IntoIterator<Item = (&'a str, Value)>) -> Vec<Value> {
    let mut entries = entries.into_iter().peekable();
    let mut rows = Vec::new();
    while let Some((dir, text)) = entries.next() {
        if dir == "." || !text.is_string() {
            rows.push(text);
        } else if let Some((_, second)) =
            entries.next_if(|(next, row)| *next == dir && row.is_string())
        {
            let mut files = vec![text, second];
            while let Some((_, item)) =
                entries.next_if(|(next, row)| *next == dir && row.is_string())
            {
                files.push(item);
            }
            let mut group = json!({"dir": dir});
            group["files"] = Value::Array(files);
            rows.push(group);
        } else if let Value::String(name) = text {
            rows.push(Value::String(
                octocode_runtime_base::response::groups::path_of(dir, &name),
            ));
        }
    }
    rows
}

/// The target path of each listed symlink, by the link's repository path.
pub(super) type LinkTargets = std::collections::BTreeMap<String, String>;

/// The entries each listed folder holds, by its repository path: stated
/// for a folder the page does not open ([`folder_counts`]).
pub(super) type FolderCounts = std::collections::BTreeMap<String, usize>;

/// What each folder of `page` the page does not open holds: every entry
/// below it at every depth, whatever the listing's filters keep
/// ([`Traversal::real_counts`]), for a folder whose whole subtree the walk
/// read ([`Traversal::whole`]) and none of whose entries this page lists,
/// whether the depth or the page cut them. A folder whose subtree no read
/// covered states nothing: no read is made for a count.
pub(super) fn folder_counts(page: &[TreeEntry], traversal: &Traversal) -> FolderCounts {
    let covered = |dir: &str| {
        traversal.whole.contains("")
            || traversal.whole.contains(dir)
            || folders_above(dir).any(|ancestor| traversal.whole.contains(ancestor))
    };
    let mut counts = page
        .iter()
        .filter(|entry| entry.kind == EntryKind::Dir && covered(&entry.path))
        .map(|entry| (entry.path.clone(), 0))
        .collect::<FolderCounts>();
    for entry in page {
        for folder in folders_above(&entry.path) {
            counts.remove(folder);
        }
    }
    if counts.is_empty() {
        return counts;
    }
    if let Some(real) = &traversal.real_counts {
        for (folder, count) in &mut counts {
            *count = real.get(folder).copied().unwrap_or(0);
        }
        return counts;
    }
    for entry in traversal.entries.iter().chain(&traversal.deeper) {
        for folder in folders_above(&entry.path) {
            if let Some(count) = counts.get_mut(folder) {
                *count += 1;
            }
        }
    }
    counts
}

/// Count only folders that could be listed. Their children count even
/// below the depth and before filtering. Allocate a key once per folder,
/// never once per ancestor of each file in the tree.
pub(super) fn real_counts(traversal: &Traversal) -> std::collections::HashMap<String, usize> {
    let mut counts = traversal
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::Dir)
        .map(|entry| (entry.path.clone(), 0))
        .collect::<std::collections::HashMap<_, _>>();
    if !counts.is_empty() {
        for entry in traversal.entries.iter().chain(&traversal.deeper) {
            for folder in folders_above(&entry.path) {
                if let Some(count) = counts.get_mut(folder) {
                    *count += 1;
                }
            }
        }
    }
    counts
}

/// The folders above a repository path, deepest last: `a/b/c` → `a`, `a/b`.
fn folders_above(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/')
        .filter_map(move |(at, _)| path.get(..at))
}

/// One entry in the structureSearch form: a file its size, a folder a
/// trailing `/` and the entries it holds when it states them
/// ([`folder_counts`]), a symlink `link -> <target>` (`link` alone when its
/// target could not be read).
fn entry_line(
    entry: &TreeEntry,
    name: &str,
    targets: &LinkTargets,
    counts: &FolderCounts,
) -> Value {
    Value::String(match entry.kind {
        EntryKind::File => match entry.size {
            Some(size) => format!("{name} ({size})"),
            // Keep a literal suffix such as " (3)" out of the fields slot.
            None if octocode_runtime_base::response::groups::entry_fields(&entry.path)
                .is_some() =>
            {
                format!("{name} (size unknown)")
            }
            None => name.to_owned(),
        },
        EntryKind::Dir => match counts.get(&entry.path) {
            Some(count) => format!("{name}/ ({count})"),
            None => format!("{name}/"),
        },
        EntryKind::Link => match targets.get(&entry.path) {
            // A second field delimiter makes the link name and target
            // indistinguishable. Keep this row self-contained at its rank.
            Some(target) if target.starts_with('(') || target.contains(" (") => {
                return json!({"path":entry.path, "symlinkTarget":target});
            }
            Some(target) => format!("{name} (link -> {target})"),
            None => format!("{name} (link)"),
        },
    })
}

/// The target of each symlink among `entries`: the link's own git blob is
/// its target path, so the read names where the link points without
/// requesting any byte of the target. A link whose blob cannot be read is
/// listed without a target.
pub(super) async fn link_targets(
    provider: &GitHubProvider,
    owner_repo: (&str, &str),
    entries: &[TreeEntry],
    context: &RequestContext,
) -> Result<LinkTargets, ProviderError> {
    use futures_util::StreamExt as _;
    // The blob contains the link text, independent of the link's location.
    // Filter before grouping so an allowed sibling never reveals a withheld path.
    let mut links = std::collections::BTreeMap::<&str, Vec<&str>>::new();
    for entry in entries {
        if entry.kind == EntryKind::Link
            && let Some(oid) = entry.oid.as_deref()
            && !octocode_runtime_base::policy::discovery::is_sensitive_repository_file(&entry.path)
        {
            links.entry(oid).or_default().push(&entry.path);
        }
    }
    let reads = links.into_iter().map(|(oid, paths)| async move {
        (paths, link_target(provider, owner_repo, oid, context).await)
    });
    let mut answers = futures_util::stream::iter(reads).buffered(read_concurrency(provider));
    let mut targets = LinkTargets::new();
    while let Some((paths, answer)) = answers.next().await {
        match answer {
            Ok(Some(target)) => {
                if let Some((last, others)) = paths.split_last() {
                    for path in others {
                        targets.insert((*path).to_owned(), target.clone());
                    }
                    targets.insert((*last).to_owned(), target);
                }
            }
            Ok(None) => {}
            Err(error) if error.is_cancelled_or_timed_out() => return Err(error),
            Err(_) => {}
        }
    }
    Ok(targets)
}

async fn link_target(
    provider: &GitHubProvider,
    (owner, repo): (&str, &str),
    oid: &str,
    context: &RequestContext,
) -> Result<Option<String>, ProviderError> {
    use base64::Engine as _;
    let url = provider
        .transport
        .endpoint()
        .rest(&["repos", owner, repo, "git", "blobs", oid])?;
    let page = provider
        .transport
        .execute(octocode_github::RequestSpec::get(url), context)
        .await?;
    let blob = serde_json::from_slice::<Value>(&page.body).ok();
    let target = blob
        .as_ref()
        .and_then(|blob| blob["content"].as_str())
        .and_then(|content| {
            let packed: String = content.split_whitespace().collect();
            base64::engine::general_purpose::STANDARD
                .decode(packed)
                .ok()
        })
        .and_then(|bytes| link_text(&bytes));
    Ok(target)
}

/// The target a link's blob holds; `None` for bytes no file system takes as
/// one.
pub(super) fn link_text(bytes: &[u8]) -> Option<String> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|target| !target.is_empty() && target.len() < 4096 && !target.contains('\0'))
        .map(str::to_owned)
}

/// Rank a path-ordered listing by `sort`; `false` when it asks for the path
/// order the listing already has. `sizeBytes` ranks the files whose size the
/// provider states, the rest (folders) after them; `path` descending is the
/// listing reversed. Equal sizes keep path order, so every page of one commit
/// cuts the same rank.
pub(super) fn rank(
    entries: &mut [TreeEntry],
    sort: &octocode_contract_types::GhStructureTreeSort,
) -> bool {
    use SortKey as By;
    use octocode_contract_types::SortOrder;
    let size = |entry: &TreeEntry| entry.size.filter(|_| entry.kind == EntryKind::File);
    match sort_key(sort) {
        (By::Path, SortOrder::Asc) => return false,
        (By::Path, SortOrder::Desc) => entries.reverse(),
        (By::Bytes, order) => entries.sort_by(|left, right| {
            let (left_size, right_size) = (size(left), size(right));
            let sized = match order {
                SortOrder::Asc => left_size.cmp(&right_size),
                SortOrder::Desc => right_size.cmp(&left_size),
            };
            left_size
                .is_none()
                .cmp(&right_size.is_none())
                .then(sized)
                .then_with(|| left.path.cmp(&right.path))
        }),
    }
    true
}

/// Rows of a ranked listing ([`rank`]), in rank order, named by repository
/// path as [`build_structure`] names them: each run of adjacent entries of
/// one directory is a `{dir, files}` group (a run of one its path,
/// [`response_groups`]), and a directory the rank returns to opens a new row, as
/// structureSearch lists a metric rank.
pub(super) fn ranked_structure(
    entries: &[TreeEntry],
    targets: &LinkTargets,
    counts: &FolderCounts,
) -> Vec<Value> {
    response_groups(entries.iter().map(|entry| {
        let (dir, name) = named(&entry.path);
        (dir, entry_line(entry, name, targets, counts))
    }))
}

pub(super) fn relative(path: &str, root: &str) -> String {
    if root.is_empty() {
        path.to_owned()
    } else {
        path.strip_prefix(root)
            .unwrap_or(path)
            .trim_start_matches('/')
            .to_owned()
    }
}

pub(super) fn attach_continuations(
    value: &mut Value,
    query: &GhStructureQueryTree,
    scope: &Scope,
    page: &ListingPage<'_>,
    retry_tree: bool,
    materialize_resume: Option<MaterializeResume>,
) -> Result<(), ProviderError> {
    if let Some(resume) = materialize_resume {
        let mut next_query = query_row(query, &["rowOffset"]);
        next_query["materialize"] = json!(true);
        next_query["materializeOffset"] = json!(resume.offset);
        value["calls"]["continueMaterialize"] = continuation(next_query);
        mark_materialize_partial(value);
    }
    // A streamed walk's next window, once this one is listed: the reads so
    // far replayed, the walk going on.
    if let Some(reads) = page.next_walk.filter(|_| !page.window_has_more()) {
        if let Some(call) = octocode_runtime_base::response::collection::continued_page(
            ToolId::GhStructure,
            query_row(query, &["rowOffset"]),
            "walkOffset",
            reads,
            &[],
        ) {
            octocode_runtime_base::response::collection::insert_row_walk(
                value,
                ToolId::GhStructure,
                call,
            );
        }
    } else if page.has_more() && !page.entries.is_empty() {
        // A resumed materialization writes files without listing any entries.
        // Only an advancing listing can issue a positive rowOffset.
        let mut next_query = query_row(query, &[]);
        if query.materialize == Some(true)
            && let Some(row) = next_query.as_object_mut()
        {
            row.remove("materialize");
            row.remove("materializeOffset");
            // `materialize` chose this listing's depth when no `maxDepth` did:
            // without it, the next page would cut a shallower listing.
            row.insert("maxDepth".to_owned(), json!(scope.depth));
        }
        if let Some(call) = octocode_runtime_base::response::collection::continued_page(
            ToolId::GhStructure,
            next_query,
            "rowOffset",
            page.start + page.entries.len(),
            &[],
        ) {
            octocode_runtime_base::response::collection::insert_row_walk(
                value,
                ToolId::GhStructure,
                call,
            );
        }
    }
    // The same page again: from its own row, the first page without one.
    if retry_tree {
        let call = if page.first() {
            Some(
                octocode_runtime_base::response::result::Continuation::continued(
                    ToolId::GhStructure,
                    query_row(query, &["rowOffset"]),
                ),
            )
        } else {
            octocode_runtime_base::response::collection::continued_page(
                ToolId::GhStructure,
                query_row(query, &[]),
                "rowOffset",
                page.start,
                &[],
            )
        };
        if let Some(call) = call {
            value["calls"]["retry"] = call.build();
        }
    }
    Ok(())
}

/// An exact `ghStructure` call of `query` (a page, retry or ref listing).
pub(super) fn continuation(query: Value) -> Value {
    octocode_runtime_base::response::result::Continuation::continued(ToolId::GhStructure, query)
        .build()
}

pub(super) fn structure_is_empty(value: &Value) -> bool {
    value
        .get("files")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty)
}
