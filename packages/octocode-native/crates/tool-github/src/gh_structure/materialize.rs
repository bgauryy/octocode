//! `materialize`: write a listing's whole selection under the Octocode home.
use super::*;
use crate::gh_git::blobs::BlobSource;
use std::path::{Path, PathBuf};

mod blobs;
mod links;
mod snapshot;
use blobs::{Blobs, Fetched, wave_len};
use snapshot::{FileIdentity, Store};
#[cfg(test)]
mod tests;
mod writer;
pub(super) use writer::{Acquired, MaterializeSkips, MaterializeWriter, write_error};

/// Write the selection's files under `location.path` (the listed
/// directory) and return where a continuation resumes, if anywhere. The whole
/// selection, not the listing page shown: only the call's own time stops it.
pub(super) async fn materialize_page(
    provider: &GitHubProvider,
    query: &GhStructureQueryTree,
    scope: &Scope,
    commit_sha: &str,
    selection: &[TreeEntry],
    unwritten: &[String],
    home: &Path,
    blobs: Option<&BlobSource>,
    context: &RequestContext,
    value: &mut Value,
) -> Result<Option<MaterializeResume>, ProviderError> {
    let offset = query
        .materialize_offset
        .map_or(0, octocode_engine::num::saturating_usize);
    let snapshot = Snapshot {
        owner: &query.owner,
        repo: &query.repo,
        commit: commit_sha,
        root: home,
        blobs,
    };
    let Some(outcome) =
        materialize_tree(provider, &snapshot, selection, offset, &scope.path, context).await?
    else {
        // Nothing selected to write, yet folders below the depth may hold
        // what the globs keep: the row still says they were not written.
        if offset == 0 && !unwritten.is_empty() {
            value["calls"]["expandDepth"] = expand_depth(query, scope, commit_sha, &unwritten[0])?;
            octocode_runtime_base::response::paging::mark_partial(
                value,
                octocode_runtime_base::response::paging::PartialReason::MaterializeDepth,
                &[],
            );
        }
        return Ok(None);
    };
    // Always advance unfinished walks. A fresh request can also offer one
    // replay for transient reads. Its explicit offset (even zero) keeps
    // another failure from issuing the same cursor indefinitely.
    let replay = outcome.retryable && query.materialize_offset.is_none();
    let resume = outcome
        .next_offset
        .or_else(|| replay.then_some(offset))
        .map(|offset| MaterializeResume { offset });
    // Folders at the listing's depth are listed, not written: `location.skipped`
    // names each (`<path>/`), so a local search below them is not mistaken
    // for absence, and `expandDepth` writes them.
    if let Some(first) = unwritten.first() {
        value["calls"]["expandDepth"] = expand_depth(query, scope, commit_sha, first)?;
    }
    let mut location = outcome.location;
    if !unwritten.is_empty() {
        let skipped = location
            .as_object_mut()
            .map(|location| location.entry("skipped").or_insert_with(|| json!([])));
        if let Some(Value::Array(skipped)) = skipped {
            skipped.extend(
                unwritten
                    .iter()
                    .map(|folder| json!(format!("{}/", relative(folder, &scope.path)))),
            );
        }
    }
    // The checkout is complete when this listing wrote everything it can name
    // as text: no offset left, no folder below the depth, and no file skipped
    // but those that are not text (`location.skipped` still names them).
    let finished = resume.is_none() && unwritten.is_empty() && !outcome.gap;
    location["coverage"] = json!({"state": if finished { "complete" } else { "partial" }});
    value["location"] = location;
    if outcome.gap {
        mark_materialize_partial(value);
    }
    if !unwritten.is_empty() {
        octocode_runtime_base::response::paging::mark_partial(
            value,
            octocode_runtime_base::response::paging::PartialReason::MaterializeDepth,
            &[],
        );
    }
    octocode_runtime_base::response::paging::push_warnings(value, outcome.warnings);
    Ok(resume)
}

/// The materialize that writes what a depth-bounded one left out: the same
/// listing at the deepest `maxDepth`, from its first page, pinned to the
/// commit; at that depth already, the first unwritten folder itself.
pub(super) fn expand_depth(
    query: &GhStructureQueryTree,
    scope: &Scope,
    commit_sha: &str,
    first_unwritten: &str,
) -> Result<Value, ProviderError> {
    let mut next = query_row(
        &GhStructureQueryTree {
            ref_: Some(commit_sha.parse().map_err(
                |error: octocode_contract_types::error::ConversionError| {
                    ProviderError::new(ProviderErrorKind::Decode, error.to_string())
                },
            )?),
            ..query.clone()
        },
        &["rowOffset", "materializeOffset"],
    );
    let deepest = max_listing_depth();
    next["maxDepth"] = json!(deepest);
    next["materialize"] = json!(true);
    if scope.depth >= deepest {
        next["path"] = json!(first_unwritten);
    }
    Ok(continuation(next))
}

