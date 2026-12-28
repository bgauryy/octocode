//! Files of one commit read in a few requests: one GraphQL document names
//! each commit (`object(expression:)`) and reads each file's tree entry and
//! blob under it (`Commit.file(path:) { mode type oid object { ... } }`), with
//! no folder tree listings, so a page of N hit files in K folders costs one
//! request instead of N + K REST reads, and one file costs one request instead
//! of its folder's tree and its contents read. A file the answer vouches for
//! is kept as the pinned answer of its own contents read, beside the proof
//! that no symlink is on its path: its later read at that commit (the caller's
//! own, or another tool's) sends nothing. A regular file whose bytes it cannot
//! vouch for keeps the proof alone: its read asks REST for the bytes and for
//! no tree. Anything else is left to that read, which asks REST as before:
//! GraphQL only ever saves requests, it never decides an answer.
//!
//! The answer proves a path a regular file with no link on it when:
//! - `Commit.file(path:)` resolves to a tree entry: GitHub walks real
//!   directories only and answers `null` through any symlinked directory, so
//!   no directory above the file is a link;
//! - that entry is a regular blob (`type` `"blob"`, mode `100644` or `100755`),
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
//! ([`GitHubProvider::warm_files_at_refs`]): the document passes the ref as
//! the commit expression instead of a SHA and reads `Commit.oid` beside every
//! `Commit.file(path:)` entry, so all it vouches for is of the commit whose id
//! it states, and is kept at that commit. A read whose ref resolved to that
//! commit then sends nothing; one that resolved elsewhere (the ref moved in
//! between) finds nothing kept at its commit and reads as before.
use reqwest::header::{CONTENT_TYPE, ETAG, HeaderMap, HeaderValue};
use serde::Deserialize;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;

use super::{GitHubProvider, is_full_sha};
use crate::{ProviderError, ProviderErrorKind, RequestContext, ResponsePage};

/// Files one GraphQL request names: a page's worth, so each answer stays a few
/// megabytes at most ([`BLOB_TEXT_BYTES`] each).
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
    is_binary: Option<bool>,
    #[serde(default)]
    is_truncated: Option<bool>,
    text: Option<String>,
}

#[derive(Deserialize)]
struct Entry {
    mode: u32,
    #[serde(rename = "type")]
    kind: String,
    oid: String,
    object: Option<Value>,
}

const BLOB_FIELDS: &str = "... on Blob { oid byteSize isBinary isTruncated text }";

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

/// A file a read ahead at a ref answered: its group, its path and the commit
/// (a full, lowercase SHA) the answer states it is of.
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
    /// commit, or one with an error on the file other than GitHub's not-found,
    /// did not.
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
/// alias `r{g}` (`repository(owner:$o{g},name:$n{g})`) with its commit object
/// `c{g}`, and each file `f{i}` is read as a `TreeEntry` (`mode`, `type`,
/// `oid`, `object`) under `c{g}` via `Commit.file(path:)`.
fn document(groups: &[Group<'_>], files: &[Wanted<'_>]) -> (String, Value) {
    let mut variables = json!({});
    let mut declared = Vec::new();
    let mut repositories: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (at, file) in files.iter().enumerate() {
        declared.push(format!("$f{at}:String!"));
        variables[format!("f{at}")] = json!(file.path);
        repositories.entry(file.group).or_default().push(format!(
            "f{at}: file(path:$f{at}) {{ mode type oid object {{ {BLOB_FIELDS} }} }}"
        ));
    }
    let mut selections = Vec::new();
    for (group, fields) in &repositories {
        declared.push(format!(
            "$o{group}:String!,$n{group}:String!,$c{group}:String!"
        ));
        variables[format!("o{group}")] = json!(groups[*group].owner);
        variables[format!("n{group}")] = json!(groups[*group].repo);
        let expression = match groups[*group].at {
            At::Commit(commit) => commit,
            At::Ref(reference) => reference,
        };
        variables[format!("c{group}")] = json!(expression);
        let fields = fields.join(" ");
        selections.push(format!(
            "r{group}: repository(owner:$o{group},name:$n{group}){{ c{group}: object(expression:$c{group}) {{ ... on Commit {{ oid {fields} }} }} }}"
        ));
    }
    (
        format!(
            "query({}){{ {} }}",
            declared.join(","),
            selections.join(" ")
        ),
        variables,
    )
}

/// The git object id of a blob holding `bytes`.
pub(super) fn blob_oid(bytes: &[u8]) -> String {
    let mut digest = Sha1::new();
    digest.update(format!("blob {}\0", bytes.len()).as_bytes());
    digest.update(bytes);
    hex::encode(digest.finalize())
}

/// Whether `entry` is a regular file: the proof that no link is on its path
/// (module doc).
fn regular_file(entry: &Entry) -> bool {
    entry.kind == "blob" && REGULAR_MODES.contains(&entry.mode) && is_full_sha(&entry.oid)
}

fn alias_index(segment: &Value, prefix: char) -> Option<usize> {
    let digits = segment.as_str()?.strip_prefix(prefix)?;
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    digits.parse().ok()
}

fn is_any_alias(segment: &Value) -> bool {
    ['r', 'c', 'f']
        .into_iter()
        .any(|prefix| alias_index(segment, prefix).is_some())
}

/// `text` when the answer vouches for it as the bytes of the regular file
/// with object id `entry_oid` (module doc), else `None`.
fn vouched(blob: Blob, entry_oid: &str) -> Option<(String, String)> {
    let text = blob.text?;
    let whole = blob.is_binary == Some(false)
        && blob.is_truncated == Some(false)
        && blob.byte_size == text.len();
    (whole
        && entry_oid.eq_ignore_ascii_case(&blob.oid)
        && blob_oid(text.as_bytes()).eq_ignore_ascii_case(&blob.oid))
    .then(|| (text, blob.oid.to_ascii_lowercase()))
}

