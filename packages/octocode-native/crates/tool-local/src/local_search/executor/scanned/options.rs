//! The engine walk a local search query asks for.
use crate::local_search::local_search_query::Multiline;
use crate::local_search::local_search_query::View;
use octocode_contract_types::CaseMode;
use octocode_contract_types::LocalSearchQuery;
use octocode_contract_types::RegexEngine;
use octocode_engine::types::{
    CaseRule, PatternSyntax, SearchOutput, SourceValues, TextSearchOptions,
};

use super::super::super::local_search_query;

#[cfg(not(test))]
fn held_limit() -> Option<usize> {
    None
}

#[cfg(test)]
thread_local! {
    static TEST_HELD: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn held_limit() -> Option<usize> {
    TEST_HELD.with(std::cell::Cell::get)
}

/// Searches planned on this thread hold at most `bytes` of evidence until
/// the guard drops (`None`: the process memory budget).
#[cfg(test)]
pub(crate) fn test_held_limit(bytes: Option<usize>) -> impl Drop {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_HELD.with(|held| held.set(None));
        }
    }
    TEST_HELD.with(|held| held.set(bytes));
    Reset
}

/// The engine walk the query asks for.
pub(crate) fn search_options(
    query: &LocalSearchQuery,
    root: &std::path::Path,
) -> TextSearchOptions {
    let view = local_search_query::view(query);
    let multiline = local_search_query::multiline(query);
    TextSearchOptions {
        path: root.to_string_lossy().into_owned(),
        pattern: local_search_query::pattern(query).to_owned(),
        terms: None,
        test_code: None,
        syntax: match local_search_query::regex_mode(query) {
            RegexEngine::Literal => PatternSyntax::Literal,
            RegexEngine::Rust => PatternSyntax::Regex,
            RegexEngine::Pcre2 => PatternSyntax::Pcre2,
        },
        case: match local_search_query::case_mode(query) {
            CaseMode::Smart => CaseRule::Smart,
            CaseMode::Sensitive => CaseRule::Sensitive,
            CaseMode::Insensitive => CaseRule::Insensitive,
        },
        whole_word: local_search_query::whole_word(query),
        invert_match: local_search_query::invert_match(query),
        multiline: Some(multiline != Multiline::Off),
        multiline_dotall: Some(multiline == Multiline::Dotall),
        output: match view {
            View::Files => SearchOutput::FilesWithMatch,
            View::FilesWithout => SearchOutput::FilesWithoutMatch,
            View::CountLines => SearchOutput::CountLines,
            View::CountMatches => SearchOutput::CountMatches,
            View::MatchOnly => SearchOutput::Spans,
            View::Content => SearchOutput::Lines,
        },
        context: local_search_query::context(query),
        lang_type: local_search_query::file_type(query).map(str::to_owned),
        include: Some(local_search_query::include(query).to_vec())
            .filter(|include| !include.is_empty()),
        // Credential-named files are withheld, and generated files skipped
        // (both counted), by the walk's path filter, not by globs here.
        exclude: Some(local_search_query::exclude(query).to_vec()),
        // The default-excluded directories are pruned by the walk's path
        // filter too (`WalkAdmission`), which keeps the ones git tracks.
        // Each flag lifts its own cause, as in every local walk; the dot
        // entries left out are recorded by the walk's path filter.
        ignore: octocode_engine::types::IgnorePolicy::new(
            local_search_query::include_ignored(query),
            local_search_query::include_hidden(query),
        ),
        // The call's own rules, set where the search is planned.
        global_ignore: octocode_engine::search::walk::GlobalIgnore::default(),
        max_depth: local_search_query::max_depth(query),
        // The engine owns the order.
        sort: local_search_query::sort(query),
        sort_reverse: local_search_query::reverse(query),
        // Every matched file is collected, in the engine sort order above:
        // pages are cut from the whole sorted list, so each one is reachable.
        // Use the engine default per-file byte ceiling (skips pathological
        // multi-GB files, surfaced as a fileTooLarge diagnostic).
        max_file_bytes: None,
        // What the scan holds is bounded by the process memory budget, the
        // engine default; past it the scan is refused, never cut.
        max_held_bytes: held_limit(),
        // A scan small enough to store for later pages keeps the digest of
        // each matched file from the read that searched it (see `manifest`).
        values: SourceValues::Deferred,
        inspect_deferred: Some(super::super::super::verify::scan_inspector(
            local_search_query::minify(query),
        )),
        // A content row of a line no byte page of a read is sure to hold
        // whole shows the text around each hit, as a read's match walk of
        // that line does; the line whole is that read's.
        row_window: (view == View::Content).then_some(octocode_engine::types::RowWindow {
            longer_than: octocode_tools_shared::source_view::pagination::MIN_BYTE_PAGE,
            margin: octocode_tools_shared::source_view::extraction::MATCH_MARGIN,
        }),
        // Each file is matched as a read of it serves it: bytes a read
        // withholds make no hit, count or listing, nor does a placeholder
        // it writes in their place (see `judge`).
        judge: Some(judge(octocode_runtime_base::security::SourceLimits::REAL)),
        count_masked: true,
        walk_snapshot: None,
        index_store: None,
    }
}

