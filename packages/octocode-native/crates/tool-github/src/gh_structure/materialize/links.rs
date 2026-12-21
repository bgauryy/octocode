//! The symlinks of a materialized selection. A link is written when the copy
//! holds what it leads to, else named with its target: a search of the copy
//! must not prove text absent that only a missing link leads to.
//!
//! A link is followed through the selected paths of the commit, never through
//! the file system, and is written as the direct relative path to what it
//! reaches. Such a text climbs only the link's own real folders, before any
//! name, so no link on disk leads out of the snapshot: not through another
//! link, not through a linked folder, and not where a file system folds two
//! names of the commit into one.
use super::snapshot::{self, Store};
use super::*;
use std::collections::{BTreeMap, HashMap};

/// Links one path may pass, as the systems that will follow them allow
/// (macOS 32, Linux 40).
const MAX_HOPS: usize = 32;

/// A link the copy does not hold.
#[derive(Debug)]
pub(in crate::gh_structure) struct SkippedLink {
    pub(super) path: String,
    /// The text of the link; `None` when it could not be read.
    pub(super) target: Option<String>,
    /// It leads to text of the repository the copy lacks, or may.
    pub(super) gap: bool,
}

impl SkippedLink {
    /// As the listing names a link, from the listed directory.
    pub(super) fn shown(&self, listed: &str) -> String {
        let path = relative(&self.path, listed);
        match &self.target {
            Some(target) => format!("{path} (link -> {target})"),
            None => format!("{path} (link)"),
        }
    }
}

/// Where a link leads.
#[derive(Debug, PartialEq, Eq)]
enum Reach {
    /// A written file, or a folder holding one, at this repository path.
    Held(String),
    /// Selected files alone, none of them written: their own skips say why.
    Skipped,
    /// A repository path the selection does not hold.
    Unselected,
    /// No path of the repository: absolute, above its root, past a file, or
    /// in a circle.
    Nowhere,
}

/// The selected paths of the commit, as the links lead through them.
struct Selected<'a> {
    /// Each selected file, and whether the copy holds it.
    files: HashMap<&'a str, bool>,
    /// Each folder on a selected path, and whether the copy holds a file
    /// below it; `None` when no file below it is selected.
    folders: HashMap<&'a str, Option<bool>>,
    links: BTreeMap<&'a str, &'a str>,
}

fn folders_above(path: &str) -> impl Iterator<Item = &str> {
    std::iter::once("").chain(
        path.match_indices('/')
            .filter_map(move |(at, _)| path.get(..at)),
    )
}

impl<'a> Selected<'a> {
    fn new(
        entries: &'a [TreeEntry],
        skips: &MaterializeSkips,
        links: BTreeMap<&'a str, &'a str>,
    ) -> Self {
        let skipped = skips
            .paths()
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        let mut files = HashMap::new();
        let mut folders = HashMap::<&str, Option<bool>>::new();
        for entry in entries {
            for folder in folders_above(&entry.path) {
                folders.entry(folder).or_default();
            }
            match entry.kind {
                EntryKind::Dir => {
                    folders.entry(&entry.path).or_default();
                }
                EntryKind::Link => {}
                EntryKind::File => {
                    let held = !skipped.contains(entry.path.as_str());
                    files.insert(entry.path.as_str(), held);
                    for folder in folders_above(&entry.path) {
                        let below = folders.entry(folder).or_default();
                        *below = Some(below.unwrap_or(false) || held);
                    }
                }
            }
        }
        Self {
            files,
            folders,
            links,
        }
    }