/// Where in the selection a continuation resumes.
#[derive(Clone, Copy)]
pub(super) struct MaterializeResume {
    pub(super) offset: usize,
}

/// A materialized checkout that misses files the listing names leaves the
/// row partial even when there is no further work to offer.
pub(super) fn mark_materialize_partial(value: &mut Value) {
    if value.get("location").is_none() {
        return;
    }
    octocode_runtime_base::response::paging::mark_partial(
        value,
        octocode_runtime_base::response::paging::PartialReason::MaterializeIncomplete,
        &[],
    );
}

/// A partial checkout says so once: when the row's `partialReasons` state
/// it, `location.coverage` holds no `state:"partial"` beside them, and a
/// coverage left with nothing else to say is absent (its reference: absent
/// when partialReasons states the page partial and nothing else is said).
pub(super) fn state_checkout_partial_once(value: &mut Value) {
    let reasons = value
        .get("partialReasons")
        .and_then(Value::as_array)
        .is_some_and(|reasons| !reasons.is_empty());
    let Some(Value::Object(location)) = value.get_mut("location") else {
        return;
    };
    let Some(Value::Object(coverage)) = location.get_mut("coverage") else {
        return;
    };
    if reasons && coverage.get("state").and_then(Value::as_str) == Some("partial") {
        coverage.remove("state");
        if coverage.is_empty() {
            location.shift_remove("coverage");
        }
    }
}

#[derive(Debug)]
pub(super) struct MaterializeOutcome {
    pub(super) location: Value,
    pub(super) next_offset: Option<usize>,
    pub(super) warnings: Vec<String>,
    /// A skip that leaves text unwritten (`location.skipped`): not a binary.
    pub(super) gap: bool,
    /// A file failed to read (not oversized): reading it again can write it.
    pub(super) retryable: bool,
}

/// The commit a materialize writes, and the Octocode home it writes under.
pub(super) struct Snapshot<'a> {
    pub(super) owner: &'a str,
    pub(super) repo: &'a str,
    pub(super) commit: &'a str,
    pub(super) root: &'a Path,
    /// Where file bytes come from besides REST reads, when git can serve them.
    pub(super) blobs: Option<&'a BlobSource>,
}

/// Where materialized checkouts live under the Octocode home, versioned so
/// a layout change never shares a path with another writer's files. A `v4`
/// snapshot may hold a link's target bytes under the link's name (its walk
/// read a link the Contents API types `file`), so none is read again.
pub(super) const MATERIALIZE_LAYOUT: [&str; 3] = ["tmp", "materialize", "trees"];

/// How deep each snapshot sits under [`materialize_root`]:
/// `owner/repo/commit`.
pub const SNAPSHOT_DEPTH: usize = 3;

/// Root of every materialized checkout under the cache home; local tools may
/// read it.
pub fn materialize_root(home: &Path) -> PathBuf {
    MATERIALIZE_LAYOUT
        .iter()
        .fold(home.to_path_buf(), |path, segment| path.join(segment))
}

/// Offer a bounded local copy to the provider for verification against
/// its own authenticated tree. A missing or modified copy is a normal miss.
pub async fn reuse_snapshot(
    home: &Path,
    provider: &GitHubProvider,
    group: &octocode_github::FilesAtCommit<'_>,
    context: &RequestContext,
    memo: &octocode_github::RefMemo,
) -> Vec<String> {
    use octocode_runtime_base::private_file::{BeneathDir, read_limited};
    let mut reused = Vec::new();
    if !octocode_github::is_full_sha(group.commit)
        || [group.owner, group.repo]
            .iter()
            .any(|s| !crate::gh_shared::is_repo_relative(s) || s.contains('/'))
    {
        return reused;
    }
    let root = materialize_root(home)
        .join(group.owner)
        .join(group.repo)
        .join(group.commit);
    for path in group.paths {
        if !crate::gh_shared::is_repo_relative(path)
            || provider.has_pinned_body(group.owner, group.repo, path, group.commit, context)
            || context.budget.check().is_err()
        {
            continue;
        }
        let file = root.join(path);
        let boundary = home.to_owned();
        let limit = context.budget.max_body_bytes as u64;
        let Ok(Some(text)) = tokio::task::spawn_blocking(move || {
            let dir = BeneathDir::open(&boundary, file.parent()?).ok()?;
            let source = dir.open_file(file.file_name()?).ok()?;
            String::from_utf8(read_limited(source, limit).ok()?).ok()
        })
        .await
        else {
            continue;
        };
        let request = octocode_github::ContentRequest {
            owner: group.owner.to_owned(),
            repo: group.repo.to_owned(),
            path: path.clone(),
            reference: Some(group.commit.to_owned()),
        };
        if provider
            .reuse_snapshot_file(&request, text, context, memo)
            .await
        {
            reused.push(path.clone());
        }
    }
    reused
}