/// Fail-closed pre-NUL prefix judgment for a `> whole_source_bytes` file that
/// contains a NUL byte at `nul_offset`. Returns `Ok(None)` when the prefix
/// before the first NUL is clean (so `FileSearcher` can stream raw with
/// `BinaryDetection::quit(0)`, preserving deferred hits and full-file digest
/// binding), `Ok(Some(served))` with trailing NUL when secrets in the prefix
/// were redacted, and `Err` when the text prefix exceeds `limit`.
fn judge_large_binary_prefix(
    path: &std::path::Path,
    file: &std::fs::File,
    nul_offset: u64,
    limit: u64,
    security: &octocode_runtime_base::security::ContentSecurity,
    halted: &(dyn Fn() -> bool + Sync),
) -> std::io::Result<Option<octocode_engine::types::ServedText>> {
    use std::io::{Read, Seek, SeekFrom};
    if nul_offset == 0 {
        return Ok(None);
    }
    if nul_offset > limit {
        return Err(std::io::Error::other(
            "large binary file with text prefix exceeding whole-source redaction limit was skipped to fail closed",
        ));
    }
    let prefix_len = usize::try_from(nul_offset).unwrap_or(usize::MAX);
    let mut handle = file;
    handle.seek(SeekFrom::Start(0))?;
    let mut prefix = Vec::with_capacity(prefix_len.saturating_add(1));
    let mut chunk = vec![0u8; 64 * 1024].into_boxed_slice();
    while prefix.len() < prefix_len {
        if halted() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "the search was stopped",
            ));
        }
        let want = chunk.len().min(prefix_len - prefix.len());
        let read = handle.read(&mut chunk[..want])?;
        if read == 0 {
            break;
        }
        prefix.extend_from_slice(&chunk[..read]);
    }
    // Check UTF-16 BOM on the prefix before declaring clean: a UTF-16 file
    // contains NUL bytes at offset 0/1/2/3 and must fail closed past `limit`.
    if octocode_engine::text::has_utf16_bom(&prefix) {
        return Err(std::io::Error::other(
            "large UTF-16 file exceeds whole-source redaction limit; skipped to fail closed",
        ));
    }
    let Some(mut served) = judged_whole(path, &prefix, security) else {
        return Ok(None);
    };
    // Re-attach the terminating NUL so FileSearcher preserves `binaryQuit`
    // semantics without ever reading unredacted bytes past the prefix.
    served.text.push(0);
    Ok(Some(served))
}

