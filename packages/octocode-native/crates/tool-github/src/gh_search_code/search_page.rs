//! One merged page across the `matchString` searches, with
//! repeats from earlier pages dropped and the files the path filters leave
//! out counted.
use super::filters::{LeftOut, PathFilters};
use super::listed::{Listed, Seen, digest};
use super::query::{self, Ask, PathAs};
use super::{GhSearchCodeQuery, GhSearchCodeQueryMatchInItem, Withholds, per_search};
use crate::gh_shared::SearchWindow;
use crate::gh_shared::text::file_text;
use octocode_github::{
    CodeSearchItem, CodeSearchPage, CodeSearchRequest, ContentRequest, GitHubProvider,
    ProviderError, ProviderErrorKind, ProviderErrorReason, RequestContext, SearchRepository,
    Spelling,
};
use std::collections::HashSet;

/// One merged page across `matchString`: GitHub code search has no OR, so
/// each alternative is its own indexed search ([`query::scopes`]) of
/// `floor(limit / k)` files a GitHub page ([`per_search`]). Page 1 lists
/// page 1 of every search; their totals lay out the later pages, which take
/// the searches' remaining GitHub pages `k` at a time, page by page in
/// the searches' order ([`later_pages`]). A search that has run out is never
/// asked for a later page, a page holds at most `limit` files while every
/// search lists more than one a page, and every GitHub page is on exactly
/// one merged page: lossless. One search's page N is its GitHub page N. A later page
/// lays itself out from the totals its continuation carries ([`Listed`]),
/// refreshed by each search page it reads; a page asked for directly has no
/// carried totals and reads page 1 of every search for them.
pub(super) struct SearchPage {
    /// The files this page lists: GitHub's, less those an earlier page of
    /// the walk already listed (with those an earlier part of this page
    /// showed, [`SearchPage::was_shown`]).
    pub(super) items: Vec<octocode_github::CodeSearchItem>,
    /// Files GitHub returned for the page, before repeats were dropped.
    pub(super) fetched: usize,
    /// Repeats dropped: files an earlier page (or this one) already listed.
    pub(super) dropped: usize,
    /// Every file the walk has listed through this page ([`Listed`]).
    pub(super) listed: Listed,
    /// Reachable results (each search's window ends at its last whole
    /// page within 1,000 results).
    pub(super) total: usize,
    pub(super) pages: usize,
    /// GitHub's match counts, summed over the merged searches.
    pub(super) matched: usize,
    pub(super) incomplete: bool,
    /// Organizations SAML enforcement withheld from the merged searches.
    pub(super) sso_partial: Vec<u64>,
    /// The file a repo-scoped `path` names when the page was answered from
    /// its read, with no code search ([`file_page`]).
    pub(super) read: Option<FileRead>,
    /// The last merged page this response read: `current`, or a later one
    /// when the path filters thinned the page and it was refilled
    /// ([`search_as`]). The walk resumes after it.
    pub(super) last: usize,
    /// The files GitHub returned that each path filter left out.
    pub(super) left_out: LeftOut,
    /// The merged searches overlap (several `matchString` alternatives): a
    /// file one already listed is no shift of the results.
    pub(super) overlapping: bool,
}

/// A repo-scoped `path` read in place of a code search ([`probe_path`]).
pub(super) struct FileRead {
    /// The verified bytes of a matching probe and its symlink target, if any.
    /// Kept only until the line plan has scanned this same row.
    pub(super) source: Option<(octocode_github::ContentResponse, Option<String>)>,
    /// The commit it was read at.
    pub(super) commit: String,
    /// The path read: the row's own, or the path the commit holds in another
    /// case of its parts ([`path_in_any_case`]).
    pub(super) path: String,
    /// Whether a file is at `path`: false when the default branch's head
    /// holds nothing at the row's path in any case of its parts.
    pub(super) found: bool,
    /// The deepest folder on the row's path the commit holds
    /// (case-corrected; `""` is the root): the listing a miss routes to.
    pub(super) directory: String,
    /// A file whose body is over the read bound: none of it was scanned,
    /// so the page claims neither a hit nor an absence.
    pub(super) unscanned: Option<Unscanned>,
    /// Which of the row's tests the file fails ([`unmet`]): none on a hit.
    pub(super) unmet: Unmet,
}

