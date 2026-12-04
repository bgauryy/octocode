//! The folder-by-folder walk a listing takes when no whole recursive tree
//! covers it: each folder from its own git tree, or from its Contents listing
//! when no tree of it answers.
use super::*;

/// The folder-by-folder walk, level by level with up to [`read_concurrency`]
/// folder reads in flight. After a truncated recursive tree (`split`), a
/// folder with more than one level left to list is read whole from its own
/// recursive subtree, so a large repository costs one read per subtree
/// instead of per folder. No count of reads stops it: only the call's own
/// time ([`Pace`]) pauses it, and the walk that resumes there replays the
/// reads made so far and goes on.
pub(in crate::gh_structure) async fn walk_contents(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    split: bool,
    pace: Pace,
    context: &RequestContext,
) -> Result<Walked, ProviderError> {
    use futures_util::StreamExt as _;
    let at = *listing;
    let mut traversal = Traversal::default();
    // The folders of the next level. The first level is the requested root.
    let mut level = vec![at.root.to_owned()];
    let mut visited = HashSet::new();
    // Each folder whose own listing the walk read in full, with the folders
    // it holds: what makes a folder's whole subtree read ([`mark_whole`]).
    let mut read_in_full = std::collections::HashMap::new();
    let mut depth = 1usize;
    let mut gate = Gate::new(pace);
    while !level.is_empty() {
        level.retain(|path| visited.insert(path.clone()));
        let required = depth == 1;
        let reads = futures_util::stream::iter(&level)
            .map(|path| {
                let open = gate.admit();
                async move {
                    if open {
                        Some(read_folder(provider, &at, path, required, context).await)
                    } else {
                        None
                    }
                }
            })
            .buffered(read_concurrency(provider))
            .collect::<Vec<_>>()
            .await;
        let mut below = Vec::new();
        let mut subtrees = Vec::new();
        for (path, read) in level.iter().zip(reads) {
            let Some(read) = read else {
                continue;
            };
            let folder = match read {
                Ok(folder) => folder,
                Err(error) if !required && !terminal_failure(&error) => {
                    traversal.failed_subtrees += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            if !folder.listed.contents_limit && folder.listed.unchecked == 0 {
                read_in_full.insert(
                    path.clone(),
                    folder
                        .folders
                        .iter()
                        .map(|(below, _)| below.clone())
                        .collect::<Vec<_>>(),
                );
            }
            absorb(&mut traversal, folder.listed);
            if depth >= at.max_depth {
                continue;
            }
            for (path, sha) in folder.folders {
                match sha {
                    Some(sha) if split && at.max_depth - depth >= 2 => subtrees.push((path, sha)),
                    _ => below.push(path),
                }
            }
        }
        if let Some(paused) = gate.paused() {
            return Ok(paused);
        }
        // Folders with two or more levels left read whole from their own
        // recursive subtree; a subtree that is truncated too (or
        // unreadable) is walked like any folder.
        let trees = futures_util::stream::iter(&subtrees)
            .map(|(path, sha)| {
                let open = gate.admit();
                async move {
                    if open {
                        Some(subtree(provider, &at, path, sha, context).await)
                    } else {
                        None
                    }
                }
            })
            .buffered(read_concurrency(provider))
            .collect::<Vec<_>>()
            .await;
        for ((path, _), tree) in subtrees.into_iter().zip(trees) {
            match tree.transpose()? {
                Some(Some(tree)) => {
                    let mut read = traversal_from_git_tree(tree, &at);
                    read.whole.insert(path);
                    absorb(&mut traversal, read);
                }
                Some(None) => below.push(path),
                None => {}
            }
        }
        if let Some(paused) = gate.paused() {
            return Ok(paused);
        }
        level = below;
        depth += 1;
    }
    mark_whole(&mut traversal, &read_in_full, at.root);
    Ok(Walked::Done(traversal))
}

/// Add to `traversal.whole` each folder from `root` down whose whole
/// subtree the walk read: its own listing in full (`read_in_full`, with the
/// folders it holds) and every folder below it whole, read so or from a
/// recursive subtree. A folder past the depth, whose own folders were not
/// read, or one a read failed for, is not whole, nor any folder above it:
/// its count stays unknown.
fn mark_whole(
    traversal: &mut Traversal,
    read_in_full: &std::collections::HashMap<String, Vec<String>>,
    root: &str,
) {
    // Folders in walk order, deepest last: judged deepest first, so each
    // folder's own folders are judged before it.
    let mut order = vec![root.to_owned()];
    let mut at = 0;
    while let Some(folder) = order.get(at) {
        if let Some(below) = read_in_full.get(folder) {
            order.extend(below.iter().cloned());
        }
        at += 1;
    }
    for folder in order.into_iter().rev() {
        if traversal.whole.contains(&folder) {
            continue;
        }
        if let Some(below) = read_in_full.get(&folder)
            && below.iter().all(|below| traversal.whole.contains(below))
        {
            traversal.whole.insert(folder);
        }
    }
}

/// What a walk read: every entry, or, when the call's time paused it, how
/// many reads it had made ([`Pace`]).
pub(in crate::gh_structure) enum Walked {
    Done(Traversal),
    /// A later call replays these `reads` and walks on (`walkOffset`).
    Paused {
        reads: usize,
    },
}

/// How far one call's walk goes. The reads an earlier call made
/// (`walkOffset`) are replayed whatever the time: each is a git tree at the
/// pinned commit, kept across calls and processes, so a replay asks GitHub
/// nothing it already answered. Past them the walk starts reads until
/// `stop_at`, and at least one, so every resumed call gets further. The
/// call's own time is its only stop, never a count of reads.
#[derive(Clone, Copy, Debug)]
pub(in crate::gh_structure) struct Pace {
    pub(in crate::gh_structure) resume_from: usize,
    pub(in crate::gh_structure) stop_at: Option<std::time::Instant>,
}

impl Pace {
    /// The walk of a call resuming after `walk_offset` reads, stopping new
    /// reads halfway through what its request has left, so the other half
    /// answers (the shared resumable-work midpoint,
    /// [`octocode_runtime_base::execution::cancel::halfway`]).
    pub(in crate::gh_structure) fn of(
        walk_offset: Option<std::num::NonZeroU64>,
        context: &RequestContext,
    ) -> Self {
        let now = std::time::Instant::now();
        let left = context.budget.deadline.saturating_duration_since(now);
        Self {
            resume_from: walk_offset.map_or(0, |reads| {
                octocode_engine::num::saturating_usize(reads.get())
            }),
            stop_at: Some(now + left / 2),
        }
    }
}

/// Which reads of a walk start: each is decided in walk order as its read
/// is queued, so the reads started are always the walk's first ones.
struct Gate {
    pace: Pace,
    admitted: usize,
    paused: bool,
}

impl Gate {
    fn new(pace: Pace) -> Self {
        Self {
            pace,
            admitted: 0,
            paused: false,
        }
    }

    /// Whether the next read of the walk starts: a replayed one and the
    /// first new one always do, the rest only before `stop_at`.
    fn admit(&mut self) -> bool {
        let open = !self.paused
            && (self.admitted <= self.pace.resume_from
                || self
                    .pace
                    .stop_at
                    .is_none_or(|stop| std::time::Instant::now() < stop));
        if open {
            self.admitted += 1;
        } else {
            self.paused = true;
        }
        open
    }

    fn paused(&self) -> Option<Walked> {
        self.paused.then_some(Walked::Paused {
            reads: self.admitted,
        })
    }
}

/// One folder of the walk: its entries, typed, and the folders below it with
/// the tree SHA its listing names for each.
struct Folder {
    listed: Traversal,
    folders: Vec<(String, Option<String>)>,
}

/// One folder's entries. Its own git tree (`<commit>:<path>`, not recursive)
/// types each entry by its mode and lists every one. Only when no tree of it
/// answers does its Contents listing stand in, which lists 1,000 entries at
/// most and types a link to a file `file`, where a contents read of the link
/// answers the target's bytes under the link's name ([`contents_folder`]).
/// A folder below the root is one a listing typed a directory; the root is
/// first typed from a tree above it ([`untreed_root`]).
async fn read_folder(
    provider: &GitHubProvider,
    at: &Listing<'_>,
    path: &str,
    required: bool,
    context: &RequestContext,
) -> Result<Folder, ProviderError> {
    if let Some(mut tree) =
        read_tree(provider, at, &folder_reference(at, path), false, context).await?
    {
        if !path.is_empty() {
            for entry in &mut tree.tree {
                entry.path = format!("{path}/{}", entry.path);
            }
        }
        let folders = tree
            .tree
            .iter()
            .filter(|entry| entry.kind == "tree")
            .map(|entry| (entry.path.clone(), entry.sha.clone()))
            .collect();
        return Ok(Folder {
            listed: traversal_from_git_tree(tree, at),
            folders,
        });
    }
    if required && !path.is_empty() {
        untreed_root(provider, at, path, context).await?;
    }
    let listing = provider
        .repository_contents(at.owner, at.repo, path, at.branch, context)
        .await?;
    // The Contents API answers a file path with a single object whose path
    // is the requested path itself; a tree cannot list a file.
    if required
        && !path.is_empty()
        && let [entry] = listing.entries.as_slice()
        && entry.path == path
        && entry.kind != "dir"
    {
        return Err(not_a_directory(path, &entry.kind));
    }
    Ok(contents_folder(listing))
}

/// The tree reference of folder `path` at the listed commit.
fn folder_reference(at: &Listing<'_>, path: &str) -> String {
    if path.is_empty() {
        at.branch.to_owned()
    } else {
        format!("{}:{path}", at.branch)
    }
}

/// What the requested root is when its own tree did not answer (GitHub
/// answers a tree of a file or link with a 422, of a missing path with a
/// 404), before any Contents read of it: a Contents read of a link to a file
/// answers the target's bytes. The deepest folder above it whose tree
/// answers names the next entry on its path. A file, link or submodule at
/// the root is refused as no directory, unread. The Contents read goes ahead
/// only where it answers no file's bytes: a directory's listing, or GitHub's
/// not-found for a path that is absent or lies below a file or link. With no
/// tree above it, or a folder on its path that answers no tree, nothing says
/// the root is no link, and it is not read. The commit tree's not-found or
/// upstream failure stays visible to the caller when no ancestor answers.
async fn untreed_root(
    provider: &GitHubProvider,
    at: &Listing<'_>,
    path: &str,
    context: &RequestContext,
) -> Result<(), ProviderError> {
    let parent = |path: &str| path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
    let mut dir = parent(path);
    loop {
        let answer = provider
            .transport
            .get_tree(
                &TreeRequest {
                    owner: at.owner.into(),
                    repo: at.repo.into(),
                    reference: folder_reference(at, &dir),
                    recursive: false,
                },
                context,
            )
            .await;
        if let Ok(tree) = answer.as_ref()
            && !tree.truncated
        {
            let rest = if dir.is_empty() {
                path
            } else {
                path.strip_prefix(dir.as_str())
                    .and_then(|rest| rest.strip_prefix('/'))
                    .unwrap_or(path)
            };
            let (name, deeper) = rest
                .split_once('/')
                .map_or((rest, false), |(name, _)| (name, true));
            return match tree.tree.iter().find(|entry| entry.path == name) {
                Some(entry) if !deeper && entry.kind != "tree" => {
                    Err(not_a_directory(path, git_kind(entry)))
                }
                Some(entry) if deeper && entry.kind == "tree" => Err(unchecked_root(path)),
                _ => Ok(()),
            };
        }
        match answer {
            Err(error) if terminal_failure(&error) => return Err(error),
            Err(error)
                if dir.is_empty()
                    && matches!(
                        error.kind,
                        ProviderErrorKind::NotFound
                            | ProviderErrorKind::Transport
                            | ProviderErrorKind::Server
                    ) =>
            {
                return Err(error);
            }
            _ if dir.is_empty() => return Err(unchecked_root(path)),
            _ => dir = parent(&dir),
        }
    }
}

/// The refusal of a root no tree types: it is not read.
fn unchecked_root(path: &str) -> ProviderError {
    ProviderError::new(
        ProviderErrorKind::Unavailable,
        format!(
            "GitHub answered no git tree of \"{path}\" or of a folder on its path, so whether it is a symlink cannot be checked; it is not read."
        ),
    )
}

/// A folder's Contents listing as the walk's entries. A `file` entry may be
/// a link, which only a git tree tells apart, so with no tree it is left out
/// and counted ([`Traversal::unchecked`]); nothing of it is read. A
/// `symlink` entry (a link to anything but a file) is listed as a link.
fn contents_folder(listing: octocode_github::ContentsListing) -> Folder {
    let mut listed = Traversal {
        contents_limit: listing.raw_entry_count >= CONTENTS_LIMIT,
        ..Traversal::default()
    };
    let mut folders = Vec::new();
    for entry in listing.entries {
        let kind = match entry_kind(&entry) {
            Some(EntryKind::File) => {
                listed.unchecked += 1;
                continue;
            }
            Some(kind) => kind,
            None => {
                note_unlisted(&mut listed, &entry.path, unlisted_kind(&entry));
                continue;
            }
        };
        if kind == EntryKind::Dir {
            folders.push((entry.path.clone(), entry.sha.clone()));
        }
        listed.entries.push(TreeEntry {
            oid: file_oid(kind, entry.sha.as_deref()),
            path: entry.path,
            kind,
            size: entry.size,
        });
    }
    Folder { listed, folders }
}

/// One read's entries and coverage, added to the walk's.
fn absorb(traversal: &mut Traversal, read: Traversal) {
    traversal.entries.extend(read.entries);
    for (kind, paths) in read.omitted {
        traversal.omitted.entry(kind).or_default().extend(paths);
    }
    traversal.failed_subtrees += read.failed_subtrees;
    traversal.contents_limit |= read.contents_limit;
    traversal.unchecked += read.unchecked;
    traversal.deeper.extend(read.deeper);
    traversal.whole.extend(read.whole);
}