/// The judge of every file a local search reads, at the sizes a read of it
/// is judged at (`limits`): a file judged whole is
/// searched as the text its pass serves
/// ([`octocode_runtime_base::security::searched_text`]); a file past the whole-source size
/// a read judges whole is searched with each line its streamed read serves
/// differently replaced by that line ([`crate::large_source::judge_for_search`]).
/// Either way the judge names the bytes the pass wrote, which no match takes
/// ([`octocode_engine::types::ServedText`]).
/// A file whose own bytes prove that text holds no match is not judged
/// ([`octocode_runtime_base::security::meets_written`]).
pub(crate) fn judge(
    limits: octocode_runtime_base::security::SourceLimits,
) -> octocode_engine::types::SourceJudge {
    struct Stopped<'a>(&'a (dyn Fn() -> bool + Sync));
    impl octocode_runtime_base::execution::cancel::CancellationCheck for Stopped<'_> {
        fn check(&self) -> Result<(), String> {
            if (self.0)() {
                Err(String::from("the search was stopped"))
            } else {
                Ok(())
            }
        }
    }

    let serve = std::sync::Arc::new(
        move |path: &std::path::Path, file: &std::fs::File, halted: &(dyn Fn() -> bool + Sync)| {
            use std::io::{Read, Seek, SeekFrom};
            #[cfg(test)]
            JUDGED_PATHS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(path.to_path_buf());
            let security = octocode_runtime_base::security::ContentSecurity::with_limits(limits);
            let limit = security.limits().whole_source_bytes();
            let meta = file.metadata()?;
            let mut handle = file;
            if meta.len() > limit {
                let cancel = Stopped(halted);
                match crate::large_source::judge_for_search(path, file, &meta, &security, &cancel)
                    .map_err(|message| {
                    let kind = if halted() {
                        std::io::ErrorKind::Interrupted
                    } else {
                        std::io::ErrorKind::Other
                    };
                    std::io::Error::new(kind, message)
                })? {
                    crate::large_source::LargeSearchJudge::Clean => return Ok(None),
                    crate::large_source::LargeSearchJudge::Utf16Refused(reason) => {
                        return Err(std::io::Error::other(reason));
                    }
                    crate::large_source::LargeSearchJudge::BinaryAt(nul_offset) => {
                        return judge_large_binary_prefix(
                            path, file, nul_offset, limit, &security, halted,
                        );
                    }
                    crate::large_source::LargeSearchJudge::Changed { changed, .. } => {
                        handle.seek(SeekFrom::Start(0))?;
                        let mut text = Vec::new();
                        let mut patched = crate::large_source::Patched::new(
                            std::io::BufReader::new(handle),
                            &changed,
                        );
                        patched.read_to_end(&mut text)?;
                        let written = patched.written().to_vec();
                        return Ok(Some(octocode_engine::types::ServedText { text, written }));
                    }
                    crate::large_source::LargeSearchJudge::ChangedUtf16 {
                        changed,
                        little_endian,
                        ..
                    } => {
                        handle.seek(SeekFrom::Start(2))?;
                        let mut text = Vec::new();
                        let decoded = crate::large_source::Utf16ToUtf8::new(handle, little_endian);
                        let mut patched = crate::large_source::Patched::new(
                            std::io::BufReader::new(decoded),
                            &changed,
                        );
                        patched.read_to_end(&mut text)?;
                        let written = patched.written().to_vec();
                        return Ok(Some(octocode_engine::types::ServedText { text, written }));
                    }
                }
            }
            let stopped = || {
                if halted() {
                    Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "the search was stopped",
                    ))
                } else {
                    Ok(())
                }
            };
            octocode_engine::memory::Region::with_thread_read(
                handle,
                usize::try_from(meta.len()).unwrap_or(usize::MAX),
                &stopped,
                |slice, _| Ok(judged_whole(path, slice, &security)),
            )
        },
    );

    // Streaming judge for `> whole_source_bytes` files: feeds `OwnedPatched`
    // directly into `Searcher::search_reader` without buffering the whole file.
    let streamed: std::sync::Arc<octocode_engine::types::StreamedPatchedJudge> =
        std::sync::Arc::new(
            move |path: &std::path::Path,
                  file: &std::fs::File,
                  halted: &(dyn Fn() -> bool + Sync)| {
                use std::io::{Seek, SeekFrom};
                let security =
                    octocode_runtime_base::security::ContentSecurity::with_limits(limits);
                let limit = security.limits().whole_source_bytes();
                let meta = file.metadata()?;
                if meta.len() <= limit {
                    #[cfg(test)]
                    JUDGED_PATHS
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(path.to_path_buf());
                    let stopped = || {
                        if halted() {
                            Err(std::io::Error::new(
                                std::io::ErrorKind::Interrupted,
                                "the search was stopped",
                            ))
                        } else {
                            Ok(())
                        }
                    };
                    return octocode_engine::memory::Region::with_thread_read(
                        file,
                        usize::try_from(meta.len()).unwrap_or(usize::MAX),
                        &stopped,
                        |slice, _| {
                            Ok(match judged_whole(path, slice, &security) {
                                Some(served) => {
                                    octocode_engine::types::StreamedJudgeOutcome::Whole(served)
                                }
                                None => octocode_engine::types::StreamedJudgeOutcome::Clean,
                            })
                        },
                    );
                }
                #[cfg(test)]
                JUDGED_PATHS
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(path.to_path_buf());
                let cancel = Stopped(halted);
                match crate::large_source::judge_for_search(path, file, &meta, &security, &cancel)
                    .map_err(|message| {
                    let kind = if halted() {
                        std::io::ErrorKind::Interrupted
                    } else {
                        std::io::ErrorKind::Other
                    };
                    std::io::Error::new(kind, message)
                })? {
                    crate::large_source::LargeSearchJudge::Clean => {
                        Ok(octocode_engine::types::StreamedJudgeOutcome::Clean)
                    }
                    crate::large_source::LargeSearchJudge::Utf16Refused(reason) => {
                        Err(std::io::Error::other(reason))
                    }
                    crate::large_source::LargeSearchJudge::BinaryAt(nul_offset) => {
                        match judge_large_binary_prefix(
                            path, file, nul_offset, limit, &security, halted,
                        )? {
                            Some(served) => {
                                Ok(octocode_engine::types::StreamedJudgeOutcome::Whole(served))
                            }
                            None => Ok(octocode_engine::types::StreamedJudgeOutcome::Clean),
                        }
                    }
                    crate::large_source::LargeSearchJudge::Changed {
                        changed,
                        masked_spans,
                    } => {
                        let mut cloned = file.try_clone()?;
                        cloned.seek(SeekFrom::Start(0))?;
                        let written = octocode_engine::types::StreamedWritten::new(masked_spans);
                        let reader = crate::large_source::OwnedPatched::new(
                            std::io::BufReader::new(cloned),
                            changed,
                            written.clone(),
                        );
                        Ok(octocode_engine::types::StreamedJudgeOutcome::Streamed {
                            reader: Box::new(reader),
                            written,
                        })
                    }
                    crate::large_source::LargeSearchJudge::ChangedUtf16 {
                        changed,
                        masked_spans,
                        little_endian,
                    } => {
                        let mut cloned = file.try_clone()?;
                        cloned.seek(SeekFrom::Start(2))?;
                        let written = octocode_engine::types::StreamedWritten::new(masked_spans);
                        let decoded = crate::large_source::Utf16ToUtf8::new(cloned, little_endian);
                        let reader = crate::large_source::OwnedPatched::new(
                            std::io::BufReader::new(decoded),
                            changed,
                            written.clone(),
                        );
                        Ok(octocode_engine::types::StreamedJudgeOutcome::Streamed {
                            reader: Box::new(reader),
                            written,
                        })
                    }
                }
            },
        );

    // Bytes held whole, the start of a file that grew while it was searched,
    // are judged as a whole read of a file of those bytes is.
    let held = octocode_engine::types::JudgeHeld {
        limit: limits.whole_source_bytes(),
        serve: std::sync::Arc::new(move |path: &std::path::Path, bytes: &[u8]| {
            let security = octocode_runtime_base::security::ContentSecurity::with_limits(limits);
            judged_whole(path, bytes, &security)
        }),
        stamped: Some(std::sync::Arc::new(
            move |path: &std::path::Path,
                  settled: Option<octocode_engine::stamp::SourceStamp>,
                  read: &octocode_engine::digest::LazyDigest<'_>| {
                #[cfg(test)]
                JUDGED_PATHS
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(path.to_path_buf());
                let security =
                    octocode_runtime_base::security::ContentSecurity::with_limits(limits);
                judged_whole_stamped(path, settled, read, &security)
            },
        )),
        #[cfg(test)]
        note_judged: Some(std::sync::Arc::new(|path: &std::path::Path| {
            JUDGED_PATHS
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(path.to_path_buf());
        })),
        #[cfg(not(test))]
        note_judged: None,
    };
    octocode_engine::types::SourceJudge {
        serve,
        writes: std::sync::Arc::new(octocode_runtime_base::security::meets_written),
        held: Some(held),
        streamed: Some(streamed),
    }
}