/// The row's tests a file that was read whole fails, and the terms it holds.
#[derive(Default)]
pub(super) struct Unmet {
    /// The fields its name does not pass.
    pub(super) name: Vec<&'static str>,
    /// The keywords it lacks.
    pub(super) keywords: Vec<String>,
    /// The excluded terms it holds.
    pub(super) excluded: Vec<String>,
    /// The `matchString` alternatives, when it holds none of them.
    pub(super) alternatives: Vec<String>,
    /// The keywords and alternatives its text holds.
    pub(super) held: Vec<String>,
}

impl Unmet {
    /// Whether the file passes every test of the row.
    fn none(&self) -> bool {
        self.name.is_empty()
            && self.keywords.is_empty()
            && self.excluded.is_empty()
            && self.alternatives.is_empty()
    }
}

/// A file over the read bound ([`super::lines::read_bound`]): its size from
/// its folder's git tree (`None`: the tree did not state it) and the bound.
#[derive(Clone, Copy)]
pub(super) struct Unscanned {
    pub(super) size: Option<u64>,
    pub(super) bound: usize,
}

/// The GitHub pages (search index, page number) merged page `current`
/// (≥ 2) lists, given each search's page count: pages 2 and on of every
/// search that has them, page by page, `searches` to a merged page.
pub(super) fn later_pages(pages: &[usize], current: usize) -> Vec<(usize, usize)> {
    let per = pages.len().max(1);
    let deepest = pages.iter().copied().max().unwrap_or(0);
    (2..=deepest)
        .flat_map(|page| {
            pages
                .iter()
                .enumerate()
                .filter(move |&(_, &count)| count >= page)
                .map(move |(search, _)| (search, page))
        })
        .skip((current.saturating_sub(2)).saturating_mul(per))
        .take(per)
        .collect()
}

/// Merged pages of searches with these page counts: page 1, then the
/// later GitHub pages `searches` at a time; none when every search is empty.
pub(super) fn merged_pages(pages: &[usize]) -> usize {
    if pages.iter().all(|&count| count == 0) {
        return 0;
    }
    let later: usize = pages.iter().map(|count| count.saturating_sub(1)).sum();
    1 + later.div_ceil(pages.len().max(1))
}

/// Merged page `current` of the search. A `path` names a folder or a file,
/// and GitHub's `path:` matches only a folder. A repo-scoped `path` is read
/// first ([`probe_path`]): a file answers the row from its own bytes with no
/// code search, a folder runs the one folder search. A path the read cannot
/// type searches as a folder, then, when that finds nothing, once more as
/// the file it names ([`PathAs::File`]). A page that finds nothing is asked
/// once more in its other form ([`Ask::Again`]) while the quota has room for
/// it without waiting: GitHub answers one form of a search with nothing
/// where the other finds the file. Neither empty form proves an absence
/// ([`super::page_facts::index_returned_nothing`]).
pub(super) async fn search_page(
    provider: &GitHubProvider,
    query: &GhSearchCodeQuery,
    current: usize,
    per: usize,
    context: &RequestContext,
    withholds: Withholds<'_>,
    pinned: Option<&str>,
) -> Result<SearchPage, ProviderError> {
    // A pattern that does not compile is refused before anything is read.
    let filters = PathFilters::of(query)?;
    let at = Probe {
        current,
        pinned,
        filters: &filters,
    };
    let kind = probe_path(provider, query, at, context, withholds).await?;
    if let PathKind::File(page) = kind {
        return Ok(*page);
    }
    let at = Paging {
        current,
        per,
        ask: Ask::First,
    };
    let search = |path_as, at| search_as(provider, query, path_as, at, context, &filters);
    let folder = search(PathAs::Folder, at).await?;
    if folder.found() {
        return Ok(folder);
    }
    let typed = query.path.is_none() || matches!(kind, PathKind::Folder);
    let empty = if typed {
        folder
    } else {
        let file = search(PathAs::File, at).await?;
        if file.found() {
            return Ok(file);
        }
        file
    };
    let searches = query::scopes(query, Ask::Again).len();
    if provider.transport.code_search_room(context) < searches {
        return Ok(empty);
    }
    let at = Paging {
        ask: Ask::Again,
        ..at
    };
    let again = search(PathAs::Folder, at).await?;
    Ok(if again.found() { again } else { empty })
}

/// What a path probe reads at: the merged page asked for, the commit the
/// row's `ref` already resolved to (`None`: resolve it, or the default
/// branch), and the path filters.
#[derive(Clone, Copy)]
struct Probe<'a> {
    current: usize,
    pinned: Option<&'a str>,
    filters: &'a PathFilters,
}

