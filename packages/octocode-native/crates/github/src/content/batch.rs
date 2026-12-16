//! Files of one commit read in a few requests: one GraphQL document names
//! each file's blob and each of their folders' trees by `<commit>:<path>`, so
//! a page of N hit files in K folders costs one request instead of N + K REST
//! reads, and one file costs one request instead of its folder's tree and its
//! contents read. A file the answer vouches for is kept as the pinned answer
//! of its own contents read, beside the proof that no symlink is on its path:
//! its later read at that commit (the caller's own, or another tool's) sends
//! nothing. A regular file whose bytes it cannot vouch for keeps the proof
//! alone: its read asks REST for the bytes and for no tree. Anything else is
//! left to that read, which asks REST as before: GraphQL only ever saves
//! requests, it never decides an answer.
//!
//! The answer proves a path a regular file with no link on it when:
//! - its folder's object is a git tree: GitHub resolves `<commit>:<dir>`
//!   through real directories only, so no directory above the file is a link;
//! - that tree lists the file as a regular blob (mode `100644` or `100755`),
//!   not a link, submodule or directory.
//!
//! It vouches for the file's bytes when, beyond that proof:
//! - its blob is that entry's object, text, whole (not `isBinary`, not
//!   `isTruncated`, `byteSize` equal to the text's length);
//! - the text hashes to the blob's git object id (`sha1("blob <n>\0" + text)`),
//!   so it is byte for byte what the REST contents read would answer.
//!
//! Files at a ref that is not a commit SHA (a branch, a tag, the default
//! branch) are read beside that ref's own resolution, not after it
//! ([`GitHubProvider::warm_files_at_refs`]): the document names the ref's
//! commit object once and reads every file and folder through that one
//! commit (`Commit.file(path:)`), so all it vouches for is of the commit
//! whose id it states, and is kept at that commit. A read whose ref resolved
//! to that commit then sends nothing; one that resolved elsewhere (the ref
//! moved in between) finds nothing kept at its commit and reads as before.
use reqwest::header::{CONTENT_TYPE, ETAG, HeaderMap, HeaderValue};
use serde::Deserialize;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;

use super::links::split_parent;
use super::{GitHubProvider, is_full_sha};
use crate::{ProviderError, ProviderErrorKind, RequestContext, ResponsePage};

/// Files one GraphQL request names (their folders ride along): a page's
/// worth, so each answer stays a few megabytes at most
/// ([`BLOB_TEXT_BYTES`] each).
pub const FILES_PER_REQUEST: usize = 10;

/// The most bytes of a blob GitHub's GraphQL serves as `text`: a larger
/// blob comes back cut there and `isTruncated`, so its read asks REST.
pub const BLOB_TEXT_BYTES: usize = 512_000;

/// The git modes of a regular file: plain and executable.
const REGULAR_MODES: [u32; 2] = [0o100_644, 0o100_755];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Blob {
    oid: String,
    byte_size: usize,
    #[serde(default)]
    is_binary: bool,
    #[serde(default)]
    is_truncated: bool,
    text: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    mode: u32,
    #[serde(rename = "type")]
    kind: String,
    oid: String,
}

#[derive(Deserialize)]
struct Tree {
    entries: Vec<Entry>,
}

/// A folder object: the tree itself, or for the root, the commit whose tree
/// it is.
#[derive(Deserialize)]
struct Folder {
    entries: Option<Vec<Entry>>,
    tree: Option<Tree>,
}

impl Folder {
    fn entries(self) -> Option<Vec<Entry>> {
        self.entries.or(self.tree.map(|tree| tree.entries))
    }
}

/// The selection that reads a folder's entries: a directory's tree, or the
/// root's through its commit.
const FOLDER_FIELDS: &str = "... on Tree { entries { name mode type oid } } ... on Commit { tree { entries { name mode type oid } } }";
const BLOB_FIELDS: &str = "... on Blob { oid byteSize isBinary isTruncated text }";
/// The selection that reads a folder's entries through a commit's
/// `file(path:)` (the root is the empty path).
const TREE_FIELDS: &str = "... on Tree { entries { name mode type oid } }";

/// Files of one repository at one commit, which a caller reads together
/// ([`GitHubProvider::warm_files_at_commits`]).
pub struct FilesAtCommit<'a> {
    pub owner: &'a str,
    pub repo: &'a str,
    /// A full commit SHA.
    pub commit: &'a str,
    pub paths: &'a [String],
}

