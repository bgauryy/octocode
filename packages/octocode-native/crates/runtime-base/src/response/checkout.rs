//! The checkout a local row's evidence lies in: its commit, branch and remote.
//!
//! A row names files; a citation names them at a commit of a repository. The
//! checkout is the one work tree holding every path the row names, found by
//! walking up from each path no higher than the allowed root holding it, so
//! no read leaves the allowed roots for a work tree above them (a folder
//! ignored by an outer repository never cites that repository). An error row
//! names no evidence, so the path it was asked decides: a refused `.git`
//! path states the checkout the caller was reading it for; a row that failed
//! on its own request (`invalidInput`) or on time (`timeout`) states none. `HEAD`, its ref
//! and the `origin` remote are read from the repository's own files, never
//! by running git; only an object id, a ref name and a remote's host and
//! path leave them. A ref those files do not resolve (an unborn branch, a
//! reftable store) states nothing.
use crate::policy::path::PathPolicy;
use octocode_engine::text::lexical;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, Read};
use std::path::{Component, Path, PathBuf};

mod objects;

/// Row fields naming the evidence a row reports. `skippedPaths` names what
/// a walk passed over, not evidence, and a call's input is a request.
const EVIDENCE_FIELDS: [&str; 2] = ["path", "dir"];

/// The most a git metadata line is read to: a one-line file (`HEAD`, a
/// loose ref, `commondir`, a `.git` file) or one line of `packed-refs` or
/// `config`. A path line (PATH_MAX, 4096) fits many times over; a longer
/// line is no ref and no remote.
const LINE_LIMIT: u64 = 64 * 1024;

/// The checked-out state of one work tree, as a row states it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Checkout {
    /// The object id `HEAD` names.
    pub commit_sha: String,
    /// The branch `HEAD` is on, without `refs/heads/`; `None` when `HEAD`
    /// is detached.
    pub reference: Option<String>,
    /// The `origin` remote as `<host>/<path>`; `None` when the repository
    /// has none or it names no host (a local path).
    pub remote: Option<String>,
    /// The branch's remote-tracking ref when it is not at `commit_sha`:
    /// `<remote>/<branch> at <sha>`, or `no <remote>/<branch>` when git's own
    /// refs hold none (never pushed or fetched); `None` when it matches,
    /// `HEAD` is detached or the repository has no such remote.
    pub upstream: Option<String>,
    /// A row whose evidence is one file: that file against the commit
    /// ([`file_checkout`]).
    pub file: Option<FileAtCommit>,
    /// A row of several files: each `files` entry holding lines read from a
    /// file that is not the commit's, by its index, and how the file
    /// differs ([`file_checkout`]).
    pub files: Vec<(usize, Worktree)>,
}

/// One file of a work tree against the commit its checkout names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileAtCommit {
    /// The file's path in its repository (slash-separated, from the work
    /// tree's top), what a read of it at the commit names, when the row
    /// names the file otherwise (a nested repository, a workspace inside
    /// one, a symlink).
    pub repo_path: Option<String>,
    /// How the file as read differs from its commit; `None`: it is the
    /// commit's.
    pub worktree: Option<Worktree>,
}

/// How a file as read differs from the commit its checkout names.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Worktree {
    /// The commit holds the path with other content.
    Modified,
    /// The commit does not hold the path, and no ignore rule covers it.
    Untracked,
    /// The commit does not hold the path, and an ignore rule covers it.
    Ignored,
    /// The repository's object store could not tell (a SHA-256 or alternate
    /// store, a symlink or submodule entry, a file past the compare bound).
    Unverified,
}

impl Worktree {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Modified => "modified",
            Self::Untracked => "untracked",
            Self::Ignored => "ignored",
            Self::Unverified => "unverified",
        }
    }
}

