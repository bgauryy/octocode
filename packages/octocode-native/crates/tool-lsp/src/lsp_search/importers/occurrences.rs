//! Opening candidate files and verifying each occurrence's identity with
//! the server, concurrently and in order.
use super::output::through_output;
use super::*;
use crate::lsp_search::build_output::BuildOutput;
use crate::lsp_search::source::Source;
use octocode_engine::graph::GraphPosition;
use octocode_lsp::types::LspRange;

/// One occurrence of the name in a candidate: zero-based line and UTF-16
/// character, whether it is a call, the file's own binding it names (the
/// oxc parse's id, see `ReferenceSite::binding`), and whether it lies in
/// code rather than a comment or a string literal (`None`: the grammar
/// cannot tell, see [`code_spots`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Spot {
    pub(super) line: u32,
    pub(super) character: u32,
    pub(super) is_call: bool,
    pub(super) binding: Option<u32>,
    pub(super) in_code: Option<bool>,
}

/// The code ranges of each of `names` in `content` (`file` picks the
/// grammar): where a spelling is code, not a comment or a string literal
/// (`"admit"` in `.expect("admit")`). `None` when the grammar cannot read
/// the file.
fn code_spots(file: &str, content: &str, names: &[String]) -> Option<Vec<LspRange>> {
    let mut ranges = Vec::new();
    for name in names {
        let found = octocode_lsp::resolver::code_occurrences(file, content, name)?;
        ranges.extend_from_slice(found.ranges());
    }
    ranges.sort_unstable_by_key(|range| (range.start.line, range.start.character));
    Some(ranges)
}

/// Sites arrive in source order. Discard expired ranges once, including
/// nested ranges, and check the earliest remaining start.
fn within(ranges: &mut &[LspRange], line: u32, character: u32) -> bool {
    let at = (line, character);
    while let Some((range, rest)) = ranges.split_first() {
        if at < (range.end.line, range.end.character) {
            return (range.start.line, range.start.character) <= at;
        }
        *ranges = rest;
    }
    false
}

/// A synchronized candidate and its occurrences.
pub(super) type OpenedFile = (String, Vec<Spot>);

/// What [`open_candidates`] made of a window's candidates.
#[derive(Default)]
pub(super) struct Opened {
    /// Each synchronized candidate and its occurrences.
    pub(super) files: Vec<OpenedFile>,
    /// Candidates that could not be read or opened in the server.
    pub(super) failed: Vec<String>,
    /// Candidates larger than any source a language server is sent (a
    /// vendored bundle): never opened, so never verified, and no failure.
    pub(super) too_large: Vec<String>,
}

struct LoadedCandidate {
    file: String,
    source: Arc<Source>,
    names: Vec<String>,
}

struct PreparedCandidate {
    file: String,
    source: Arc<Source>,
    spots: Vec<Spot>,
}

/// Open every candidate that mentions one of its names (`names_in`: the
/// symbol, and an alias a relay exports it under); wait once, on the last one
/// opened, for the project load the opens trigger, so identity checks do
/// not race it. The anchor document is synchronized first: the client
/// keeps a bounded set of open documents, and a request that verifies
/// several windows must not evict the anchor whose program the checks use.
pub(super) async fn open_candidates(
    client: &NativeLspClient,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    anchor: &str,
    files: &[String],
    names_in: &dyn Fn(&str) -> Vec<String>,
) -> Result<Opened, LspFailure> {
    if let Some(source) = sources.get(anchor).await {
        client
            .open_document_stamped(anchor.to_owned(), &source.content, source.stamp)
            .await
            .map_err(|error| LspFailure::from_engine(&error))?;
    }
    let mut opened = Opened::default();
    sources.read_all(files.iter().map(String::as_str)).await;
    let mut loaded = Vec::with_capacity(files.len());
    for file in files {
        cancel.check().map_err(LspFailure::cancelled)?;
        let Some(source) = sources.get(file).await else {
            if sources.is_too_large(file) {
                opened.too_large.push(file.clone());
            } else {
                opened.failed.push(file.clone());
            }
            continue;
        };
        loaded.push(LoadedCandidate {
            file: file.clone(),
            source,
            names: names_in(file),
        });
    }
    let mut eligible = prepare_candidates(cancel, loaded).await?;
    let Some(last) = eligible.pop() else {
        return Ok(opened);
    };
    if !eligible.is_empty() {
        let pipelined: Vec<(String, Vec<Spot>, bool)> = stream::iter(eligible)
            .map(|candidate| async move {
                cancel.check().map_err(LspFailure::cancelled)?;
                let synced = client
                    .open_document_stamped(
                        candidate.file.clone(),
                        &candidate.source.content,
                        candidate.source.stamp,
                    )
                    .await
                    .is_ok();
                Ok::<_, LspFailure>((candidate.file, candidate.spots, synced))
            })
            .buffered(CONCURRENT_FILE_VERIFICATIONS)
            .try_collect()
            .await?;
        for (file, spots, synced) in pipelined {
            if synced {
                opened.files.push((file, spots));
            } else {
                opened.failed.push(file);
            }
        }
    }
    cancel.check().map_err(LspFailure::cancelled)?;
    let last_synced = client
        .open_document_and_wait_stamped(
            last.file.clone(),
            &last.source.content,
            last.source.stamp,
            Some(LAST_OPEN_SETTLE_MS),
            Some(LAST_OPEN_READY_TIMEOUT_MS),
        )
        .await
        .is_ok();
    if last_synced {
        opened.files.push((last.file, last.spots));
    } else {
        opened.failed.push(last.file);
    }
    Ok(opened)
}