/// The merged page a response starts at, the files a page holds and the
/// form its searches are sent in.
#[derive(Clone, Copy)]
struct Paging {
    current: usize,
    per: usize,
    ask: Ask,
}

/// What a row's `path` names, as one read of it says.
enum PathKind {
    /// A file, or nothing at the default branch's head: the page answered
    /// from that read ([`file_page`]).
    File(Box<SearchPage>),
    /// A folder: the folder search alone answers it.
    Folder,
    /// No repo-scoped path, or a read that cannot type it (missing at a
    /// requested ref, withheld, binary, over the scan bound, a failed read):
    /// the searches decide.
    Undecided,
}

/// How one read of a path at a commit types it.
enum Read {
    /// A file, with its text and blob.
    File(octocode_github::ContentResponse, Option<String>),
    Folder,
    /// Nothing at the path at that commit.
    Missing,
    /// A file whose body is over the read bound: never downloaded whole.
    TooLarge,
    /// Not typed: withheld, binary, or a failed read.
    Unread,
}

/// Read a repo-scoped row's `path` at its `ref` (the default branch when it
/// has none) before any code search. GitHub's `path:` never matches a
/// file's own path, so a searched file costs a folder search and a file
/// search of the code-search quota (10 a minute); its bytes answer the same
/// row from the core quota: the file matches when it holds every keyword
/// ([`unmet`]), and its lines are then listed from the same read. A
/// path missing at the default branch's head, the one branch the index
/// covers, is matched as the code search matches it, in any case of its
/// parts ([`path_in_any_case`]); with no such path the row is answered empty
/// from that read.
async fn probe_path(
    provider: &GitHubProvider,
    query: &GhSearchCodeQuery,
    Probe {
        current,
        pinned,
        filters,
    }: Probe<'_>,
    context: &RequestContext,
    withholds: Withholds<'_>,
) -> Result<PathKind, ProviderError> {
    let (Some(repo), Some(path)) = (
        query.repo.as_deref(),
        query.path.as_deref().map(|path| path.trim_matches('/')),
    ) else {
        return Ok(PathKind::Undecided);
    };
    // A path the policy withholds is never read: the searches list it by
    // path only, as every hit of it is listed.
    if path.is_empty() || withholds(path) {
        return Ok(PathKind::Undecided);
    }
    let owner = query.owner.as_str();
    let reference = super::code_output::requested_ref(query);
    // A ref the row already resolved is read at that commit.
    let (resolved, at_head) = match (pinned, reference) {
        (Some(commit), _) => (Ok(commit.to_owned()), AtHead::Unknown),
        // A folder needs no commit: the folder search answers it. The
        // default branch's head is resolved beside its listing of the
        // path's folder, and a folder there is searched without waiting for
        // the head.
        (None, None) => {
            let head = Box::pin(provider.resolve_reference(owner, repo, None, context));
            let listed = Box::pin(typed_at_head(provider, owner, repo, path, context));
            match futures_util::future::select(head, listed).await {
                futures_util::future::Either::Left((resolved, listed)) => match listed.await {
                    AtHead::Folder => return Ok(PathKind::Folder),
                    at_head => (resolved, at_head),
                },
                futures_util::future::Either::Right((AtHead::Folder, _)) => {
                    return Ok(PathKind::Folder);
                }
                futures_util::future::Either::Right((at_head, head)) => (head.await, at_head),
            }
        }
        (None, Some(_)) => (
            provider
                .resolve_reference(owner, repo, reference, context)
                .await,
            AtHead::Unknown,
        ),
    };
    let commit = match resolved {
        Ok(commit) => commit,
        Err(error) if error.is_cancelled_or_timed_out() => return Err(error),
        Err(_) => return Ok(PathKind::Undecided),
    };
    let at = Target {
        owner,
        repo,
        commit: &commit,
    };
    // A path the head lists as a regular file is read as a page of hits is:
    // one GraphQL request at the commit keeps its contents with the proof
    // that no link is on its path, so the read below sends nothing (by REST
    // it asks the commit's folder tree, then the contents). Any other path
    // is read as before: a GraphQL read would not vouch for a folder, a link
    // or a missing path, so it would only add a request there.
    if matches!(at_head, AtHead::File) {
        let paths = [path.to_owned()];
        if let Some(error) = provider
            .warm_files_at_commits(
                &[octocode_github::FilesAtCommit {
                    owner,
                    repo,
                    commit: &commit,
                    paths: &paths,
                }],
                context,
            )
            .await
        {
            return Err(error);
        }
    }
    let (path, read) = match read_path(provider, at, path, context, withholds).await? {
        Read::Missing if reference.is_none() => {
            match path_in_any_case(provider, at, path, context).await {
                Case::Absent(directory) => {
                    let read = FileRead {
                        source: None,
                        commit: commit.clone(),
                        path: path.to_owned(),
                        found: false,
                        directory,
                        unscanned: None,
                        unmet: Unmet::default(),
                    };
                    return Ok(PathKind::File(Box::new(file_page(
                        query, current, None, read,
                    ))));
                }
                Case::Unknown => return Ok(PathKind::Undecided),
                Case::Folder => return Ok(PathKind::Folder),
                // The listed name is read as the row's own path is.
                Case::File(listed) if !withholds(&listed) => {
                    let read = read_path(provider, at, &listed, context, withholds).await?;
                    (listed, read)
                }
                Case::File(_) => return Ok(PathKind::Undecided),
            }
        }
        read => (path.to_owned(), read),
    };
    // A confirmed file rejected by path has no text evidence to check or
    // recover, even when its body would exceed the read bound.
    if matches!(read, Read::File(..) | Read::TooLarge)
        && let Some(filter) = filters.leaves_out(&path)
    {
        let read = FileRead {
            source: None,
            commit: commit.clone(),
            path,
            found: true,
            directory: String::new(),
            unscanned: None,
            unmet: Unmet::default(),
        };
        let mut page = file_page(query, current, None, read);
        page.left_out.count(filter);
        return Ok(PathKind::File(Box::new(page)));
    }
    let (mut source, target) = match read {
        Read::File(source, target) => (source, target),
        Read::Folder => return Ok(PathKind::Folder),
        // A file too large to scan is answered from that read: neither a
        // hit nor an absence, and no code search, since the index holds no
        // file that large on github.com and lists no lines of one anywhere.
        Read::TooLarge => {
            let read = FileRead {
                source: None,
                unscanned: Some(Unscanned {
                    size: file_size(provider, at, &path, context).await,
                    bound: super::lines::read_bound(context).budget.max_body_bytes,
                }),
                commit: commit.clone(),
                path,
                found: true,
                directory: String::new(),
                unmet: Unmet::default(),
            };
            return Ok(PathKind::File(Box::new(file_page(
                query, current, None, read,
            ))));
        }
        Read::Missing | Read::Unread => return Ok(PathKind::Undecided),
    };
    let path = path.as_str();
    let Ok(text) = file_text(&source.bytes) else {
        return Ok(PathKind::Undecided);
    };
    let unmet = unmet(query, path, &text);
    drop(text);
    let hit = unmet.none().then(|| CodeSearchItem {
        name: path.rsplit('/').next().unwrap_or(path).to_owned(),
        path: path.to_owned(),
        sha: source.blob.take().unwrap_or_default(),
        // The commit rides `html_url` as an indexed hit's does, so the
        // row's lines are read from the same commit.
        html_url: format!("https://github.com/{owner}/{repo}/blob/{commit}/{path}"),
        repository: SearchRepository {
            full_name: format!("{owner}/{repo}"),
            html_url: format!("https://github.com/{owner}/{repo}"),
            url: String::new(),
            default_branch: String::new(),
        },
        text_matches: Vec::new(),
    });
    let read = FileRead {
        source: hit.is_some().then_some((source, target)),
        commit: commit.clone(),
        path: path.to_owned(),
        found: true,
        directory: String::new(),
        unscanned: None,
        unmet,
    };
    Ok(PathKind::File(Box::new(file_page(
        query, current, hit, read,
    ))))
}

