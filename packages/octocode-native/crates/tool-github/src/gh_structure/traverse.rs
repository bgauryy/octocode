//! The tree walk: the recursive git tree, else a folder-by-folder walk.
use super::*;
pub(super) mod contents;
mod entries;
pub(super) use contents::{Pace, Stream, WalkWindow, Walked, entry_cost, walk_contents};
pub(super) use entries::{entry_kind, missing_ref, not_a_directory, traversal_from_git_tree};
use entries::{file_oid, git_kind, note_unlisted, unlisted_kind};

/// Deepest level a listing may reach: every level (the contract bounds no
/// `maxDepth`), spelled as the largest depth a lead can carry.
pub(super) fn max_listing_depth() -> usize {
    octocode_engine::num::saturating_usize(u32::MAX)
}

/// The tree one listing walks: `root` of `owner/repo` at `commit_sha`, `max_depth` levels deep.
#[derive(Clone, Copy)]
pub(super) struct Listing<'a> {
    pub(super) owner: &'a str,
    pub(super) repo: &'a str,
    pub(super) commit_sha: &'a str,
    pub(super) root: &'a str,
    pub(super) max_depth: usize,
}

/// A failure no fallback read can recover within the same request.
pub(super) fn terminal_failure(error: &ProviderError) -> bool {
    error.is_cancelled_or_timed_out()
        || matches!(
            error.kind,
            ProviderErrorKind::Authentication
                | ProviderErrorKind::Permission
                | ProviderErrorKind::RateLimited
        )
}