impl Checkout {
    /// States this checkout on a row's `fields`. A commit the row states
    /// itself stays, and then names the row's state: the branch, remote,
    /// upstream and file facts are stated only beside the commit they were
    /// read with.
    pub fn state(self, fields: &mut Map<String, Value>) {
        let commit = Value::String(self.commit_sha);
        if *fields.entry("commitSha").or_insert_with(|| commit.clone()) != commit {
            return;
        }
        if let Some(Value::Array(entries)) = fields.get_mut("files") {
            for (at, state) in self.files {
                if let Some(entry) = entries.get_mut(at).and_then(Value::as_object_mut) {
                    entry
                        .entry("worktree")
                        .or_insert_with(|| Value::String(state.as_str().to_owned()));
                }
            }
        }
        let (worktree, repo_path) = self.file.map_or((None, None), |file| {
            (
                file.worktree.map(|worktree| worktree.as_str().to_owned()),
                file.repo_path,
            )
        });
        for (field, value) in [
            ("ref", self.reference),
            ("remote", self.remote),
            ("upstream", self.upstream),
            ("worktree", worktree),
            ("repoPath", repo_path),
        ] {
            if let Some(value) = value {
                fields.entry(field).or_insert(Value::String(value));
            }
        }
    }
}

/// The checkout to state on `value`, the data of one local row answering
/// `asked`: the one work tree holding every path it names (the asked path
/// when it names none, as an error row does). `None` for paths in several
/// work trees or in none.
pub fn checkout(value: &Value, paths: &PathPolicy, asked: &Value) -> Option<Checkout> {
    let (tree, _) = held_tree(value, paths, asked)?;
    head(&tree)
}

/// [`checkout`], with the file facts of a row whose evidence is one file
/// ([`Checkout::file`]): its path in the repository and how it differs
/// from the commit; for a row of several files, how each file it read lines
/// from differs ([`Checkout::files`]). An error row names no evidence: it
/// states none.
pub fn file_checkout(value: &Value, paths: &PathPolicy, asked: &Value) -> Option<Checkout> {
    let (tree, named) = held_tree(value, paths, asked)?;
    // Only a read of one file states file facts: the row asked that file, so
    // one file shown is not read as a search's whole scope.
    let asked_file = asked
        .get("path")
        .and_then(Value::as_str)
        .map(|path| lexical(&paths.expand_and_resolve(Path::new(path))));
    let read = match named.as_slice() {
        [file]
            if value.get("errorCode").is_none()
                && asked_file.as_ref() == Some(file)
                && file.is_file() =>
        {
            file.clone()
        }
        _ => {
            let mut checkout = head(&tree)?;
            checkout.files = entry_states(value, paths, &tree, &checkout.commit_sha);
            return Some(checkout);
        }
    };
    let Some((tree, target)) = read_target(&tree, &read, paths) else {
        return head(&tree);
    };
    let mut checkout = head(&tree)?;
    if let Ok(relative) = target.strip_prefix(&tree) {
        let repo_path = octocode_engine::text::slash_path(relative);
        let shown = super::paths::shown_path(paths, &read.to_string_lossy());
        checkout.file = Some(FileAtCommit {
            worktree: Against::new(&tree, &checkout.commit_sha).state(&target, relative),
            repo_path: (repo_path != shown).then_some(repo_path),
        });
    }
    Some(checkout)
}

/// The file `read` (in the work tree at `tree`) as read: a symlink by its
/// target, in the work tree holding the target. `None` when no allowed work
/// tree holds the target.
fn read_target(tree: &Path, read: &Path, paths: &PathPolicy) -> Option<(PathBuf, PathBuf)> {
    match std::fs::canonicalize(read) {
        Ok(target) if target != read => Some((canonical_tree(&target, paths)?, target)),
        _ => Some((tree.to_owned(), read.to_owned())),
    }
}