/// Write `entries[offset..]` under the locked, content-verified snapshot,
/// reading up to [`read_concurrency`] files ahead and writing them in listing
/// order. The call's own limits stop the walk, never a count of files or bytes:
/// past three quarters of its time, or at a rate limit or deadline, it resumes
/// from that entry with what it wrote kept, so the row still reaches its
/// caller. `location.path` is the listed directory.
pub(super) async fn materialize_tree(
    provider: &GitHubProvider,
    snapshot: &Snapshot<'_>,
    entries: &[TreeEntry],
    offset: usize,
    listed: &str,
    context: &RequestContext,
) -> Result<Option<MaterializeOutcome>, ProviderError> {
    if offset >= entries.len() {
        return Ok(None);
    }
    let mut store = Store::open(snapshot, context).await?;
    let requested_offset = offset;
    let offset = store
        .resume_offset(snapshot.root, entries, requested_offset, context)
        .await?;
    let root = store.root.clone();
    let now = std::time::Instant::now();
    let time_left = context.budget.deadline.saturating_duration_since(now);
    let stop_at = now + time_left.mul_f64(0.75);
    let read_limit = context.budget.max_body_bytes;
    let mut writer = MaterializeWriter {
        root: &root,
        home: snapshot.root,
        written: 0,
        cursor: offset,
        stopped: None,
        skips: store.prior_skips(&entries[..offset], read_limit),
        recorded: Vec::new(),
    };
    let mut git = Blobs::new(snapshot.blobs);
    let mut next = offset;
    'walk: while next < entries.len() {
        // A wave starts only with time left, once something was written.
        if writer.cursor > offset && std::time::Instant::now() >= stop_at {
            break;
        }
        let wave = &entries[next..next + wave_len(&entries[next..], read_limit)];
        next += wave.len();
        let mut acquired =
            acquire_wave(provider, snapshot, &store, &mut git, wave, read_limit).await;
        use futures_util::StreamExt as _;
        // Up to `read_concurrency` REST reads run ahead of the writer; a slow
        // file holds back only the writes after it, never the next reads.
        let mut reads = futures_util::stream::iter(wave.iter().zip(acquired.drain(..)))
            .map(|(entry, held)| async move {
                match held {
                    Some(held) => (entry, held),
                    None => (entry, rest_read(provider, snapshot, entry, context).await),
                }
            })
            .buffered(read_concurrency(provider));
        while let Some((entry, read)) = reads.next().await {
            // The stop applies once the call wrote something: a call that
            // wrote nothing would resume at the same entry for ever.
            let out_of_time = writer.cursor > offset && std::time::Instant::now() >= stop_at;
            if out_of_time || !writer.write(entry, read).await? {
                break 'walk;
            }
        }
    }
    let has_more = writer.cursor < entries.len();
    // A link is judged against the whole selection, once all of it is walked.
    if !has_more {
        links::write_links(
            provider,
            snapshot,
            &store,
            entries,
            &mut writer.skips,
            context,
        )
        .await?;
    }
    store
        .record(std::mem::take(&mut writer.recorded), &writer.skips)
        .await?;
    let local = if listed.is_empty() {
        root.clone()
    } else {
        root.join(listed)
    };
    // The snapshot is the commit segment of `location.path`; `coverage` (set
    // by the page) is the only coverage flag.
    let mut location = json!({
        "path": local.to_string_lossy(),
        "coverage": {"state": if has_more { "partial" } else { "complete" }}});
    // A resume from an earlier entry than asked (a snapshot file went
    // missing or changed) rewrites it: bookkeeping, not a gap, so unsaid.
    let mut warnings = writer.skips.warnings();
    warnings.extend(writer.stopped.take());
    if !writer.skips.is_empty() {
        // Named from the listed directory, as the listing names its entries.
        location["skipped"] = json!(
            writer
                .skips
                .paths()
                .iter()
                .map(|path| relative(path, listed))
                .chain(writer.skips.links.iter().map(|link| link.shown(listed)))
                .collect::<Vec<_>>()
        );
    }
    Ok(Some(MaterializeOutcome {
        location,
        next_offset: has_more.then_some(writer.cursor),
        warnings,
        gap: writer.skips.leaves_a_gap(),
        retryable: writer.skips.retryable,
    }))
}