async fn prepare_candidates(
    cancel: &dyn CancellationCheck,
    loaded: Vec<LoadedCandidate>,
) -> Result<Vec<PreparedCandidate>, LspFailure> {
    if loaded.is_empty() {
        return Ok(Vec::new());
    }
    let prepared = crate::lsp_search::blocking_cancellable(cancel, move |stopped| {
        prepare_candidates_sync(loaded, &stopped)
    })
    .await?
    .unwrap_or_default();
    cancel.check().map_err(LspFailure::cancelled)?;
    Ok(prepared)
}

fn prepare_candidates_sync(
    loaded: Vec<LoadedCandidate>,
    stopped: &(impl Fn() -> bool + Sync),
) -> Vec<PreparedCandidate> {
    if loaded.len() <= 1 {
        return loaded
            .into_iter()
            .filter_map(|candidate| {
                if stopped() {
                    return None;
                }
                let spots = compute_file_spots(
                    &candidate.file,
                    &candidate.source.content,
                    &candidate.names,
                );
                (!spots.is_empty()).then_some(PreparedCandidate {
                    file: candidate.file,
                    source: candidate.source,
                    spots,
                })
            })
            .collect();
    }
    let worker_count = octocode_tools_shared::workers::workers(loaded.len(), None);
    let slots = octocode_tools_shared::workers::each_parallel(
        &loaded,
        worker_count,
        |candidate: &LoadedCandidate| {
            if stopped() {
                return None;
            }
            let spots =
                compute_file_spots(&candidate.file, &candidate.source.content, &candidate.names);
            (!spots.is_empty()).then(|| PreparedCandidate {
                file: candidate.file.clone(),
                source: Arc::clone(&candidate.source),
                spots,
            })
        },
    );
    slots.into_iter().flatten().collect()
}

/// Settle each occurrence's is-call by TypeScript's call-site rule, from one
/// oxc parse of the file: an implementing method's own `name(` is no call, and
/// `name<T>(…)`, `` name`…` ``, `@name`, `<Name />` and `x.name` are. An
/// occurrence the parse leaves undecided (a comment), or a file oxc cannot
/// parse, keeps the text rule. The same parse names the binding of each
/// occurrence.
fn compute_file_spots(file: &str, content: &str, names: &[String]) -> Vec<Spot> {
    let mut found = names
        .iter()
        .flat_map(|name| occurrences(content, name))
        .collect::<Vec<_>>();
    found.sort_unstable();
    found.dedup();
    if found.is_empty() {
        return Vec::new();
    }
    let code = code_spots(file, content, names);
    let mut remaining = code.as_deref();
    let mut spots = found
        .into_iter()
        .map(|(line, character, is_call)| Spot {
            line,
            character,
            is_call,
            binding: None,
            in_code: remaining
                .as_mut()
                .map(|ranges| within(ranges, line, character)),
        })
        .collect::<Vec<_>>();
    let starts: Vec<GraphPosition> = spots
        .iter()
        .map(|spot| GraphPosition {
            line: spot.line,
            character: spot.character,
        })
        .collect();
    if let Some(sites) = octocode_syntax::signatures::reference_sites(content, file, &starts) {
        for (spot, site) in spots.iter_mut().zip(sites) {
            if let Some(is_call) = site.is_call {
                spot.is_call = is_call;
            }
            spot.binding = site.binding;
        }
    }
    spots
}