/// What the default branch's head lists at a path: its parent folder's git
/// tree, read at `HEAD`, names it a `tree` (a folder) or a regular `blob`
/// GraphQL serves whole (a file). A link, a submodule, a larger blob, no
/// such entry or a failed read is no answer. Only a folder decides the
/// path's kind; a file only says that a read of it may go by GraphQL, and
/// the read at the resolved commit decides.
enum AtHead {
    Folder,
    File,
    Unknown,
}

/// The git file mode of a symlink, which GitHub lists as a `blob`.
const LINK_MODE: &str = "120000";

/// [`AtHead`] of `path`: one read of its parent folder's tree at `HEAD`.
async fn typed_at_head(
    provider: &GitHubProvider,
    owner: &str,
    repo: &str,
    path: &str,
    context: &RequestContext,
) -> AtHead {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let served_whole = u64::try_from(
        octocode_github::BLOB_TEXT_BYTES
            .min(super::lines::read_bound(context).budget.max_body_bytes),
    )
    .unwrap_or(u64::MAX);
    let reference = if folder.is_empty() {
        "HEAD".to_owned()
    } else {
        format!("HEAD:{folder}")
    };
    provider
        .transport
        .get_tree(
            &octocode_github::TreeRequest {
                owner: owner.to_owned(),
                repo: repo.to_owned(),
                reference,
                recursive: false,
            },
            context,
        )
        .await
        .ok()
        .and_then(|tree| {
            let entry = tree.tree.into_iter().find(|entry| entry.path == name)?;
            match entry.kind.as_str() {
                "tree" => Some(AtHead::Folder),
                "blob"
                    if entry.mode.as_deref() != Some(LINK_MODE)
                        && entry.size.is_some_and(|size| size <= served_whole) =>
                {
                    Some(AtHead::File)
                }
                _ => None,
            }
        })
        .unwrap_or(AtHead::Unknown)
}