/// What each entry of `wave` has before any REST read: what needs no
/// request (not a file, withheld, oversized by its listed size, already in
/// the snapshot), and what git fetched for the rest in one transfer. `None`
/// is read over REST.
async fn acquire_wave(
    provider: &GitHubProvider,
    snapshot: &Snapshot<'_>,
    store: &Store,
    git: &mut Blobs<'_>,
    wave: &[TreeEntry],
    read_limit: usize,
) -> Vec<Option<Acquired>> {
    use futures_util::StreamExt as _;
    let mut acquired: Vec<Option<Acquired>> = futures_util::stream::iter(wave)
        .map(|entry| async move {
            if entry.kind == EntryKind::Dir {
                return Some(Acquired::NotAFile);
            }
            // A credential-named file or link is withheld before any request.
            if octocode_runtime_base::policy::discovery::is_sensitive_repository_file(&entry.path) {
                return Some(Acquired::Withheld);
            }
            if entry.kind == EntryKind::Link {
                return Some(Acquired::NotAFile);
            }
            // Past what this call may read, by its listed size: asking
            // would spend a request on the same refusal.
            if entry.size.is_some_and(|size| size > read_limit as u64) {
                return Some(Acquired::Oversized);
            }
            // A file this snapshot already holds is not read again.
            if crate::gh_shared::is_repo_relative(&entry.path)
                && let Some(identity) = store.kept(snapshot.root, &entry.path).await
            {
                return Some(Acquired::Kept(identity));
            }
            None
        })
        .buffered(read_concurrency(provider))
        .collect()
        .await;
    // A link's blob is its text: it comes with the files of its wave, for the
    // links written once the walk ends.
    let reads_link = |entry: &TreeEntry, held: &Option<Acquired>| {
        entry.kind == EntryKind::Link
            && matches!(held, Some(Acquired::NotAFile))
            && store.link_text(&entry.path).is_none()
    };
    let mut wanted: Vec<String> = wave
        .iter()
        .zip(&acquired)
        .filter(|(entry, held)| held.is_none() || reads_link(entry, held))
        .filter_map(|(entry, _)| entry.oid.clone())
        .collect();
    wanted.sort_unstable();
    wanted.dedup();
    let fetched = git
        .wave(snapshot.owner, snapshot.repo, wanted, read_limit)
        .await;
    for (entry, held) in wave.iter().zip(&mut acquired) {
        if reads_link(entry, held)
            && let (Ok(fetched), Some(oid)) = (&fetched, &entry.oid)
            && let Some(Fetched::Bytes(bytes)) = fetched.get(oid)
            && let Some(text) = link_text(bytes)
        {
            store.note_link(entry.path.clone(), text);
        }
        let (None, Some(oid)) = (&held, &entry.oid) else {
            continue;
        };
        *held = match &fetched {
            Err(error) => Some(Acquired::Read(Err(error.clone()))),
            Ok(fetched) => match fetched.get(oid) {
                Some(Fetched::Bytes(bytes)) => Some(Acquired::Read(git_read(
                    bytes.clone(),
                    oid,
                    snapshot.commit,
                ))),
                Some(Fetched::Oversized) => Some(Acquired::Oversized),
                None => None,
            },
        };
    }
    acquired
}

/// The read the REST path would have produced for these bytes: admitted by
/// the one text rule, naming the blob in a refusal.
fn git_read(
    bytes: bytes::Bytes,
    oid: &str,
    commit: &str,
) -> Result<octocode_github::ContentResponse, ProviderError> {
    let read = octocode_github::ContentResponse {
        raw_response_bytes: bytes.len(),
        bytes,
        resolved_ref: commit.to_owned(),
        blob: Some(oid.to_owned()),
    };
    crate::gh_shared::text::admit_read(&read)?;
    Ok(read)
}

/// Bytes over REST, admitted by the one text rule: a file it refuses is the
/// typed binary-file failure, skipped as unreadable. The snapshot stores
/// them: no saved answer keeps them again.
async fn rest_read(
    provider: &GitHubProvider,
    snapshot: &Snapshot<'_>,
    entry: &TreeEntry,
    context: &RequestContext,
) -> Acquired {
    let read = provider
        .get_file_bytes_kept_by_caller(
            &octocode_github::ContentRequest {
                owner: snapshot.owner.to_owned(),
                repo: snapshot.repo.to_owned(),
                path: entry.path.clone(),
                reference: Some(snapshot.commit.to_owned()),
            },
            context,
        )
        .await
        .and_then(|read| {
            crate::gh_shared::text::admit_read(&read)?;
            Ok(read)
        });
    Acquired::Read(read)
}
