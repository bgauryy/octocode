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
/// reads made so far and goes on. A streamed walk ([`Stream`]) also stops
/// once its own reads keep a page's worth of entries, and lists them as its
/// window: a huge tree's first page comes as soon as it is full, not after
/// the whole walk.
pub(in crate::gh_structure) async fn walk_contents(
    provider: &GitHubProvider,
    listing: &Listing<'_>,
    split: bool,
    (pace, stream): (Pace, Option<Stream<'_>>),
    context: &RequestContext,
) -> Result<Walked, ProviderError> {
    use futures_util::StreamExt as _;
    let at = *listing;
    // This call's own reads; the reads it replays (an earlier window's) apart.
    let mut reads = Reads {
        own: Traversal::default(),
        earlier: Traversal::default(),
        at: 0,
        resume_from: pace.resume_from,
        stream,
        kept: 0,
    };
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
        // A read starts only while the window is not full; each is taken in
        // as it answers, so a streamed walk stops within one level.
        let full = std::sync::atomic::AtomicBool::new(false);
        let mut answers = futures_util::stream::iter(&level)
            .map(|path| {
                let open = !full.load(std::sync::atomic::Ordering::Relaxed) && gate.admit();
                async move {
                    if open {
                        Some(read_folder(provider, &at, path, required, context).await)
                    } else {
                        None
                    }
                }
            })
            .buffered(read_concurrency(provider));
        let mut below = Vec::new();
        let mut subtrees = Vec::new();
        let mut paths = level.iter();
        // Reads the window left unstarted: the walk goes on past it.
        let mut unstarted = false;
        while let Some(read) = answers.next().await {
            let Some(path) = paths.next() else {
                break;
            };
            let Some(read) = read else {
                unstarted = true;
                continue;
            };
            let folder = match read {
                Ok(folder) => folder,
                Err(error) if !required && !terminal_failure(&error) => {
                    reads.absorb(Traversal {
                        failed_subtrees: 1,
                        ..Traversal::default()
                    });
                    full.store(reads.full(), std::sync::atomic::Ordering::Relaxed);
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
            reads.absorb(folder.listed);
            full.store(reads.full(), std::sync::atomic::Ordering::Relaxed);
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
        drop(answers);
        // A full window stops only where the walk has more to read: the
        // last reads list their entries as the walk's end, paged by row.
        let more = unstarted || !below.is_empty() || !subtrees.is_empty();
        if gate.paused || (reads.full() && more) {
            return Ok(reads.stop(gate.paused, gate.admitted));
        }
        // Folders with two or more levels left read whole from their own
        // recursive subtree; a subtree that is truncated too (or
        // unreadable) is walked like any folder.
        let mut trees = futures_util::stream::iter(&subtrees)
            .map(|(path, sha)| {
                let open = !full.load(std::sync::atomic::Ordering::Relaxed) && gate.admit();
                async move {
                    if open {
                        Some(subtree(provider, &at, path, sha, context).await)
                    } else {
                        None
                    }
                }
            })
            .buffered(read_concurrency(provider));
        let mut folders = subtrees.iter();
        let mut unstarted = false;
        while let Some(tree) = trees.next().await {
            let Some((path, _)) = folders.next() else {
                break;
            };
            if tree.is_none() {
                unstarted = true;
            }
            match tree.transpose()? {
                Some(Some(tree)) => {
                    let mut read = traversal_from_git_tree(tree, &at);
                    read.whole.insert(path.clone());
                    reads.absorb(read);
                }
                Some(None) => {
                    // The read counts in the walk's order; its folder is walked.
                    reads.absorb(Traversal::default());
                    below.push(path.clone());
                }
                None => {}
            }
            full.store(reads.full(), std::sync::atomic::Ordering::Relaxed);
        }
        drop(trees);
        if gate.paused || (reads.full() && (unstarted || !below.is_empty())) {
            return Ok(reads.stop(gate.paused, gate.admitted));
        }
        level = below;
        depth += 1;
    }
    mark_whole(&mut reads.own, &read_in_full, at.root);
    Ok(reads.done(gate.admitted))
}

/// How a listing's walk is streamed: its entries are listed window by window
/// as its reads find them, so it stops once its own reads keep what one page
/// holds (`window` chars, each kept entry priced at the least it costs).
#[derive(Clone, Copy)]
pub(in crate::gh_structure) struct Stream<'a> {
    pub(in crate::gh_structure) scope: &'a Scope,
    pub(in crate::gh_structure) window: usize,
}

/// The reads of one walk, each absorbed in walk order: those an earlier
/// window made (replayed, `at < resume_from`) apart from this call's own.
struct Reads<'a> {
    own: Traversal,
    earlier: Traversal,
    at: usize,
    resume_from: usize,
    stream: Option<Stream<'a>>,
    kept: usize,
}

impl Reads<'_> {
    fn absorb(&mut self, read: Traversal) {
        // An unstreamed walk lists every read once it ends, replayed or not.
        let replayed = self.stream.is_some() && self.at < self.resume_from;
        self.at += 1;
        if replayed {
            absorb(&mut self.earlier, read);
            return;
        }
        if let Some(stream) = self.stream {
            self.kept += read
                .entries
                .iter()
                .filter(|entry| stream.scope.keeps(entry))
                .map(entry_cost)
                .sum::<usize>();
        }
        absorb(&mut self.own, read);
    }

    /// A streamed walk's own reads keep more than one page holds.
    fn full(&self) -> bool {
        self.stream
            .is_some_and(|stream| self.at > self.resume_from && self.kept > stream.window)
    }

    /// The walk stopped after `admitted` reads: its window, streamed, or
    /// the pause that lists nothing until the walk ends.
    fn stop(self, paused: bool, admitted: usize) -> Walked {
        if self.stream.is_none() && paused {
            return Walked::Paused { reads: admitted };
        }
        self.window(admitted, false)
    }

    /// The walk ended: every entry, or a streamed walk's last window.
    fn done(self, admitted: usize) -> Walked {
        if self.stream.is_none() || self.resume_from == 0 {
            return Walked::Done(Box::new(self.own));
        }
        self.window(admitted, true)
    }

    fn window(self, reads: usize, done: bool) -> Walked {
        Walked::Window(Box::new(WalkWindow {
            own: self.own,
            earlier: self.earlier,
            reads,
            done,
        }))
    }
}

