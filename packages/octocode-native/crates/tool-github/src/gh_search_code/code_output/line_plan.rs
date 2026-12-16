//! The file reads a page's line hits need, planned for every row and sent
//! for the rows a page shows: a response window that holds a few rows reads
//! a few files ([`super::super::part`]).
use crate::gh_search_code::Withholds;
use crate::gh_search_code::cut::{Cut, Unlisted};
use crate::gh_search_code::lines::{FileHits, Listing, SharedHits, Window, resolve_files};
use octocode_contract_types::GhSearchCodeQuery;
use octocode_github::{GitHubProvider, ProviderError, RequestContext};
use octocode_runtime_base::security::scan::ContentScan;
use std::ops::Range;

/// Line hits for the files of a `match:"file"` page: a ref search is read
/// at the requested ref's commit; a default-branch search (repo-scoped or
/// owner-wide) at each hit's indexed commit (from its `html_url`), the
/// commit the index matched.
pub(in crate::gh_search_code) struct Resolution {
    /// Common commit for page-level verification; file rows retain their own.
    pub(in crate::gh_search_code) sha: Option<String>,
    pub(in crate::gh_search_code) reference: Option<String>,
    /// Per row: the commit it was read at, and its hits.
    pub(in crate::gh_search_code) hits: Vec<(String, SharedHits)>,
    /// Per row, the hit lines a cut row leaves to its `readHits` read
    /// ([`Resolution::cut`]); a row past its end is listed whole.
    pub(in crate::gh_search_code) unlisted: Vec<Option<Unlisted>>,
}

impl Resolution {
    /// Each row's hits cut to its run (`cuts`, per row; `None`: whole), as
    /// the page's window shares the rows ([`crate::gh_search_code::part`]).
    pub(in crate::gh_search_code) fn cut(&mut self, cuts: &[Option<Cut>], window: Window) {
        self.unlisted = self
            .hits
            .iter_mut()
            .zip(cuts)
            .map(|((_, hits), cut)| {
                let (listed, unlisted) = cut.and_then(|cut| cut.apply(hits, window))?;
                *hits = listed.into();
                Some(unlisted)
            })
            .collect();
    }
}

/// `(owner, repo, commit)` a group of rows is read at.
pub(super) type RepoCommit = (String, String, String);

/// One row's read: its index on the page, its path, and the key of the
/// blob it holds (`<blob sha>.<extension>`) when the index named one.
pub(super) type Read = (usize, String, Option<String>);

/// The rows read at one repository and commit.
struct Group {
    key: RepoCommit,
    /// The distinct files read: identical blobs are read once.
    paths: Vec<String>,
    /// Each file's hits once read.
    files: Vec<Option<SharedHits>>,
}

/// Every row's read, planned before any is sent.
pub(in crate::gh_search_code) struct LinePlan {
    /// A ref search's ref and the commit it resolved to.
    reference: Option<(String, String)>,
    groups: Vec<Group>,
    /// Per page row: its group and file, `None` for a row no group reads
    /// (it keeps its fragments).
    rows: Vec<Option<(usize, usize)>>,
    keywords: Vec<String>,
    alternatives: Vec<String>,
    window: Window,
}

impl LinePlan {
    pub(super) fn new(
        query: &GhSearchCodeQuery,
        rows: usize,
        groups: Vec<(RepoCommit, Vec<Read>)>,
        reference: Option<(String, String)>,
    ) -> Self {
        let mut at = vec![None; rows];
        let groups = groups
            .into_iter()
            .enumerate()
            .map(|(group, (key, reads))| {
                let mut paths: Vec<String> = Vec::new();
                let mut blobs = std::collections::HashMap::new();
                for (index, path, blob) in reads {
                    // Blob ids already include the extension. A path with
                    // no id cannot safely share another file's evidence.
                    let file = match blob {
                        Some(key) => *blobs.entry(key).or_insert_with(|| {
                            paths.push(path);
                            paths.len() - 1
                        }),
                        None => {
                            paths.push(path);
                            paths.len() - 1
                        }
                    };
                    if let Some(slot) = at.get_mut(index) {
                        *slot = Some((group, file));
                    }
                }
                Group {
                    key,
                    files: vec![None; paths.len()],
                    paths,
                }
            })
            .collect();
        let window = query
            .context_lines
            .as_ref()
            .map_or_else(Default::default, |lines| Window {
                before: usize::try_from(lines.before).unwrap_or(0),
                after: usize::try_from(lines.after).unwrap_or(0),
            });
        Self {
            reference,
            groups,
            rows: at,
            keywords: crate::gh_search_code::query::wanted(query)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            alternatives: crate::gh_search_code::query::alternatives(query)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            window,
        }
    }

    /// A repo-scoped file probe already read the only candidate. Scan
    /// those bytes under the target name exactly as a fresh read would.
    pub(in crate::gh_search_code) fn reuse_probe(
        &mut self,
        probe: &mut crate::gh_search_code::search_page::FileRead,
        context: &RequestContext,
        security: &(impl ContentScan + Sync),
    ) -> Result<(), ProviderError> {
        let ([group], Some((source, target))) = (self.groups.as_mut_slice(), probe.source.take())
        else {
            return Ok(());
        };
        if group.paths.as_slice() == [probe.path.as_str()] && group.key.2 == source.resolved_ref {
            let listing = Listing::new(&self.keywords, &self.alternatives, "", self.window);
            let path = target.as_deref().unwrap_or(&probe.path);
            group.files[0] = crate::gh_search_code::lines::scan_all(
                &[(&source.bytes, path)],
                &listing,
                security,
                context,
            )?
            .pop();
        }
        Ok(())
    }