/// The size of the file at `path`, as its folder's git tree at the commit
/// states it (the tree a read's link check asked for); `None` when the tree
/// does not answer or name it.
async fn file_size(
    provider: &GitHubProvider,
    at: Target<'_>,
    path: &str,
    context: &RequestContext,
) -> Option<u64> {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let reference = if folder.is_empty() {
        at.commit.to_owned()
    } else {
        format!("{}:{folder}", at.commit)
    };
    let tree = provider
        .transport
        .get_tree(
            &octocode_github::TreeRequest {
                owner: at.owner.to_owned(),
                repo: at.repo.to_owned(),
                reference,
                recursive: false,
            },
            context,
        )
        .await
        .ok()?;
    tree.tree
        .into_iter()
        .find(|entry| entry.path == name && entry.kind == "blob")?
        .size
}

/// The repository and commit a probe reads at.
#[derive(Clone, Copy)]
struct Target<'a> {
    owner: &'a str,
    repo: &'a str,
    commit: &'a str,
}

/// One read of `path` at the target's commit, typed ([`Read`]).
async fn read_path(
    provider: &GitHubProvider,
    at: Target<'_>,
    path: &str,
    context: &RequestContext,
    withholds: Withholds<'_>,
) -> Result<Read, ProviderError> {
    let request = ContentRequest {
        owner: at.owner.to_owned(),
        repo: at.repo.to_owned(),
        path: path.to_owned(),
        reference: Some(at.commit.to_owned()),
    };
    let bounded = super::lines::read_bound(context);
    match provider
        .get_file_bytes_following_links(&request, &bounded, withholds)
        .await
    {
        Ok(Ok((content, target))) => Ok(Read::File(content, target)),
        Ok(Err(_)) => Ok(Read::Unread),
        Err(error)
            if error.is_cancelled_or_timed_out()
                || error.kind == ProviderErrorKind::Authentication =>
        {
            Err(error)
        }
        Err(error) if error.reason == Some(ProviderErrorReason::PathIsDirectory) => {
            Ok(Read::Folder)
        }
        Err(error) if error.kind == ProviderErrorKind::NotFound => Ok(Read::Missing),
        Err(error) if error.kind == ProviderErrorKind::ResponseTooLarge => Ok(Read::TooLarge),
        Err(_) => Ok(Read::Unread),
    }
}

/// What the commit holds at `path` in any case of its parts.
enum Case {
    /// A file at that path in another case, by its path.
    File(String),
    /// A folder at that path in another case: the folder search, which
    /// matches a path in any case, answers it.
    Folder,
    /// No such file or folder at the commit: the deepest folder on the path
    /// it holds (case-corrected).
    Absent(String),
    /// No folder listing settled it (a failed or truncated tree): the
    /// searches decide.
    Unknown,
}