/// Each `files` entry of `value` beside lines read from its file
/// (`matches`) whose file is not the commit's (in the work tree at `tree`),
/// by index, and how it differs. One file's state is its own: a file the
/// row's work tree does not hold as read (a symlink into another work
/// tree) is stated unverified.
fn entry_states(
    value: &Value,
    paths: &PathPolicy,
    tree: &Path,
    commit: &str,
) -> Vec<(usize, Worktree)> {
    let Some(entries) = value.get("files").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut against: Option<Against<'_>> = None;
    let mut canonical: Option<Option<PathBuf>> = None;
    let mut states = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let Some(path) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        if !entry
            .get("matches")
            .and_then(Value::as_array)
            .is_some_and(|lines| !lines.is_empty())
        {
            continue;
        }
        let read = lexical(&paths.expand_and_resolve(Path::new(path)));
        let held = read_target(tree, &read, paths).and_then(|(holder, target)| {
            if holder == tree {
                return target
                    .strip_prefix(tree)
                    .ok()
                    .map(|relative| (target.clone(), relative.to_owned()));
            }
            let canonical = canonical
                .get_or_insert_with(|| std::fs::canonicalize(tree).ok())
                .as_deref()?;
            (holder == canonical)
                .then(|| target.strip_prefix(&holder).ok().map(Path::to_owned))
                .flatten()
                .map(|relative| (target, relative))
        });
        let state = match held {
            Some((target, relative)) => against
                .get_or_insert_with(|| Against::new(tree, commit))
                .state(&target, &relative),
            None => Some(Worktree::Unverified),
        };
        if let Some(state) = state {
            states.push((at, state));
        }
    }
    states
}

/// The work tree holding the resolved path `target`: its nearest ancestor
/// holding `.git`, at or below the resolved allowed root holding it.
fn canonical_tree(target: &Path, paths: &PathPolicy) -> Option<PathBuf> {
    let roots: Vec<PathBuf> = paths
        .allowed_roots()
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .collect();
    WorkTrees {
        roots: &roots,
        memo: HashMap::new(),
    }
    .holding(target)
}

/// The one work tree holding every path `value` names (the asked path when
/// it names none), with those paths resolved.
fn held_tree(value: &Value, paths: &PathPolicy, asked: &Value) -> Option<(PathBuf, Vec<PathBuf>)> {
    // A row that failed on its own request or on time read nothing a
    // citation names: it states no checkout.
    if matches!(
        value.get("errorCode").and_then(Value::as_str),
        Some("invalidInput" | "timeout")
    ) {
        return None;
    }
    let mut named = Vec::new();
    if value.get("errorCode").is_none() {
        evidence_paths(value, &mut named);
    }
    if named.is_empty() {
        named.extend(asked.get("path").and_then(Value::as_str));
    }
    let roots = paths.allowed_roots();
    let mut trees = WorkTrees {
        roots: &roots,
        memo: HashMap::new(),
    };
    let mut held = None;
    let mut resolved = Vec::with_capacity(named.len());
    for path in named {
        let path = lexical(&paths.expand_and_resolve(Path::new(path)));
        let tree = trees.holding(&path)?;
        match &held {
            Some(other) if *other != tree => return None,
            Some(_) => {}
            None => held = Some(tree),
        }
        resolved.push(path);
    }
    resolved.sort_unstable();
    resolved.dedup();
    Some((held?, resolved))
}

/// Files of the work tree at `tree` against one commit: the commit's trees
/// are read once for every file a row compares, from the repository's own
/// files ([`objects`]).
struct Against<'a> {
    tree: &'a Path,
    /// The object store and the commit's root tree; `None`: the store
    /// cannot tell (a SHA-256 or alternate store, no git dir).
    store: Option<(objects::Store, objects::ObjectId)>,
    rules: Option<octocode_engine::search::walk::IgnoreRules>,
}

impl<'a> Against<'a> {
    fn new(tree: &'a Path, commit: &str) -> Self {
        let store = objects::parse_hex(commit.as_bytes()).and_then(|commit| {
            let git_dir = git_dir(tree)?;
            let common = small_file(&git_dir.join("commondir"))
                .map(|dir| lexical(&git_dir.join(dir.trim())))
                .unwrap_or(git_dir);
            let store = objects::Store::new(&common);
            let root = store.root_tree(&commit).ok()?;
            Some((store, root))
        });
        Self {
            tree,
            store,
            rules: None,
        }
    }