    /// Read the files of `rows` not read yet, concurrently across groups.
    pub(in crate::gh_search_code) async fn read(
        &mut self,
        provider: &GitHubProvider,
        rows: Range<usize>,
        context: &RequestContext,
        security: &(impl ContentScan + Sync),
        withholds: Withholds<'_>,
    ) -> Result<(), ProviderError> {
        let mut wanted: Vec<Vec<usize>> = vec![Vec::new(); self.groups.len()];
        for &(group, file) in self.rows.get(rows).into_iter().flatten().flatten() {
            if self.groups[group].files[file].is_none() && !wanted[group].contains(&file) {
                wanted[group].push(file);
            }
        }
        if wanted.iter().all(Vec::is_empty) {
            return context.check();
        }
        let listing = Listing::new(&self.keywords, &self.alternatives, "", self.window);
        // One GraphQL request reads the first uncached files, whatever their
        // repositories, with their folders' trees, and keeps each file it
        // vouches for as the answer its read below then finds. GraphQL
        // requests go one at a time (the transport's GraphQL lane), so the
        // rest are read by REST at once, beside it, not in one more GraphQL
        // request each (2026-12-04: a 100-file page took 34-47 s in ten
        // serial requests).
        // Build each path batch once. The GraphQL request and its
        // subsequent reads borrow the same paths and repository identity.
        #[derive(Default)]
        struct Batch {
            files: Vec<usize>,
            paths: Vec<String>,
        }
        let mut room = octocode_github::FILES_PER_REQUEST;
        let mut remaining: usize = wanted.iter().map(Vec::len).sum();
        let parts = self
            .groups
            .iter()
            .zip(wanted)
            .map(|(group, files)| {
                let (mut warm, mut rest) = (Batch::default(), Batch::default());
                for file in files {
                    let path = &group.paths[file];
                    // Only probe ahead while a later file could use this
                    // slot. When all remaining files fit, the provider
                    // already filters cached bodies before sending.
                    let reserve = room > 0
                        && !withholds(path)
                        && (remaining <= room
                            || !provider.has_pinned_body(
                                &group.key.0,
                                &group.key.1,
                                path,
                                &group.key.2,
                                context,
                            ));
                    remaining -= 1;
                    let batch = if reserve {
                        room -= 1;
                        &mut warm
                    } else {
                        &mut rest
                    };
                    batch.files.push(file);
                    batch.paths.push(path.clone());
                }
                (&group.key, warm, rest)
            })
            .collect::<Vec<_>>();
        let warm = parts
            .iter()
            .filter(|(_, batch, _)| !batch.paths.is_empty())
            .map(|(key, batch, _)| octocode_github::FilesAtCommit {
                owner: &key.0,
                repo: &key.1,
                commit: &key.2,
                paths: &batch.paths,
            })
            .collect::<Vec<_>>();
        // Warmed files wait for the request. All other reads start now.
        let read_part = async |key: &RepoCommit, batch: &Batch| {
            if batch.paths.is_empty() {
                return Ok(Vec::new());
            }
            resolve_files(
                provider,
                &key.0,
                &key.1,
                &key.2,
                &batch.paths,
                &listing,
                context,
                security,
                withholds,
            )
            .await
        };
        let warmed_reads = async {
            if let Some(error) = provider.warm_files_at_commits(&warm, context).await {
                return Err(error);
            }
            Ok(futures_util::future::join_all(
                parts.iter().map(|(key, batch, _)| read_part(key, batch)),
            )
            .await)
        };
        let direct_reads = futures_util::future::join_all(
            parts.iter().map(|(key, _, batch)| read_part(key, batch)),
        );
        let (warmed_results, direct_results) =
            futures_util::future::join(warmed_reads, direct_reads).await;
        let mut updates = Vec::new();
        for ((at, (_, warm, rest)), (from_warm, direct)) in parts
            .iter()
            .enumerate()
            .zip(warmed_results?.into_iter().zip(direct_results))
        {
            let files = warm.files.iter().chain(&rest.files).copied();
            updates.extend(
                files
                    .zip(from_warm?.into_iter().chain(direct?))
                    .map(|(file, hits)| (at, file, hits)),
            );
        }
        for (at, file, hits) in updates {
            self.groups[at].files[file] = Some(hits);
        }
        Ok(())
    }

    /// The hits of `rows` (read by [`LinePlan::read`]): a row no group
    /// reads keeps its fragments (`Unavailable` at no commit).
    pub(in crate::gh_search_code) fn resolution(&self, rows: Range<usize>) -> Resolution {
        let hits = self
            .rows
            .get(rows)
            .unwrap_or_default()
            .iter()
            .map(|slot| match slot {
                Some((group, file)) => {
                    let group = &self.groups[*group];
                    let hits = group.files[*file]
                        .clone()
                        .unwrap_or_else(|| FileHits::Unavailable.into());
                    (group.key.2.clone(), hits)
                }
                None => (String::new(), FileHits::Unavailable.into()),
            })
            .collect::<Vec<_>>();
        let sha = match &self.reference {
            Some((_, sha)) => Some(sha.clone()),
            None => {
                let mut shas = hits
                    .iter()
                    .map(|(sha, _)| sha.as_str())
                    .filter(|sha| !sha.is_empty());
                let first = shas.next().map(str::to_owned);
                first.filter(|sha| shas.all(|other| other == sha))
            }
        };
        Resolution {
            sha,
            reference: self.reference.as_ref().map(|(name, _)| name.clone()),
            hits,
            unlisted: Vec::new(),
        }
    }

    /// The context listed around each hit.
    pub(in crate::gh_search_code) fn window(&self) -> Window {
        self.window
    }
}