pub(super) async fn traverse(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    (pace, stream): (Pace, Option<Stream<'_>>),
    context: &RequestContext,
) -> Result<Walked, ProviderError> {
    // A recursive tree of the commit already held answers with nothing
    // sent, its folders counted for free ([`folder_counts`]). Otherwise no
    // read is made for counts: one level is its folder's own tree, and a
    // deeper listing needs every level, which its recursive tree reads in
    // one request. A tree too large for one read is walked folder by
    // folder, and read so once only ([`TRUNCATED`]).
    let split = match held_tree(provider, listing, context).await {
        Held::Tree(traversal) => return Ok(Walked::Done(traversal)),
        Held::Truncated => true,
        Held::Absent if listing.max_depth > 1 => {
            match recursive_tree(provider, listing, context).await? {
                DeepTree::Read(traversal) => return Ok(Walked::Done(traversal)),
                DeepTree::Truncated => true,
                DeepTree::Unavailable => false,
            }
        }
        Held::Absent => false,
    };
    walk_contents(provider, listing, split, (pace, stream), context).await
}

/// Recursive git trees GitHub answered truncated (or too large for one
/// response), by their request URL (endpoint, repository and the commit or
/// tree they name, so the fact never changes): a later read of one is known
/// truncated with nothing sent or loaded, and the listing walks folder by
/// folder at once. Only the fact is kept, never an entry.
static TRUNCATED: octocode_tools_shared::page_memo::PageMemo<()> =
    octocode_tools_shared::page_memo::PageMemo::reusable();

/// The request URL of the recursive git tree `reference` of the listed
/// repository: what [`TRUNCATED`] keys a tree by.
fn recursive_tree_url(provider: &GitHubProvider, listing: &Listing<'_>, reference: &str) -> String {
    provider
        .transport
        .endpoint()
        .rest(&[
            "repos",
            listing.owner,
            listing.repo,
            "git",
            "trees",
            reference,
        ])
        .map_or_else(|_| String::new(), |url| format!("{url}?recursive=1"))
}

fn known_truncated(key: &str) -> bool {
    !key.is_empty() && TRUNCATED.get(key, "", |_| ()).is_some()
}

fn remember_truncated(key: String) {
    if !key.is_empty() {
        TRUNCATED.put(key, String::new(), 0, ());
    }
}

/// What the recursive trees already held say of a listing ([`held_tree`]).
enum Held {
    Tree(Box<Traversal>),
    /// The listed directory's own recursive tree is truncated: walk it.
    Truncated,
    /// No held tree answers it.
    Absent,
}

/// The listing from a whole recursive tree of the commit already held for
/// the listed directory or a directory above it (the deepest), with nothing
/// sent: the same entries a fresh read of the listed directory's own tree
/// answers, so the same listing. A tree above that does not hold the listed
/// path as a folder answers nothing here: the reads that follow name what
/// the path is.
async fn held_tree(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    context: &RequestContext,
) -> Held {
    let root = listing.root;
    let mut dir = root;
    loop {
        let held = held_recursive_tree(provider, listing, dir, context).await;
        if let HeldRead::Truncated = held
            && dir == root
        {
            return Held::Truncated;
        }
        if let HeldRead::Whole(mut tree) = held {
            let rest = if dir.is_empty() {
                root
            } else {
                root.strip_prefix(dir)
                    .map_or(root, |rest| rest.trim_start_matches('/'))
            };
            let holds_root = rest.is_empty()
                || tree
                    .tree
                    .iter()
                    .any(|entry| entry.path == rest && entry.kind == "tree");
            if !holds_root {
                return Held::Absent;
            }
            if !dir.is_empty() {
                for entry in &mut tree.tree {
                    entry.path = format!("{dir}/{}", entry.path);
                }
            }
            let mut traversal = traversal_from_git_tree(tree, listing);
            traversal.whole.insert(root.to_owned());
            return Held::Tree(Box::new(traversal));
        }
        if dir.is_empty() {
            return Held::Absent;
        }
        dir = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
    }
}

/// What a held recursive tree of one folder says ([`held_recursive_tree`]).
enum HeldRead {
    Whole(octocode_github::TreeResponse),
    Truncated,
    Absent,
}

/// The whole recursive tree of `dir` at the listed commit when an answer
/// to that read is held and needs no asking, or that it is truncated;
/// otherwise `Absent`, with nothing sent. A tree known truncated
/// ([`TRUNCATED`]) is not loaded again.
async fn held_recursive_tree(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    dir: &str,
    context: &RequestContext,
) -> HeldRead {
    let reference = if dir.is_empty() {
        listing.commit_sha.to_owned()
    } else {
        format!("{}:{dir}", listing.commit_sha)
    };
    let key = recursive_tree_url(provider, listing, &reference);
    if known_truncated(&key) {
        return HeldRead::Truncated;
    }
    let Ok(mut url) = provider.transport.endpoint().rest(&[
        "repos",
        listing.owner,
        listing.repo,
        "git",
        "trees",
        &reference,
    ]) else {
        return HeldRead::Absent;
    };
    url.query_pairs_mut().append_pair("recursive", "1");
    let spec = octocode_github::RequestSpec::get(url);
    if !provider.transport.answers_unasked(&spec, context) {
        return HeldRead::Absent;
    }
    let Ok(page) = provider.transport.execute(spec, context).await else {
        return HeldRead::Absent;
    };
    match serde_json::from_slice::<octocode_github::TreeResponse>(&page.body) {
        Ok(tree) if tree.truncated => {
            remember_truncated(key);
            HeldRead::Truncated
        }
        Ok(tree) => HeldRead::Whole(tree),
        Err(_) => HeldRead::Absent,
    }
}

/// What one recursive git tree read answered.
pub(super) enum DeepTree {
    Read(Box<Traversal>),
    /// Past GitHub's recursive-tree limit, or past what one response may
    /// hold: smaller subtrees still read whole.
    Truncated,
    Unavailable,
}

/// A deep listing from one recursive git tree of the listed directory at a
/// commit (`<commit>:<root>`; the commit's own tree for the repository
/// root), so a listing below a large repository's root reads that directory's
/// tree, not a truncated tree of the whole repository and a read per
/// subtree. A truncated or unavailable tree (a path that is no directory
/// included) leaves the listing to the folder-by-folder walk.
pub(super) async fn recursive_tree(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    context: &RequestContext,
) -> Result<DeepTree, ProviderError> {
    let Listing {
        commit_sha, root, ..
    } = *listing;
    let reference = if root.is_empty() {
        commit_sha.to_owned()
    } else {
        format!("{commit_sha}:{root}")
    };
    Ok(
        match fetch_tree(provider, listing, &reference, true, context).await? {
            TreeRead::Whole(mut tree) => {
                if !root.is_empty() {
                    for entry in &mut tree.tree {
                        entry.path = format!("{root}/{}", entry.path);
                    }
                }
                let mut traversal = traversal_from_git_tree(tree, listing);
                traversal.whole.insert(root.to_owned());
                DeepTree::Read(Box::new(traversal))
            }
            TreeRead::Truncated => DeepTree::Truncated,
            TreeRead::Unavailable => DeepTree::Unavailable,
        },
    )
}

/// One subdirectory's whole subtree from a recursive git tree read by its
/// tree SHA, with repo-relative paths; `None` when that subtree is truncated
/// too or unreadable, so the walk descends into it folder by folder.
async fn subtree(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    dir: &str,
    sha: &str,
    context: &RequestContext,
) -> Result<Option<octocode_github::TreeResponse>, ProviderError> {
    let Some(mut tree) = read_tree(provider, listing, sha, true, context).await? else {
        return Ok(None);
    };
    for entry in &mut tree.tree {
        entry.path = format!("{dir}/{}", entry.path);
    }
    Ok(Some(tree))
}

/// One untruncated git tree of the listed repository at `reference` (a
/// commit or tree SHA, or `<commit>:<path>`); `None` when truncated or unreadable. Access
/// failures propagate.
async fn read_tree(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    reference: &str,
    recursive: bool,
    context: &RequestContext,
) -> Result<Option<octocode_github::TreeResponse>, ProviderError> {
    Ok(
        match fetch_tree(provider, listing, reference, recursive, context).await? {
            TreeRead::Whole(tree) => Some(tree),
            TreeRead::Truncated | TreeRead::Unavailable => None,
        },
    )
}

/// What one git tree read answered.
enum TreeRead {
    Whole(octocode_github::TreeResponse),
    /// Past GitHub's recursive-tree limit, or a recursive tree larger than
    /// one response may hold (a repository the size of Linux): either way
    /// its subtrees are smaller, and read whole.
    Truncated,
    /// Any other failure than access: the folder-by-folder walk reads instead.
    Unavailable,
}

/// Read the git tree, preserving truncation and access failures. A
/// recursive tree known truncated ([`TRUNCATED`]) is not read again, and
/// one read truncated is remembered.
async fn fetch_tree(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    reference: &str,
    recursive: bool,
    context: &RequestContext,
) -> Result<TreeRead, ProviderError> {
    let key = if recursive {
        recursive_tree_url(provider, listing, reference)
    } else {
        String::new()
    };
    if known_truncated(&key) {
        return Ok(TreeRead::Truncated);
    }
    let read = fetch_tree_unkept(provider, listing, reference, recursive, context).await;
    if let Ok(TreeRead::Truncated) = read {
        remember_truncated(key);
    }
    read
}

async fn fetch_tree_unkept(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    reference: &str,
    recursive: bool,
    context: &RequestContext,
) -> Result<TreeRead, ProviderError> {
    match provider
        .transport
        .get_tree(
            &TreeRequest {
                owner: listing.owner.into(),
                repo: listing.repo.into(),
                reference: reference.into(),
                recursive,
            },
            context,
        )
        .await
    {
        Ok(tree) if !tree.truncated => Ok(TreeRead::Whole(tree)),
        Ok(_) => Ok(TreeRead::Truncated),
        Err(error) if terminal_failure(&error) => Err(error),
        Err(error) if recursive && error.kind == ProviderErrorKind::ResponseTooLarge => {
            Ok(TreeRead::Truncated)
        }
        Err(_) => Ok(TreeRead::Unavailable),
    }
}