/// The page a REST contents read of the raw media type answers for a file
/// holding `text`: its bytes, typed raw, with the blob id as its `ETag`.
pub(super) fn raw_page(text: String, oid: &str) -> Option<ResponsePage> {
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
    /// and the GraphQL quota covers the batch, and only for paths whose
    /// contents read would otherwise be sent.
    pub async fn warm_files_at_commits(
        &self,
        groups: &[FilesAtCommit<'_>],
        context: &RequestContext,
    ) -> Option<ProviderError> {
        if !self.warms(context, 1) {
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
        // same pin. Reuse its first alias so equivalent pins share one commit.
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
        let chunks = wanted.len().div_ceil(FILES_PER_REQUEST);
        if chunks == 0 || !self.warms(context, chunks) {
            return None;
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
        if !self.warms(context, 1) {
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
        let chunks = wanted.len().div_ceil(FILES_PER_REQUEST);
        if chunks == 0 || !self.warms(context, chunks) {
            return ReadAhead::default();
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

    /// Whether a read ahead of `planned` requests may ask: its answers can be
    /// kept, a credential is resolved, and the GraphQL quota covers the batch.
    fn warms(&self, context: &RequestContext, planned: usize) -> bool {
        self.transport.keeps_answers()
            && context.resolved_credential().is_some()
            && self.transport.graphql_covers(context, planned)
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
                            && self.transport.graphql_covers(context, 1)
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
        let (document, variables) = document(groups, files);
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
        // An error naming `r{g}`, `c{g}`, or `f{i}` under it distrusts only
        // that group or file; an error with no path or naming an alias not in
        // the document leaves nothing of the chunk trusted.
        let in_chunk: std::collections::BTreeSet<usize> =
            files.iter().map(|file| file.group).collect();
        let mut failed_groups = std::collections::BTreeSet::new();
        let mut failed_files = std::collections::BTreeSet::new();
        // Of those, the files an error left unanswered. Through a ref, GitHub
        // answers a path the commit lacks with `NOT_FOUND` on the file entry
        // itself: nothing to keep, yet an answer.
        let mut unanswered_files = std::collections::BTreeSet::new();
        for error in &page.errors {
            let group = error
                .path
                .first()
                .and_then(|segment| alias_index(segment, 'r'))
                .filter(|group| in_chunk.contains(group))?;
            match error.path.get(1) {
                None => {
                    failed_groups.insert(group);
                }
                Some(commit_seg) if alias_index(commit_seg, 'c') == Some(group) => {
                    match error.path.get(2) {
                        None => {
                            failed_groups.insert(group);
                        }
                        Some(file_seg) if alias_index(file_seg, 'f').is_some() => {
                            let at = alias_index(file_seg, 'f')
                                .filter(|&at| at < files.len() && files[at].group == group)?;
                            let missing = error.error_type.as_deref() == Some("NOT_FOUND")
                                && error.path.len() == 3;
                            if !missing {
                                unanswered_files.insert(at);
                            }
                            failed_files.insert(at);
                        }
                        Some(seg) if is_any_alias(seg) => return None,
                        Some(_) => {
                            failed_groups.insert(group);
                        }
                    }
                }
                Some(seg) if is_any_alias(seg) => return None,
                Some(_) => {
                    failed_groups.insert(group);
                }
            }
        }
        // The commit each group's answer is of, as its commit object states it.
        let commits = groups
            .iter()
            .enumerate()
            .map(|(group, read)| {
                if failed_groups.contains(&group) {
                    return None;
                }
                let oid = repositories
                    .get(&format!("r{group}"))
                    .and_then(|objects| objects.get(format!("c{group}")))
                    .and_then(|commit| commit.get("oid"))
                    .and_then(Value::as_str)
                    .filter(|oid| is_full_sha(oid))
                    .map(str::to_ascii_lowercase)?;
                match read.at {
                    At::Commit(commit) => oid.eq_ignore_ascii_case(commit).then_some(oid),
                    At::Ref(_) => Some(oid),
                }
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
                for (at, file) in files.iter().enumerate() {
                    if file.group == group && !unanswered_files.contains(&at) {
                        stated.files.push(AnsweredFile {
                            group,
                            commit: commit.clone(),
                            path: file.path.to_owned(),
                        });
                    }
                }
            }
        }
        let mut entry_of = |group: usize, at: usize| -> Option<Entry> {
            if failed_groups.contains(&group) || failed_files.contains(&at) {
                return None;
            }
            let raw = repositories
                .get_mut(&format!("r{group}"))?
                .get_mut(format!("c{group}"))?
                .get_mut(format!("f{at}"))?
                .take();
            serde_json::from_value(raw).ok()
        };
        for (at, file) in files.iter().enumerate() {
            let Some(entry) = entry_of(file.group, at).filter(regular_file) else {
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
            let Some(blob) = entry
                .object
                .and_then(|object| serde_json::from_value::<Blob>(object).ok())
                .filter(|blob| entry.oid.eq_ignore_ascii_case(&blob.oid))
            else {
                continue;
            };
            if let Some(answer) =
                vouched(blob, &entry.oid).and_then(|(text, oid)| raw_page(text, &oid))
            {
                self.transport.keep(&spec, &answer, context);
            }
            // The tree entry and its matching blob prove the path whatever
            // became of the bytes: a read they do not answer asks REST for
            // them alone.
            self.transport.keep(
                &super::links::proof_spec(&spec),
                &super::links::proof_page(&entry.oid.to_ascii_lowercase()),
                context,
            );
        }
        None
    }
}