/// What the commit holds at `path` in any case of its parts, as GitHub's
/// code search matches a path: the shared walk
/// ([`crate::gh_shared::locate_path_at`]) reads the path's
/// folder tree, the one a read's link check already asked for, and climbs
/// only while that folder is missing, so a miss names the folder a listing
/// will find.
async fn path_in_any_case(
    provider: &GitHubProvider,
    at: Target<'_>,
    path: &str,
    context: &RequestContext,
) -> Case {
    let place = crate::gh_shared::RepoPath {
        owner: at.owner,
        repo: at.repo,
        path,
        reference: Some(at.commit),
    };
    let Some(found) = crate::gh_shared::locate_path_at(provider, &place, at.commit, context).await
    else {
        return Case::Unknown;
    };
    if let Some(file) = found.file {
        return Case::File(file);
    }
    if found.truncated {
        return Case::Unknown;
    }
    let parts = |path: &str| path.split('/').filter(|part| !part.is_empty()).count();
    if parts(&found.directory) == parts(path) {
        return Case::Folder;
    }
    Case::Absent(found.directory)
}

/// The page of a row answered from the file its `path` names: that file
/// alone on page 1 when it matched, nothing on a later page.
fn file_page(
    query: &GhSearchCodeQuery,
    current: usize,
    hit: Option<CodeSearchItem>,
    read: FileRead,
) -> SearchPage {
    let found = usize::from(hit.is_some());
    let mut page = SearchPage {
        items: Vec::new(),
        fetched: 0,
        dropped: 0,
        listed: Listed::of(query.listed.as_deref().map(String::as_str), 1),
        total: found,
        pages: found,
        matched: found,
        incomplete: false,
        sso_partial: Vec::new(),
        read: Some(read),
        last: current,
        left_out: LeftOut::default(),
        overlapping: false,
    };
    if current == 1
        && let Some(item) = hit
    {
        page.fetched = 1;
        page.add_selected(item);
    }
    page
}

/// The row's tests the file at `path` fails, as the code index runs them:
/// its name passes `extensions` and `nameContains`, and every keyword and,
/// with `matchString`, one of its alternatives (case-insensitive; a phrase
/// whole) is in its text or its path, as `matchIn` says, and no excluded term
/// is.
fn unmet(query: &GhSearchCodeQuery, path: &str, text: &str) -> Unmet {
    let mut unmet = Unmet::default();
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    if !query.extensions.is_empty()
        && !query.extensions.iter().any(|wanted| {
            Some(
                wanted
                    .as_str()
                    .trim_start_matches('.')
                    .to_lowercase()
                    .as_str(),
            ) == extension
        })
    {
        unmet.name.push("extensions");
    }
    if let Some(part) = query.name_contains.as_ref()
        && !name.contains(&part.as_str().to_lowercase())
    {
        unmet.name.push("nameContains");
    }
    let content = query
        .match_in
        .contains(&GhSearchCodeQueryMatchInItem::Content)
        .then(|| text.to_lowercase());
    let in_path = query
        .match_in
        .contains(&GhSearchCodeQueryMatchInItem::Path)
        .then(|| path.to_lowercase());
    let within = |whole: &Option<String>, term: &str| {
        let folded = octocode_github::unquoted_search_keyword(term).to_lowercase();
        !folded.is_empty() && whole.as_ref().is_some_and(|whole| whole.contains(&folded))
    };
    let mut holds = |term: &str| {
        if within(&content, term) {
            let plain = octocode_github::unquoted_search_keyword(term);
            unmet.held.push(plain.to_owned());
            return true;
        }
        within(&in_path, term)
    };
    let owned = |term: &&str| (*term).to_owned();
    let (wanted, excluded) = query::terms(query);
    let (_, lacking): (Vec<_>, Vec<_>) = wanted.into_iter().partition(|term| holds(term));
    let alternatives = query::alternatives(query);
    let (found, missing): (Vec<_>, Vec<_>) = alternatives.iter().partition(|term| holds(term));
    unmet.keywords = lacking.iter().map(owned).collect();
    unmet.excluded = excluded
        .iter()
        .filter(|term| within(&content, term) || within(&in_path, term))
        .map(owned)
        .collect();
    if found.is_empty() {
        unmet.alternatives = missing.into_iter().map(owned).collect();
    }
    unmet
}