/// Files of one repository at a ref, which a caller reads together while it
/// resolves that ref ([`GitHubProvider::warm_files_at_refs`]).
#[derive(Clone)]
pub struct FilesAtRef<'a> {
    pub owner: &'a str,
    pub repo: &'a str,
    /// A branch, tag or short SHA; `None` is the default branch (`HEAD`).
    pub reference: Option<&'a str>,
    pub paths: &'a [String],
}

/// What a read ahead at refs did ([`GitHubProvider::warm_files_at_refs`]).
#[derive(Debug, Default)]
pub struct ReadAhead {
    /// The origin's refusal of the credential itself, which every read with
    /// it would meet.
    pub refused: Option<ProviderError>,
    /// The groups (by their index in the call) whose files were asked for
    /// but whose answer named no commit: GraphQL failed them (or the ref
    /// names none), so asking it again for the same files is futile.
    pub unanswered: Vec<usize>,
    /// The files the answer spoke for ([`Self::spoke_for`]).
    files: Vec<AnsweredFile>,
}

/// A file a read ahead at a ref answered, with its folder: its group, its
/// path and the commit (a full, lowercase SHA) the answer states it is of.
#[derive(Debug)]
struct AnsweredFile {
    group: usize,
    path: String,
    commit: String,
}

impl ReadAhead {
    /// Whether the answer spoke for `path` of the `group` (its index in the
    /// call) at `commit`: what it did not keep of it (missing, binary, cut, a
    /// link) it would answer the same again there. An answer of another
    /// commit, or one with an error on the file or its folder other than
    /// GitHub's not-found, did not.
    #[must_use]
    pub fn spoke_for(&self, group: usize, path: &str, commit: &str) -> bool {
        self.files.iter().any(|file| {
            file.group == group && file.path == path && file.commit.eq_ignore_ascii_case(commit)
        })
    }
}

/// Where a group's files are read.
#[derive(Clone, Copy)]
enum At<'a> {
    /// A full, lowercase commit SHA.
    Commit(&'a str),
    /// The commit a ref names when the request is answered.
    Ref(&'a str),
}

/// One repository's files in a request, read at one commit or ref.
struct Group<'a> {
    owner: &'a str,
    repo: &'a str,
    at: At<'a>,
    paths: &'a [String],
}

/// What the answers to groups read at a ref stated.
#[derive(Default)]
struct Stated {
    /// The groups whose answer named their commit.
    groups: std::collections::BTreeSet<usize>,
    files: Vec<AnsweredFile>,
}

type Answered = std::sync::Mutex<Stated>;

/// One file a request names: its group and path.
struct Wanted<'a> {
    group: usize,
    path: &'a str,
}