/// A zero-based site: canonical file, line, UTF-16 character.
pub(in super::super) type Site = (String, u32, u32);

/// What [`verify_occurrences`] proved of one window's opened candidates.
#[derive(Default)]
pub(super) struct Verified {
    /// Occurrences that bind the anchor's declaration.
    pub(super) anchors: Vec<Anchor>,
    /// Files whose every occurrence binds another declaration.
    pub(super) rejected: Vec<String>,
    /// Files without an anchor where an identity check failed, an
    /// occurrence's chain stopped on an import the server did not follow,
    /// or a site bound the anchor and another declaration at once.
    /// Undecided is not proof of another declaration, so such a file is
    /// never rejected.
    pub(super) unverified: Vec<String>,
    /// Occurrences that bind another declaration ([`Binding::Other`]): no
    /// answer lists them as references.
    pub(super) elsewhere: HashSet<Site>,
    /// Files without an anchor whose sites bind the anchor package's build
    /// output where no source declaration mirrors it ([`through_output`]).
    pub(super) package: Vec<String>,
}

/// Classify each occurrence by what its definition chain reaches (see
/// [`binding`](fn@binding)).
pub(super) async fn verify_occurrences(
    client: &NativeLspClient,
    sources: &mut SourceCache<'_>,
    snippet_policy: &SnippetReadPolicy,
    cancel: &dyn CancellationCheck,
    opened: Vec<OpenedFile>,
    (declaration, output): (&HashSet<String>, Option<&BuildOutput>),
    empty_is_unknown: bool,
) -> Result<Verified, LspFailure> {
    let policy = sources.policy();
    let missing = proven_missing(policy);
    // A server that pipelines requests (tsgo) gets several files at once,
    // each with its own source cache (a cache needs `&mut`); the answers
    // keep candidate order. tsserver works through requests one at a time,
    // so there each file waits its turn on the shared cache instead of
    // queueing behind the others against its request timeout.
    let verdicts = if client.serves_requests_concurrently() {
        ordered_concurrently(opened, CONCURRENT_FILE_VERIFICATIONS, |file| async {
            let mut own = SourceCache::new(policy);
            own.share_reads_with(snippet_policy);
            verify_file(
                client,
                &mut own,
                snippet_policy,
                cancel,
                file,
                (declaration, output),
                &missing,
                empty_is_unknown,
            )
            .await
        })
        .await?
    } else {
        let mut verdicts = Vec::with_capacity(opened.len());
        for file in opened {
            verdicts.push(
                verify_file(
                    client,
                    sources,
                    snippet_policy,
                    cancel,
                    file,
                    (declaration, output),
                    &missing,
                    empty_is_unknown,
                )
                .await?,
            );
        }
        verdicts
    };
    let mut verified = Verified::default();
    for verdict in verdicts {
        verified.elsewhere.extend(
            verdict
                .elsewhere
                .into_iter()
                .map(|(line, character)| (verdict.file.clone(), line, character)),
        );
        if !verdict.anchors.is_empty() {
            verified.anchors.extend(verdict.anchors);
        } else if verdict.output {
            verified.package.push(verdict.file);
        } else if verdict.unresolved {
            verified.unverified.push(verdict.file);
        } else {
            verified.rejected.push(verdict.file);
        }
    }
    Ok(verified)
}

/// Run `task` over `items` with at most `limit` in flight; results keep
/// the order of `items`, and the first failure drops the unfinished tasks.
pub(in super::super) async fn ordered_concurrently<I, T, Fut>(
    items: Vec<I>,
    limit: usize,
    task: impl FnMut(I) -> Fut,
) -> Result<Vec<T>, LspFailure>
where
    Fut: std::future::Future<Output = Result<T, LspFailure>>,
{
    stream::iter(items)
        .map(task)
        .buffered(limit)
        .try_collect()
        .await
}