/// [`search_page`] with `path` read as `path_as`, from merged page
/// `at.current`. A page the path filters thinned below `at.per` files is
/// refilled from the next merged page while the search has one and its
/// searches can still start ([`refuse`]); else it is returned short, and the
/// walk resumes after the last page read ([`SearchPage::last`]).
async fn search_as(
    provider: &GitHubProvider,
    query: &GhSearchCodeQuery,
    path_as: PathAs,
    at: Paging,
    context: &RequestContext,
    filters: &PathFilters,
) -> Result<SearchPage, ProviderError> {
    let Paging { current, per, ask } = at;
    let scopes = query::scopes(query, ask);
    let per_search = per_search(per, scopes.len());
    let mut page = SearchPage {
        items: Vec::new(),
        fetched: 0,
        dropped: 0,
        listed: Listed::of(query.listed.as_deref().map(String::as_str), scopes.len()),
        total: 0,
        pages: 0,
        matched: 0,
        incomplete: false,
        sso_partial: Vec::new(),
        read: None,
        last: current,
        left_out: LeftOut::default(),
        overlapping: scopes
            .first()
            .zip(scopes.last())
            .is_some_and(|(first, last)| first.1 != last.1),
    };
    let searches = scopes
        .into_iter()
        .map(|(extension, alternative)| CodeSearchRequest {
            query: query::scoped(query, extension, alternative, path_as),
            page: 1,
            per_page: per_search,
            spelling: match ask {
                Ask::First => Spelling::First,
                Ask::Again => Spelling::Second,
            },
            include_fragments: query
                .match_in
                .contains(&GhSearchCodeQueryMatchInItem::Content),
        })
        .collect::<Vec<_>>();
    let merged = searches.len() > 1;
    // A later merged page is laid out by every search's match count: the
    // walk's carried counts, else page 1 of every search, read now.
    let (mut totals, reserved) = match page.listed.totals() {
        Some(carried) if merged && current > 1 => (carried.to_vec(), false),
        _ if merged && current > 1 => first_pages(provider, &searches, context, &mut page).await?,
        _ => (vec![0; searches.len()], false),
    };
    let reach_pages = |counts: &[usize]| {
        counts
            .iter()
            .map(|&count| SearchWindow::PageEnd.reach(count, per_search).pages)
            .collect::<Vec<_>>()
    };
    // Each filtered file counts once across alternatives and refills of
    // this logical page. Exclusions never enter the walk's listed state.
    let mut excluded = HashSet::new();
    let mut number = current;
    loop {
        let units = if merged && number > 1 {
            later_pages(&reach_pages(&totals), number)
        } else {
            (0..searches.len()).map(|search| (search, number)).collect()
        };
        let requests = units
            .iter()
            .map(|&(search, at)| page_of(&searches[search], at))
            .collect::<Vec<_>>();
        if number == current {
            if !reserved {
                refuse(provider, &requests, 0, context)?;
            }
        } else if filters.is_empty() {
            // OR searches often repeat the same file. Fill the space from
            // already held pages only, without spending another search.
            if provider
                .transport
                .code_search_unanswered(&requests, context)?
                != 0
            {
                break;
            }
        } else if refuse(provider, &requests, 0, context).is_err() {
            // No room for another search: the page is returned short.
            break;
        }
        // One at a time: the transport runs code searches in one lane (one
        // in flight, as GitHub asks), so a search after a failed one would
        // only spend quota.
        for (&(search, _), request) in units.iter().zip(&requests) {
            let mut data = send(provider, request, context).await?;
            totals[search] = data.total_count;
            data.items.retain(|item| path_as.keeps(query, &item.path));
            page.add(data, filters, &mut excluded);
        }
        page.last = number;
        // At exactly the requested count, check held slices for one more
        // distinct file before offering a cursor. A remainder stays in the
        // normal within-page continuation. Never probe a new provider page
        // for this lookahead (the unanswered check above).
        let filled = if filters.is_empty() {
            !page.overlapping || page.items.len() > per
        } else {
            page.items.len() >= per
        };
        if filled || number >= merged_pages(&reach_pages(&totals)) {
            break;
        }
        number += 1;
    }
    for &count in &totals {
        page.total += SearchWindow::PageEnd.reach(count, per_search).total;
        page.matched += count;
    }
    page.pages = merged_pages(&reach_pages(&totals));
    if merged {
        page.listed.set_totals(totals);
    }
    Ok(page)
}

/// One code search. GitHub's refusal of a long one says neither its length
/// nor the limit, so both are said with what makes up the length.
async fn send(
    provider: &GitHubProvider,
    search: &CodeSearchRequest,
    context: &RequestContext,
) -> Result<CodeSearchPage, ProviderError> {
    let sent = provider.transport.search_code(search, context).await;
    let length = search.query.len();
    sent.map_err(|mut error| {
        if error.status == Some(400) && length > query::SEARCH_BYTES {
            error.message = format!(
                "The search is {length} bytes long and GitHub takes {}: send fewer or shorter keywords, matchString entries, path or extensions.",
                query::SEARCH_BYTES
            )
            .into();
        }
        error
    })
}