/// One request's document and variables for `files`: each group is the
/// alias `r{g}` (`repository(owner:$o{g},name:$n{g})`), each file `f{i}` and
/// each distinct folder `d{j}` under it; a group read at a ref reads them
/// under its commit object `c{g}`. Returns the folders, by group and
/// directory, in alias order.
fn document<'a>(
    groups: &[Group<'_>],
    files: &[Wanted<'a>],
) -> (String, Value, Vec<(usize, &'a str)>) {
    let mut folders: Vec<(usize, &str)> = Vec::new();
    for file in files {
        let folder = (file.group, split_parent(file.path).0);
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    let mut variables = json!({});
    let mut declared = Vec::new();
    let mut repositories: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (at, file) in files.iter().enumerate() {
        declared.push(format!("$f{at}:String!"));
        let (value, field) = match groups[file.group].at {
            At::Commit(commit) => (
                format!("{commit}:{}", file.path),
                format!("f{at}: object(expression:$f{at}) {{ {BLOB_FIELDS} }}"),
            ),
            At::Ref(_) => (
                file.path.to_owned(),
                format!("f{at}: file(path:$f{at}) {{ object {{ {BLOB_FIELDS} }} }}"),
            ),
        };
        variables[format!("f{at}")] = json!(value);
        repositories.entry(file.group).or_default().push(field);
    }
    for (at, (group, dir)) in folders.iter().enumerate() {
        declared.push(format!("$d{at}:String!"));
        let (value, field) = match groups[*group].at {
            At::Commit(commit) => (
                if dir.is_empty() {
                    commit.to_owned()
                } else {
                    format!("{commit}:{dir}")
                },
                format!("d{at}: object(expression:$d{at}) {{ {FOLDER_FIELDS} }}"),
            ),
            At::Ref(_) => (
                (*dir).to_owned(),
                format!("d{at}: file(path:$d{at}) {{ object {{ {TREE_FIELDS} }} }}"),
            ),
        };
        variables[format!("d{at}")] = json!(value);
        repositories.entry(*group).or_default().push(field);
    }
    let mut selections = Vec::new();
    for (group, fields) in &repositories {
        declared.push(format!("$o{group}:String!,$n{group}:String!"));
        variables[format!("o{group}")] = json!(groups[*group].owner);
        variables[format!("n{group}")] = json!(groups[*group].repo);
        let fields = fields.join(" ");
        let fields = match groups[*group].at {
            At::Commit(_) => fields,
            At::Ref(reference) => {
                declared.push(format!("$c{group}:String!"));
                variables[format!("c{group}")] = json!(reference);
                format!(
                    "c{group}: object(expression:$c{group}) {{ ... on Commit {{ oid {fields} }} }}"
                )
            }
        };
        selections.push(format!(
            "r{group}: repository(owner:$o{group},name:$n{group}){{ {fields} }}"
        ));
    }
    (
        format!(
            "query({}){{ {} }}",
            declared.join(","),
            selections.join(" ")
        ),
        variables,
        folders,
    )
}

/// The git object id of a blob holding `bytes`.
fn blob_oid(bytes: &[u8]) -> String {
    let mut digest = Sha1::new();
    digest.update(format!("blob {}\0", bytes.len()).as_bytes());
    digest.update(bytes);
    hex::encode(digest.finalize())
}

/// The entry of `entries` named `name` when it is a regular file: the
/// proof that no link is on its path (module doc).
fn regular_file<'e>(entries: &'e [Entry], name: &str) -> Option<&'e Entry> {
    entries
        .iter()
        .find(|entry| entry.name == name)
        .filter(|entry| entry.kind == "blob" && REGULAR_MODES.contains(&entry.mode))
}

/// `text` when the answer vouches for it as the bytes of the regular file
/// `entry` (module doc), else `None`.
fn vouched(blob: Blob, entry: &Entry) -> Option<(String, String)> {
    let text = blob.text?;
    let whole = !blob.is_binary && !blob.is_truncated && blob.byte_size == text.len();
    (whole
        && entry.oid.eq_ignore_ascii_case(&blob.oid)
        && blob_oid(text.as_bytes()).eq_ignore_ascii_case(&blob.oid))
    .then(|| (text, blob.oid.to_ascii_lowercase()))
}

/// The page a REST contents read of the raw media type answers for a file
/// holding `text`: its bytes, typed raw, with the blob id as its `ETag`.
fn raw_page(text: String, oid: &str) -> Option<ResponsePage> {
    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/vnd.github.raw; charset=utf-8"),
    );
    headers.insert(ETAG, HeaderValue::from_str(&format!("\"{oid}\"")).ok()?);
    Some(ResponsePage {
        status: 200,
        headers,
        body: text.into(),
        next: None,
        redirected: false,
    })
}

impl GitHubProvider {
    /// Whether this credential can reuse the body at a resolved, lowercase
    /// commit without a request. A planner can reserve its limited GraphQL
    /// slots for misses. This neither loads the body nor proves the path
    /// safe: the actual read still checks links, policy and byte bounds.
    pub fn has_pinned_body(
        &self,
        owner: &str,
        repo: &str,
        path: &str,
        commit: &str,
        context: &RequestContext,
    ) -> bool {
        self.contents_spec_for(owner, repo, path, commit)
            .is_ok_and(|spec| self.transport.answers_unasked(&spec, context))
    }

    /// Whether a read of the file would send nothing: its pinned body and
    /// its link proof are both held. A body alone is not enough: another
    /// process's writer may have applied the body and not the proof yet, and
    /// the read would then ask REST for the folder's tree, a request that
    /// depends on when that writer finished.
    fn has_pinned_read(
        &self,
        owner: &str,
        repo: &str,
        path: &str,
        commit: &str,
        context: &RequestContext,
    ) -> bool {
        self.contents_spec_for(owner, repo, path, commit)
            .is_ok_and(|spec| {
                self.transport.answers_unasked(&spec, context)
                    && self
                        .transport
                        .answers_unasked(&super::links::proof_spec(&spec), context)
            })
    }