/// Candidate files verified at once on a server that pipelines requests.
pub(in super::super) const CONCURRENT_FILE_VERIFICATIONS: usize = 8;

/// What the definition chains of one candidate's occurrences proved.
pub(super) struct FileVerdict {
    pub(super) file: String,
    pub(super) anchors: Vec<Anchor>,
    /// A site was undecided ([`Binding::Undecided`]), so without an anchor
    /// the file stays unverified rather than rejected.
    pub(super) unresolved: bool,
    /// A site bound the anchor package's build output that no source
    /// declaration mirrors: without an anchor the file is a package
    /// importer, neither rejected nor verified.
    pub(super) output: bool,
    /// Zero-based `(line, character)` of sites that bind another declaration.
    pub(super) elsewhere: Vec<(u32, u32)>,
}

pub(super) async fn verify_file(
    client: &NativeLspClient,
    sources: &mut SourceCache<'_>,
    snippet_policy: &SnippetReadPolicy,
    cancel: &dyn CancellationCheck,
    (file, spots): OpenedFile,
    (declaration, build): (&HashSet<String>, Option<&BuildOutput>),
    missing: &(impl Fn(&Path) -> bool + Sync),
    empty_is_unknown: bool,
) -> Result<FileVerdict, LspFailure> {
    let source = sources.get(&file).await;
    let content = source.as_ref().map_or("", |source| source.content.as_str());
    let mut anchors = Vec::new();
    let mut unresolved = false;
    let mut output = false;
    let mut elsewhere = Vec::new();
    // One verified anchor answers for the whole file's program; keep
    // checking only until a verified call site is found as well.
    let mut verified_any = false;
    // What each of the file's bindings was proven to name: every other
    // site of a binding names the same declaration, so it is decided
    // without a request. An undecided binding is asked again at its next
    // site.
    let mut settled = HashMap::<u32, Binding>::new();
    for spot in spots {
        let Spot {
            line: spot_line,
            character: spot_character,
            is_call,
            binding: named,
            in_code,
        } = spot;
        if verified_any && !is_call {
            continue;
        }
        cancel.check().map_err(LspFailure::cancelled)?;
        let known = named.and_then(|id| settled.get(&id).copied());
        let verdict = match known {
            Some(verdict) => verdict,
            None => {
                let resolved = identities(
                    client,
                    sources,
                    snippet_policy,
                    cancel,
                    &file,
                    spot_line,
                    spot_character,
                )
                .await?;
                let Some(resolved) = resolved else {
                    unresolved = true;
                    continue;
                };
                // A package imported by name binds its build output: the
                // anchor's source stands for the declaration compiled from it.
                let translated = through_output(resolved, build, declaration, sources).await;
                let resolved = translated.resolved;
                if translated.unmapped && resolved.is_empty() {
                    output = true;
                    continue;
                }
                // A server with no project behind a file answers nothing: that
                // is no other declaration. A comment or a string literal says
                // nothing either way.
                if empty_is_unknown && resolved.is_empty() {
                    let code = in_code.unwrap_or_else(|| {
                        let start = spot_line as usize;
                        let line = source.as_ref().map_or("", |source| {
                            source
                                .lines(start, start + 1)
                                .trim_end_matches(['\r', '\n'])
                        });
                        octocode_syntax::signatures::is_comment_line(&file, line) != Some(true)
                    });
                    if code {
                        unresolved = true;
                    }
                    continue;
                }
                let verdict = binding(&resolved, &file, declaration, content, missing);
                if let Some(id) = named
                    && verdict != Binding::Undecided
                {
                    settled.insert(id, verdict);
                }
                verdict
            }
        };
        match verdict {
            Binding::Anchor => {
                anchors.push(Anchor {
                    path: file.clone(),
                    line: spot_line,
                    character: spot_character,
                    is_call,
                });
                if is_call {
                    break;
                }
                verified_any = true;
            }
            Binding::Other => elsewhere.push((spot_line, spot_character)),
            Binding::Undecided => unresolved = true,
        }
    }
    Ok(FileVerdict {
        file,
        anchors,
        unresolved,
        output,
        elsewhere,
    })
}

#[cfg(test)]
mod tests;