/// Response chars one listed entry costs at the least: its name as one JSON
/// string and the comma after it.
pub(in crate::gh_structure) fn entry_cost(entry: &TreeEntry) -> usize {
    let name = entry
        .path
        .rsplit_once('/')
        .map_or(entry.path.as_str(), |(_, name)| name);
    octocode_engine::json_size::utf16_units(&json!(name)).unwrap_or(0) + 1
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
/// many reads it had made ([`Pace`]), or a streamed walk's window.
pub(in crate::gh_structure) enum Walked {
    Done(Box<Traversal>),
    /// A later call replays these `reads` and walks on (`walkOffset`).
    Paused {
        reads: usize,
    },
    Window(Box<WalkWindow>),
}

/// One window of a streamed walk ([`Stream`]): the entries of this call's
/// own reads (`own`), those of the reads it replayed (`earlier`, listed by
/// the windows before), the reads made in all, and whether the walk ended.
pub(in crate::gh_structure) struct WalkWindow {
    pub(in crate::gh_structure) own: Traversal,
    pub(in crate::gh_structure) earlier: Traversal,
    pub(in crate::gh_structure) reads: usize,
    pub(in crate::gh_structure) done: bool,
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
        .repository_contents(at.owner, at.repo, path, at.commit_sha, context)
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
        at.commit_sha.to_owned()
    } else {
        format!("{}:{path}", at.commit_sha)
    }
}

/// What the requested root is when its own tree did not answer (GitHub
/// answers a tree of a file or link with a 422, of a missing path with a
/// 404), before any Contents read of it: a Contents read of a link to a file
/// answers the target's bytes. The deepest folder above it whose tree
/// answers names the next entry on its path. A file, link or submodule at
/// the root is refused as no directory, unread; one its own parent's whole
/// tree does not list is missing, unasked. The Contents read goes ahead
/// only where it answers no file's bytes: a directory's listing, or GitHub's
/// not-found for a path below a missing folder, a file or a link. With no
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
                // The root's own parent folder is whole and lists no such
                // name: GitHub's not-found is known, so it is not asked for.
                None if !deeper => Err(ProviderError {
                    status: Some(404),
                    ..ProviderError::new(ProviderErrorKind::NotFound, "Not Found")
                }),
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
            oid: file_oid(kind, entry.sha),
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