/// `search` at GitHub page `number`.
fn page_of(search: &CodeSearchRequest, number: usize) -> CodeSearchRequest {
    CodeSearchRequest {
        page: number,
        ..search.clone()
    }
}

/// Refuse a row whose searches cannot all start before the deadline: each
/// GitHub page draws on the code-search quota, so it is refused before the
/// first is sent, not midway with the quota spent. Only the `requests` the
/// continuation's journal cannot answer count, with `later` more reads the
/// journal has not seen.
fn refuse(
    provider: &GitHubProvider,
    requests: &[CodeSearchRequest],
    later: usize,
    context: &RequestContext,
) -> Result<(), ProviderError> {
    let sends = provider
        .transport
        .code_search_unanswered(requests, context)?
        + later;
    match provider.transport.code_search_batch_refusal(sends, context) {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

/// Page 1 of every search lays out a later merged page. Reserve admission
/// for these reads and the later page before spending the first search slot.
async fn first_pages(
    provider: &GitHubProvider,
    searches: &[CodeSearchRequest],
    context: &RequestContext,
    page: &mut SearchPage,
) -> Result<(Vec<usize>, bool), ProviderError> {
    refuse(provider, searches, searches.len(), context)?;
    let mut totals = Vec::with_capacity(searches.len());
    for search in searches {
        let data = send(provider, search, context).await?;
        page.record_gaps(&data);
        totals.push(data.total_count);
    }
    Ok((totals, true))
}

impl SearchPage {
    /// Whether GitHub listed a file, or said it did not finish looking: a
    /// partial answer states its own gap.
    fn found(&self) -> bool {
        self.fetched > 0 || self.total > 0 || self.incomplete || !self.sso_partial.is_empty()
    }

    /// Even a page used only for its total can leave the merged walk incomplete.
    fn record_gaps(&mut self, data: &CodeSearchPage) {
        self.incomplete |= data.incomplete_results;
        for &organization in &data.sso_partial_organizations {
            if !self.sso_partial.contains(&organization) {
                self.sso_partial.push(organization);
            }
        }
    }

    /// Take one GitHub page's files, less those the walk already listed and
    /// those a path filter leaves out (counted).
    fn add(&mut self, data: CodeSearchPage, filters: &PathFilters, excluded: &mut HashSet<u64>) {
        self.record_gaps(&data);
        self.fetched += data.items.len();
        for item in data.items {
            if let Some(filter) = filters.leaves_out(&item.path) {
                if excluded.insert(digest(&item.repository.full_name, &item.path)) {
                    self.left_out.count(filter);
                }
                continue;
            }
            self.add_selected(item);
        }
    }

    fn add_selected(&mut self, item: CodeSearchItem) {
        match self.listed.insert(&item) {
            Seen::New | Seen::Shown => self.items.push(item),
            Seen::Repeat => self.dropped += 1,
        }
    }

    /// Whether an earlier part of this page showed `row` (its `owner`,
    /// `repo` and `path`): the page lists it again only to rank the rest.
    pub(super) fn was_shown(&self, row: &serde_json::Value) -> bool {
        let field = |name: &str| row.get(name).and_then(serde_json::Value::as_str);
        match (field("owner"), field("repo"), field("path")) {
            (Some(owner), Some(repo), Some(path)) => {
                self.listed.was_shown(&format!("{owner}/{repo}"), path)
            }
            _ => false,
        }
    }

    /// What a walk's page says when GitHub's results moved since the
    /// previous page (`before`, the match count it stated): `None` when
    /// nothing moved; else the warnings beside the `providerResultsShifted`
    /// reason. A file listed again (dropped here) loses no evidence and the
    /// reason states the shift, so only a changed match count is worded, with
    /// both counts: the walk keeps no ranks, so it cannot tell whether a file
    /// moved past it.
    pub(super) fn shift_warnings(&self, before: Option<usize>) -> Option<Vec<String>> {
        let changed = before.filter(|&before| before != self.matched);
        // Overlapping searches list a file more than once by design.
        let repeats = if self.overlapping { 0 } else { self.dropped };
        if repeats == 0 && changed.is_none() {
            return None;
        }
        Some(
            changed
                .map(|before| {
                    format!(
                        "GitHub's match count changed from {before} to {} between pages; with no ranks, the walk cannot tell whether a file moved past it; re-walk to confirm.",
                        self.matched,
                    )
                })
                .into_iter()
                .collect(),
        )
    }
}