/// The text a whole read of `path`, holding `bytes`, serves when its pass
/// replaced some of them: judged by the pass kept of this text, which a
/// row's whole-source check of the same file takes again rather than
/// scanning twice.
fn judged_whole(
    path: &std::path::Path,
    bytes: &[u8],
    security: &octocode_runtime_base::security::ContentSecurity,
) -> Option<octocode_engine::types::ServedText> {
    judged_whole_stamped(
        path,
        None,
        &octocode_engine::digest::LazyDigest::new(bytes),
        security,
    )
}

fn judged_whole_stamped(
    path: &std::path::Path,
    settled: Option<octocode_engine::stamp::SourceStamp>,
    read: &octocode_engine::digest::LazyDigest<'_>,
    security: &octocode_runtime_base::security::ContentSecurity,
) -> Option<octocode_engine::types::ServedText> {
    octocode_runtime_base::security::searched_text(read.bytes(), |text| {
        octocode_tools_shared::judged_rows::redacted_text_stamped(
            text,
            path,
            settled,
            security,
            Some(read),
        )
    })
}

#[cfg(test)]
mod judge_held_tests;

/// Every path a local search's judge judged in this process, in order.
#[cfg(test)]
pub(crate) static JUDGED_PATHS: std::sync::Mutex<Vec<std::path::PathBuf>> =
    std::sync::Mutex::new(Vec::new());