    /// What the link at `link`, holding `text`, leads to, one name at a time
    /// as a file system resolves it.
    fn follow(&self, link: &str, text: &str) -> Reach {
        let mut at: Vec<&str> = link.split('/').collect();
        at.pop();
        let mut ahead: Vec<&str> = Vec::new();
        let mut next = Some(text);
        let mut hops = 0;
        loop {
            if let Some(text) = next.take() {
                hops += 1;
                if text.starts_with('/') || hops > MAX_HOPS {
                    return Reach::Nowhere;
                }
                ahead.extend(text.split('/').rev());
            }
            let Some(name) = ahead.pop() else {
                break;
            };
            match name {
                "" | "." => continue,
                ".." => {
                    if at.pop().is_none() {
                        return Reach::Nowhere;
                    }
                    continue;
                }
                name => at.push(name),
            }
            let path = at.join("/");
            if self.folders.contains_key(path.as_str()) {
                continue;
            }
            if let Some(held) = self.files.get(path.as_str()) {
                return match (ahead.is_empty(), held) {
                    (false, _) => Reach::Nowhere,
                    (true, true) => Reach::Held(path),
                    (true, false) => Reach::Skipped,
                };
            }
            let Some(text) = self.links.get(path.as_str()) else {
                return Reach::Unselected;
            };
            at.pop();
            next = Some(text);
        }
        let path = at.join("/");
        match self.folders.get(path.as_str()) {
            Some(Some(true)) => Reach::Held(path),
            Some(Some(false)) => Reach::Skipped,
            Some(None) | None => Reach::Unselected,
        }
    }
}

/// The path from the folder of `link` to `target`, both of the repository:
/// up the link's own folders, then down by name.
fn direct(link: &str, target: &str) -> String {
    let mut from: Vec<&str> = link.split('/').collect();
    from.pop();
    let to: Vec<&str> = target.split('/').filter(|name| !name.is_empty()).collect();
    let shared = from
        .iter()
        .zip(&to)
        .take_while(|(from, to)| from == to)
        .count();
    let steps = std::iter::repeat_n("..", from.len() - shared)
        .chain(to[shared..].iter().copied())
        .collect::<Vec<_>>();
    if steps.is_empty() {
        ".".to_owned()
    } else {
        steps.join("/")
    }
}

/// Write the links of a wholly walked selection, or note each in `skips`.
/// Every file of the selection is written or skipped by now, on this call or
/// an earlier one.
pub(super) async fn write_links(
    provider: &GitHubProvider,
    snapshot: &Snapshot<'_>,
    store: &Store,
    entries: &[TreeEntry],
    skips: &mut MaterializeSkips,
    context: &RequestContext,
) -> Result<(), ProviderError> {
    let links = entries
        .iter()
        .filter(|entry| {
            entry.kind == EntryKind::Link
                && !octocode_runtime_base::policy::discovery::is_sensitive_repository_file(
                    &entry.path,
                )
        })
        .collect::<Vec<_>>();
    if links.is_empty() {
        return Ok(());
    }
    // Git served the texts with the files; what it did not is read over REST.
    let unread = links
        .iter()
        .filter(|entry| store.link_text(&entry.path).is_none())
        .map(|entry| (*entry).clone())
        .collect::<Vec<_>>();
    let owner_repo = (snapshot.owner, snapshot.repo);
    match link_targets(provider, owner_repo, &unread, context).await {
        Ok(targets) => {
            for (path, text) in targets {
                store.note_link(path, text);
            }
        }
        Err(error) if error.kind == ProviderErrorKind::Cancelled => return Err(error),
        // Out of time: the files are written, so the links are named unread.
        Err(_) => {}
    }
    let texts = links
        .iter()
        .filter_map(|entry| Some((entry.path.clone(), store.link_text(&entry.path)?)))
        .collect::<BTreeMap<_, _>>();
    let selected = Selected::new(
        entries,
        skips,
        texts
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect(),
    );
    let mut left = Vec::new();
    for entry in links {
        let Some(text) = texts.get(&entry.path) else {
            left.push(SkippedLink {
                path: entry.path.clone(),
                target: None,
                gap: true,
            });
            continue;
        };
        let gap = match selected.follow(&entry.path, text) {
            Reach::Held(target)
                if crate::gh_shared::is_repo_relative(&entry.path)
                    && snapshot::write_link(
                        snapshot.root,
                        &store.root,
                        &entry.path,
                        &direct(&entry.path, &target),
                    )
                    .await? =>
            {
                continue;
            }
            // The target's own text is in the copy, or its skip is stated.
            Reach::Held(_) | Reach::Skipped | Reach::Nowhere => false,
            Reach::Unselected => true,
        };
        left.push(SkippedLink {
            path: entry.path.clone(),
            target: Some(text.clone()),
            gap,
        });
    }
    skips.retryable |= left.iter().any(|link| link.target.is_none());
    skips.links = left;
    Ok(())
}

#[cfg(test)]
mod tests;