    /// How the file at `file` (`relative` to the work tree) differs from
    /// the commit; `None`: it is the commit's. A `\r\n` checkout of an
    /// `\n` blob (`core.autocrlf`) is the commit's.
    fn state(&mut self, file: &Path, relative: &Path) -> Option<Worktree> {
        let unverified = Some(Worktree::Unverified);
        let Some((store, root)) = self.store.as_mut() else {
            return unverified;
        };
        let entry = match store.entry(root, &octocode_engine::text::slash_path(relative)) {
            Err(()) => return unverified,
            Ok(Some(entry)) => entry,
            Ok(None) => {
                let tree = self.tree;
                let rules = self
                    .rules
                    .get_or_insert_with(|| octocode_engine::search::walk::IgnoreRules::new(tree));
                let ignored = file
                    .ancestors()
                    .skip(1)
                    .take_while(|dir| dir.starts_with(tree) && *dir != tree)
                    .any(|dir| rules.is_ignored(dir, true))
                    || rules.is_ignored(file, false);
                return Some(if ignored {
                    Worktree::Ignored
                } else {
                    Worktree::Untracked
                });
            }
        };
        match entry.mode {
            0o100_644 | 0o100_755 => {}
            0o040_000 => return Some(Worktree::Modified),
            _ => return unverified,
        }
        // Past the longest source read whole, the file is stated unverified,
        // never read whole for this.
        let Ok(Some(text)) = octocode_io::read::read_file_limited(
            file,
            crate::security::SourceLimits::REAL.whole_source_bytes(),
        ) else {
            return unverified;
        };
        // The blob's id is the hash of the content it holds: the file is the
        // commit's when its text, or that text as an `\n` blob holds it,
        // hashes to the entry's object. No blob is read.
        let same = objects::blob_id(&text) == entry.id
            || (text.contains(&b'\r')
                && objects::blob_id(&without_cr_before_lf(&text)) == entry.id);
        (!same).then_some(Worktree::Modified)
    }
}

/// `bytes` with each `\r` before a `\n` removed: a `core.autocrlf`
/// checkout's text as its blob holds it.
fn without_cr_before_lf(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for (at, &byte) in bytes.iter().enumerate() {
        if byte == b'\r' && bytes.get(at + 1) == Some(&b'\n') {
            continue;
        }
        out.push(byte);
    }
    out
}

/// The commit of [`checkout`] alone.
pub fn checkout_commit(value: &Value, paths: &PathPolicy, asked: &Value) -> Option<String> {
    checkout(value, paths, asked).map(|checkout| checkout.commit_sha)
}

fn evidence_paths<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::Object(fields) if super::paths::is_call(fields) => {}
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    Value::String(path) if EVIDENCE_FIELDS.contains(&key.as_str()) => {
                        out.push(path);
                    }
                    _ if key == "skippedPaths" => {}
                    value => evidence_paths(value, out),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| evidence_paths(item, out)),
        _ => {}
    }
}

/// Work trees found for one row, memoized by directory: a listing of many
/// files in one tree checks each directory once.
struct WorkTrees<'a> {
    roots: &'a [PathBuf],
    memo: HashMap<PathBuf, Option<PathBuf>>,
}

impl WorkTrees<'_> {
    /// The top of the work tree holding `path`: its nearest ancestor (or
    /// itself) holding `.git`, at or below the outermost allowed root that
    /// holds `path`.
    fn holding(&mut self, path: &Path) -> Option<PathBuf> {
        let bound = self
            .roots
            .iter()
            .filter(|root| path.starts_with(root))
            .min_by_key(|root| root.components().count())?;
        let mut visited = Vec::new();
        let mut found = None;
        for dir in path.ancestors().take_while(|dir| dir.starts_with(bound)) {
            if let Some(known) = self.memo.get(dir) {
                found = known.clone();
                break;
            }
            visited.push(dir.to_owned());
            if dir.join(".git").exists() {
                found = Some(dir.to_owned());
                break;
            }
        }
        for dir in visited {
            self.memo.insert(dir, found.clone());
        }
        found
    }
}