    /// Reads the files of `groups` (each its repository's paths at a full
    /// commit SHA) by GraphQL, [`FILES_PER_REQUEST`] to a request whatever
    /// their repositories, and keeps each file the answer vouches for as the
    /// pinned answer of its contents read with its link proof (module doc).
    /// Nothing fails: a path this does not keep (already answered, not
    /// vouched for, or any request error) is read as before by whoever reads
    /// it. A cancelled or expired request stops here; the reads then report
    /// it. Returned is the origin's refusal of the credential itself (a 401),
    /// which every read with it would meet: no later chunk is sent, and a
    /// caller that holds the reads' memo hands it to them
    /// ([`crate::RefMemo::record_files_refused`]).
    ///
    /// It asks only when its answers can be kept, a credential is resolved
    /// and GraphQL is not cooling down, and only for paths whose contents
    /// read would otherwise be sent.
    pub async fn warm_files_at_commits(
        &self,
        groups: &[FilesAtCommit<'_>],
        context: &RequestContext,
    ) -> Option<ProviderError> {
        if !self.warms(context) {
            return None;
        }
        let commits = groups
            .iter()
            .filter(|group| is_full_sha(group.commit))
            .map(|group| (group, group.commit.to_ascii_lowercase()))
            .collect::<Vec<_>>();
        let groups = commits
            .iter()
            .map(|(group, commit)| Group {
                owner: group.owner,
                repo: group.repo,
                at: At::Commit(commit.as_str()),
                paths: group.paths,
            })
            .collect::<Vec<_>>();
        // Distinct refs (or a ref and an explicit SHA) can resolve to the
        // same pin. Reuse its first alias so siblings share a folder tree.
        // Deduplicate *before* probing, even when the file is already warm.
        let mut aliases = BTreeMap::new();
        let mut seen = std::collections::HashSet::new();
        let mut wanted = Vec::new();
        for (at, group) in groups.iter().enumerate() {
            let At::Commit(commit) = group.at else {
                continue;
            };
            let alias = if groups.len() == 1 {
                at
            } else {
                *aliases
                    .entry((group.owner, group.repo, commit))
                    .or_insert(at)
            };
            let unique = groups.len() == 1 && group.paths.len() == 1;
            for path in group.paths {
                if path.is_empty() || (!unique && !seen.insert((alias, path.as_str()))) {
                    continue;
                }
                if !self.has_pinned_read(group.owner, group.repo, path, commit, context) {
                    wanted.push(Wanted { group: alias, path });
                }
            }
        }
        self.warm_wanted(&groups, &wanted, &Answered::default(), context)
            .await
    }

    /// [`Self::warm_files_at_commits`] for files at refs a caller is
    /// resolving meanwhile: each group's files are read through the commit
    /// its ref names when GitHub answers, and kept at that commit (module
    /// doc), so the read waits on no resolution. A ref whose resolution an
    /// answer is already held for (fresh or to revalidate) is skipped: its
    /// resolution costs little or nothing, and the files at the commit it
    /// names may already be kept, which only [`Self::warm_files_at_commits`]
    /// knows to skip. A full SHA is no ref to resolve.
    pub async fn warm_files_at_refs(
        &self,
        groups: &[FilesAtRef<'_>],
        context: &RequestContext,
    ) -> ReadAhead {
        if !self.warms(context) {
            return ReadAhead::default();
        }
        let (origins, groups): (Vec<usize>, Vec<Group<'_>>) = groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.reference.is_some_and(is_full_sha))
            .map(|(origin, group)| (origin, group, group.reference.unwrap_or("HEAD")))
            .filter(|(_, group, reference)| {
                self.transport
                    .commit_sha_spec(group.owner, group.repo, reference)
                    .is_ok_and(|spec| !self.transport.holds_answer(&spec, context))
            })
            .map(|(origin, group, reference)| {
                (
                    origin,
                    Group {
                        owner: group.owner,
                        repo: group.repo,
                        at: At::Ref(reference),
                        paths: group.paths,
                    },
                )
            })
            .unzip();
        let mut wanted = Vec::new();
        for (at, group) in groups.iter().enumerate() {
            // Until resolution each ref retains its own answer identity.
            let mut seen = std::collections::HashSet::new();
            for path in group.paths {
                if !path.is_empty() && (group.paths.len() == 1 || seen.insert(path.as_str())) {
                    wanted.push(Wanted { group: at, path });
                }
            }
        }
        let answered = Answered::default();
        let refused = self.warm_wanted(&groups, &wanted, &answered, context).await;
        let answered = answered
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let asked = wanted.iter().map(|file| file.group);
        let mut unanswered = asked
            .filter(|group| !answered.groups.contains(group))
            .map(|group| origins[group])
            .collect::<Vec<_>>();
        unanswered.dedup();
        let files = answered
            .files
            .into_iter()
            .map(|file| AnsweredFile {
                group: origins[file.group],
                ..file
            })
            .collect();
        ReadAhead {
            refused,
            unanswered,
            files,
        }
    }

    /// Whether a read ahead may ask: its answers can be kept, a credential is
    /// resolved and GraphQL is not cooling down.
    fn warms(&self, context: &RequestContext) -> bool {
        self.transport.keeps_answers()
            && context.resolved_credential().is_some()
            && self.transport.graphql_available(context)
    }

    /// Reads `wanted`, [`FILES_PER_REQUEST`] to a request; the origin's
    /// refusal of the credential, after which no later chunk is sent.
    async fn warm_wanted(
        &self,
        groups: &[Group<'_>],
        wanted: &[Wanted<'_>],
        answered: &Answered,
        context: &RequestContext,
    ) -> Option<ProviderError> {
        match wanted
            .chunks(FILES_PER_REQUEST)
            .collect::<Vec<_>>()
            .as_slice()
        {
            [] => None,
            [files] => {
                if context.check().is_ok() {
                    self.warm_chunk(groups, files, answered, context).await
                } else {
                    None
                }
            }
            chunks => {
                use futures_util::stream::{self, StreamExt as _};
                let concurrency = self.transport.read_concurrency();
                let refused = std::sync::Mutex::new(None);
                let refused_now = || {
                    refused
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .is_some()
                };
                stream::iter(chunks.iter().copied())
                    .for_each_concurrent(concurrency, |files| async {
                        if context.check().is_ok()
                            && !refused_now()
                            && self.transport.graphql_available(context)
                            && let Some(error) =
                                self.warm_chunk(groups, files, answered, context).await
                        {
                            refused
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .get_or_insert(error);
                        }
                    })
                    .await;
                refused
                    .into_inner()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            }
        }
    }

    /// Reads `files` in one request and keeps what the answer vouches for;
    /// the origin's refusal of the credential, if that is how it answered.
    /// Each group read at a ref whose answer named its commit joins
    /// `answered`.
    async fn warm_chunk(
        &self,
        groups: &[Group<'_>],
        files: &[Wanted<'_>],
        answered: &Answered,
        context: &RequestContext,
    ) -> Option<ProviderError> {
        let (document, variables, folders) = document(groups, files);
        let mut page = match self
            .transport
            .execute_graphql(&document, variables, context)
            .await
        {
            Ok(page) => page,
            Err(error) => {
                return (error.kind == ProviderErrorKind::Authentication).then_some(error);
            }
        };
        if page.restricted {
            return None;
        }
        let Some(Value::Object(mut repositories)) = page.data.take() else {
            return None;
        };
        // An error names the repository alias it nulled (`["r0"]`) or the
        // object under it (`["r0", "f3"]`; at a ref, under its commit
        // object: `["r0", "c0", "f3"]`, or the commit itself, `["r0", "c0"]`);
        // an error anywhere else leaves nothing of the answer trusted.
        let mut failed = std::collections::BTreeSet::new();
        // Of those, the objects an error left unanswered. Through a ref,
        // GitHub answers a path the commit lacks with `NOT_FOUND` on the
        // object itself: nothing to keep, yet an answer.
        let mut unanswered = std::collections::BTreeSet::new();
        for error in &page.errors {
            let missing = error.error_type.as_deref() == Some("NOT_FOUND") && error.path.len() == 3;
            let mut names = error
                .path
                .iter()
                .take(3)
                .map(|name| name.as_str())
                .collect::<Option<Vec<_>>>();
            if let Some(names) = &mut names {
                if names.get(1).is_some_and(|name| name.starts_with('c')) {
                    names.remove(1);
                }
                #[cfg_attr(
                    octocode_clippy_ratchet,
                    expect(
                        clippy::disallowed_methods,
                        reason = "keeps the alias and the object an error names; a deeper segment names a field of that same object"
                    )
                )]
                names.truncate(2);
            }
            match names.as_deref() {
                Some([repository]) if repository.starts_with('r') => {
                    failed.insert((*repository).to_owned());
                }
                Some([repository, object]) if repository.starts_with('r') => {
                    let object = format!("{repository}/{object}");
                    if !missing {
                        unanswered.insert(object.clone());
                    }
                    failed.insert(object);
                }
                _ => return None,
            }
        }
        // The commit each group's answer is of: a ref's, as its commit
        // object states it.
        let commits = groups
            .iter()
            .enumerate()
            .map(|(group, read)| match read.at {
                At::Commit(commit) => Some(commit.to_owned()),
                At::Ref(_) => repositories
                    .get(&format!("r{group}"))
                    .and_then(|objects| objects.get(format!("c{group}")))
                    .and_then(|commit| commit.get("oid"))
                    .and_then(Value::as_str)
                    .filter(|oid| is_full_sha(oid))
                    .map(str::to_ascii_lowercase),
            })
            .collect::<Vec<_>>();
        {
            let mut stated = answered
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (group, commit) in commits.iter().enumerate() {
                let (Some(commit), At::Ref(_)) = (commit, groups[group].at) else {
                    continue;
                };
                stated.groups.insert(group);
                let repository = format!("r{group}");
                let erred = |alias: String| unanswered.contains(&format!("{repository}/{alias}"));
                if failed.contains(&repository) {
                    continue;
                }
                for (at, file) in files.iter().enumerate() {
                    let folder = (group, split_parent(file.path).0);
                    let folder = folders.iter().position(|known| *known == folder);
                    if file.group == group
                        && !erred(format!("f{at}"))
                        && folder.is_some_and(|folder| !erred(format!("d{folder}")))
                    {
                        stated.files.push(AnsweredFile {
                            group,
                            commit: commit.clone(),
                            path: file.path.to_owned(),
                        });
                    }
                }
            }
        }
        let mut object = |group: usize, alias: &str| -> Option<Value> {
            let repository = format!("r{group}");
            if failed.contains(&repository) || failed.contains(&format!("{repository}/{alias}")) {
                return None;
            }
            let objects = repositories.get_mut(&repository)?;
            match groups[group].at {
                At::Commit(_) => objects.get_mut(alias).map(Value::take),
                // `file(path:)` answers the tree entry; its object is read.
                At::Ref(_) => objects
                    .get_mut(format!("c{group}"))?
                    .get_mut(alias)?
                    .get_mut("object")
                    .map(Value::take),
            }
        };
        let mut trees: BTreeMap<(usize, &str), Vec<Entry>> = BTreeMap::new();
        for (at, (group, dir)) in folders.iter().enumerate() {
            if let Some(entries) = object(*group, &format!("d{at}"))
                .and_then(|folder| serde_json::from_value::<Folder>(folder).ok())
                .and_then(Folder::entries)
            {
                trees.insert((*group, dir), entries);
            }
        }
        for (at, file) in files.iter().enumerate() {
            let (dir, name) = split_parent(file.path);
            let Some(entry) = trees
                .get(&(file.group, dir))
                .and_then(|entries| regular_file(entries, name))
            else {
                continue;
            };
            let Some(commit) = &commits[file.group] else {
                continue;
            };
            let group = &groups[file.group];
            let Ok(spec) = self.contents_spec_for(group.owner, group.repo, file.path, commit)
            else {
                continue;
            };
            if let Some(answer) = object(file.group, &format!("f{at}"))
                .and_then(|blob| serde_json::from_value::<Blob>(blob).ok())
                .and_then(|blob| vouched(blob, entry))
                .and_then(|(text, oid)| raw_page(text, &oid))
            {
                self.transport.keep(&spec, &answer, context);
            }
            // The tree proves the path whatever became of the bytes: a read
            // they do not answer asks REST for them alone.
            self.transport.keep(
                &super::links::proof_spec(&spec),
                &super::links::proof_page(&entry.oid.to_ascii_lowercase()),
                context,
            );
        }
        None
    }
}
