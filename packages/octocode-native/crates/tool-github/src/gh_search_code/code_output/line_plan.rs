//! The file reads a page's line hits need, planned for every row and sent
//! for the rows a page shows: a response window that holds a few rows reads
//! a few files ([`super::super::part`]).
use crate::gh_search_code::Withholds;
use crate::gh_search_code::cut::{Cut, Unlisted};
use crate::gh_search_code::lines::{FileHits, Listing, Window, resolve_files};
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
    pub(in crate::gh_search_code) hits: Vec<(String, FileHits)>,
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
                *hits = listed;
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
    files: Vec<Option<FileHits>>,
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
                let mut blobs: Vec<Option<String>> = Vec::new();
                for (index, path, blob) in reads {
                    let file = blob
                        .as_deref()
                        .and_then(|blob| {
                            blobs.iter().position(|seen| seen.as_deref() == Some(blob))
                        })
                        .unwrap_or_else(|| {
                            paths.push(path);
                            blobs.push(blob);
                            paths.len() - 1
                        });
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
        let listing = Listing {
            keywords: &self.keywords,
            alternatives: &self.alternatives,
            goal: "",
            window: self.window,
        };
        // One GraphQL request reads the first of these files, whatever their
        // repositories, with their folders' trees, and keeps each file it
        // vouches for as the answer its read below then finds. GraphQL
        // requests go one at a time (the transport's GraphQL lane), so the
        // rest are read by REST at once, beside it, not in one more GraphQL
        // request each (2026-12-04: a 100-file page took 34-47 s in ten
        // serial requests).
        let mut warmed = vec![Vec::new(); self.groups.len()];
        let mut room = octocode_github::FILES_PER_REQUEST;
        for (at, (group, files)) in self.groups.iter().zip(&wanted).enumerate() {
            for &file in files {
                if room > 0 && !withholds(&group.paths[file]) {
                    warmed[at].push(file);
                    room -= 1;
                }
            }
        }
        let warm_paths = self
            .groups
            .iter()
            .zip(&warmed)
            .map(|(group, files)| {
                files
                    .iter()
                    .map(|&file| group.paths[file].clone())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let warm = self
            .groups
            .iter()
            .zip(&warm_paths)
            .filter(|(_, paths)| !paths.is_empty())
            .map(|(group, paths)| octocode_github::FilesAtCommit {
                owner: &group.key.0,
                repo: &group.key.1,
                commit: &group.key.2,
                paths,
            })
            .collect::<Vec<_>>();
        let listing = &listing;
        // Each group's files in two parts: those the request warms, read once
        // it answers, and the rest, read now.
        let read_part = |group: &Group, files: Vec<usize>| {
            let paths = files
                .iter()
                .map(|&file| group.paths[file].clone())
                .collect::<Vec<_>>();
            let (owner, repo, sha) = group.key.clone();
            async move {
                if paths.is_empty() {
                    return Ok(Vec::new());
                }
                resolve_files(
                    provider, &owner, &repo, &sha, &paths, listing, context, security, withholds,
                )
                .await
            }
        };
        let parts = self
            .groups
            .iter()
            .zip(&wanted)
            .zip(&warmed)
            .map(|((group, files), warm)| {
                let rest = files
                    .iter()
                    .copied()
                    .filter(|file| !warm.contains(file))
                    .collect::<Vec<_>>();
                (group, warm.clone(), rest)
            })
            .collect::<Vec<_>>();
        let warmed_reads = async {
            provider.warm_files_at_commits(&warm, context).await;
            futures_util::future::join_all(
                parts
                    .iter()
                    .map(|(group, warm, _)| read_part(group, warm.clone())),
            )
            .await
        };
        let direct_reads = futures_util::future::join_all(
            parts
                .iter()
                .map(|(group, _, rest)| read_part(group, rest.clone())),
        );
        let (warmed_results, direct_results) =
            futures_util::future::join(warmed_reads, direct_reads).await;
        let mut updates = Vec::new();
        for ((at, (_, warm, rest)), (from_warm, direct)) in parts
            .iter()
            .enumerate()
            .zip(warmed_results.into_iter().zip(direct_results))
        {
            let files = warm.iter().chain(rest).copied();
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
                    let hits = group.files[*file].clone().unwrap_or(FileHits::Unavailable);
                    (group.key.2.clone(), hits)
                }
                None => (String::new(), FileHits::Unavailable),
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