/// What `HEAD` names in the work tree at `tree`, with its `origin` remote.
fn head(tree: &Path) -> Option<Checkout> {
    let git_dir = git_dir(tree)?;
    let head = small_file(&git_dir.join("HEAD"))?;
    let head = head.trim();
    let common = small_file(&git_dir.join("commondir"))
        .map(|dir| lexical(&git_dir.join(dir.trim())))
        .unwrap_or_else(|| git_dir.clone());
    let (commit_sha, reference) = match head.strip_prefix("ref:") {
        Some(reference) => {
            let name = reference.trim();
            let branch = name.strip_prefix("refs/heads/").unwrap_or(name);
            (
                resolve_ref(&git_dir, &common, name)?,
                Some(branch.to_owned()),
            )
        }
        None => (object_id(head)?, None),
    };
    let remote = origin(&common);
    let upstream = reference
        .as_deref()
        .and_then(|branch| upstream(&git_dir, &common, branch, &commit_sha, remote.is_some()));
    Some(Checkout {
        commit_sha,
        reference,
        remote,
        upstream,
        file: None,
        files: Vec::new(),
    })
}

/// [`Checkout::upstream`] of `branch` checked out at `commit`: its
/// remote-tracking ref (`branch.<name>.remote` and `.merge` in the config,
/// else `origin` and the branch's own name), read from git's own refs: no
/// git process, no network, so it is the ref as last fetched. `has_origin`:
/// the repository has an `origin` remote (another remote named by the
/// config is taken as present).
fn upstream(
    git_dir: &Path,
    common: &Path,
    branch: &str,
    commit: &str,
    has_origin: bool,
) -> Option<String> {
    let (remote, merge) = branch_upstream(common, branch);
    let remote = remote.unwrap_or_else(|| "origin".to_owned());
    if remote == "." || (remote == "origin" && !has_origin) {
        return None;
    }
    let merged = merge.as_deref().unwrap_or(branch);
    let merged = merged.strip_prefix("refs/heads/").unwrap_or(merged);
    let tracking = format!("{remote}/{merged}");
    match resolve_ref(git_dir, common, &format!("refs/remotes/{tracking}")) {
        Some(at) if at == commit => None,
        Some(at) => Some(format!("{tracking} at {at}")),
        None => Some(format!("no {tracking}")),
    }
}

/// The `remote` and `merge` values of `[branch "<branch>"]` in the config.
fn branch_upstream(common: &Path, branch: &str) -> (Option<String>, Option<String>) {
    let header = format!("branch \"{branch}\"");
    let mut in_branch = false;
    let (mut remote, mut merge) = (None, None);
    bounded_lines(&common.join("config"), |line| {
        let line = line.trim_start();
        if let Some(section) = line.strip_prefix('[') {
            in_branch = section.split(']').next().unwrap_or_default().trim() == header;
            return None::<()>;
        }
        if !in_branch {
            return None;
        }
        if let Some((key, value)) = line.split_once('=') {
            let value = value.trim().trim_matches('"').to_owned();
            match key.trim().to_ascii_lowercase().as_str() {
                "remote" => remote = Some(value),
                "merge" => merge = Some(value),
                _ => {}
            }
        }
        None
    });
    (remote, merge)
}

/// `.git` itself, or the directory a `.git` file names (`gitdir: …`, as a
/// linked work tree or a submodule has).
fn git_dir(tree: &Path) -> Option<PathBuf> {
    let dot = tree.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = small_file(&dot)?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    Some(lexical(&tree.join(target)))
}

/// A branch ref's object id: its loose file (in the work tree's own git
/// directory, then the `common` one a linked work tree shares), else its
/// `packed-refs` line. Only a name under `refs/` that climbs nowhere is read.
fn resolve_ref(git_dir: &Path, common: &Path, name: &str) -> Option<String> {
    let relative = Path::new(name);
    let plain = name.starts_with("refs/")
        && relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    if !plain {
        return None;
    }
    for dir in [git_dir, common] {
        if let Some(text) = small_file(&dir.join(relative)) {
            return object_id(text.trim());
        }
    }
    packed_ref(common, name)
}

/// `name`'s object id in `packed-refs`.
fn packed_ref(common: &Path, name: &str) -> Option<String> {
    bounded_lines(&common.join("packed-refs"), |text| {
        if text.starts_with(['#', '^']) {
            return None;
        }
        let (id, reference) = text.split_once(' ')?;
        (reference == name).then(|| object_id(id))
    })?
}

/// The first answer `found` gives a line of `file`, read one bounded line
/// at a time; `None` when no line answers or one is longer than
/// [`LINE_LIMIT`] or not UTF-8.
fn bounded_lines<T>(file: &Path, mut found: impl FnMut(&str) -> Option<T>) -> Option<T> {
    let file = std::fs::File::open(file).ok()?;
    let mut reader = std::io::BufReader::new(file);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = (&mut reader)
            .take(LINE_LIMIT)
            .read_until(b'\n', &mut line)
            .ok()?;
        if read == 0 || (read as u64 == LINE_LIMIT && line.last() != Some(&b'\n')) {
            return None;
        }
        if let Some(answer) = found(std::str::from_utf8(&line).ok()?.trim_end()) {
            return Some(answer);
        }
    }
}

/// The `origin` remote of the repository whose shared git directory is
/// `common`, as [`remote_name`] names its first `url`.
fn origin(common: &Path) -> Option<String> {
    let mut in_origin = false;
    bounded_lines(&common.join("config"), |line| {
        let line = line.trim_start();
        if let Some(section) = line.strip_prefix('[') {
            in_origin = is_origin_section(section.split(']').next().unwrap_or_default());
            return None;
        }
        let (key, value) = line.split_once('=')?;
        (in_origin && key.trim().eq_ignore_ascii_case("url")).then(|| remote_name(value))
    })?
}

/// Whether a config section header's text names the `origin` remote:
/// `remote "origin"`, or the older `remote.origin`.
fn is_origin_section(header: &str) -> bool {
    let header = header.trim();
    header.eq_ignore_ascii_case("remote.origin")
        || header
            .split_once(char::is_whitespace)
            .is_some_and(|(section, name)| {
                section.eq_ignore_ascii_case("remote") && name.trim() == "\"origin\""
            })
}

/// A remote `url` config value as `<host>/<path>`: the host and repository
/// path alone. The scheme, any user information (`user:token@`), a query, a
/// fragment and a trailing `.git` are dropped here, before the value reaches
/// any output, so a credential kept in the URL is never shown. `None` for a
/// remote on this machine (a path, `file://`), which names no repository a
/// reader can reach.
fn remote_name(value: &str) -> Option<String> {
    // An unquoted config value ends at a comment.
    let value = value.trim();
    let url = match value.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => value.split(['#', ';']).next()?.trim_end(),
    };
    let (authority, path) = match url.split_once("://") {
        Some((scheme, _)) if scheme.eq_ignore_ascii_case("file") => return None,
        Some((_, rest)) => rest.split_once('/')?,
        // `[user@]host:path`; a path on this machine has no host before
        // its first separator, and one letter is a drive.
        None => url
            .split_once(':')
            .filter(|(host, _)| host.len() > 1 && !host.contains(['/', '\\']))?,
    };
    let host = authority.rsplit('@').next()?.to_ascii_lowercase();
    let path = path.split(['?', '#']).next()?.trim_matches('/');
    let path = path
        .strip_suffix(".git")
        .unwrap_or(path)
        .trim_end_matches('/');
    let named = |text: &str| {
        !text.is_empty() && !text.contains(|c: char| c.is_whitespace() || c.is_control())
    };
    (named(&host) && named(path) && !path.contains('@')).then(|| format!("{host}/{path}"))
}

/// A one-line git file's text, when it fits [`LINE_LIMIT`].
fn small_file(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let bytes = octocode_io::read::read_limited(file, LINE_LIMIT).ok()??;
    String::from_utf8(bytes).ok()
}

/// A SHA-1 or SHA-256 object id, lower case.
fn object_id(text: &str) -> Option<String> {
    (matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| text.to_ascii_lowercase())
}

#[cfg(test)]
mod tests;
