//! Go files outside the server's build. gopls loads the packages of one
//! build configuration, so a file only another one compiles
//! (`_windows.go`, a `//go:build` line) is in none of them, and its uses are
//! in no answer. Once opened, it is analyzed in a build that holds it: each
//! spelling of the symbol there is kept when its definition chain reaches
//! the symbol's declaration ([`super::uses`]).
//!
//! Every constrained file the answer leaves out is asked, whichever build
//! the server took: in one it loaded, the spelling names something else, and
//! the server says so. Checking ends halfway to the call's deadline; the
//! files left unchecked are named, with a text search of them.
use super::uses::{Checker, Spellings};
use super::*;
use crate::lsp_search::importers;
use crate::lsp_search::scope::{Scope, canonical, canonical_uri};
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::response::paging::PartialReason;
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::BufRead;

/// The operating systems and architectures a Go file name's last parts
/// constrain it to (`go/build`'s `syslist`).
const SYSTEMS: [&str; 20] = [
    "aix",
    "android",
    "darwin",
    "dragonfly",
    "freebsd",
    "hurd",
    "illumos",
    "ios",
    "js",
    "linux",
    "nacl",
    "netbsd",
    "openbsd",
    "plan9",
    "solaris",
    "wasip1",
    "windows",
    "zos",
    "wasip2",
    "wasip3",
];
const ARCHITECTURES: [&str; 28] = [
    "386",
    "amd64",
    "amd64p32",
    "arm",
    "armbe",
    "arm64",
    "arm64be",
    "loong64",
    "mips",
    "mipsle",
    "mips64",
    "mips64le",
    "mips64p32",
    "mips64p32le",
    "ppc",
    "ppc64",
    "ppc64le",
    "riscv",
    "riscv64",
    "s390",
    "s390x",
    "sparc",
    "sparc64",
    "wasm",
    "wasm32",
    "wasm64",
    "x86",
    "x86_64",
];

/// What the files outside the server's build hold.
#[derive(Debug, Default)]
pub(in super::super) struct BuildRecovery {
    /// Their uses of the symbol.
    pub(in super::super) snippets: Vec<LspCodeSnippet>,
    /// The files with a spelling that was not checked: the time ran out, or
    /// the server did not place it.
    unchecked: BTreeSet<String>,
    /// The scan for such files did not finish.
    unscanned: bool,
}

/// The uses of `symbol`, declared at `anchor`, in the Go files another build
/// than the server's compiles, less those of files `provider` (the server's
/// references) already lists. Only cancellation fails.
pub(in super::super) async fn recover_other_builds(
    client: &NativeLspClient,
    sources: &mut SourceCache<'_>,
    snippet_policy: &SnippetReadPolicy,
    cancel: &dyn CancellationCheck,
    search: AliasSearch<'_>,
) -> Result<BuildRecovery, LspFailure> {
    let AliasSearch {
        symbol,
        anchor,
        provider,
        scope,
        ..
    } = search;
    let mut recovery = BuildRecovery::default();
    let is_go = octocode_lsp::config::detect_language_id(anchor.path).is_some_and(|id| id == "go");
    let Some(symbol) = symbol.filter(|name| is_go && !name.trim().is_empty()) else {
        return Ok(recovery);
    };
    let until = octocode_runtime_base::execution::cancel::halfway(cancel);
    let Some(spelling) = scope
        .files_spelling(symbol, sources.policy(), cancel)
        .await?
    else {
        recovery.unscanned = true;
        return Ok(recovery);
    };
    let mut answered = provider
        .iter()
        .map(|snippet| canonical_uri(&snippet.uri))
        .collect::<HashSet<_>>();
    let declared_in = canonical(anchor.path);
    let package = std::path::Path::new(&declared_in)
        .parent()
        .map(std::path::Path::to_path_buf);
    answered.insert(declared_in);
    let project = scope.project_root_of(anchor.path).ok();
    let exported = symbol.starts_with(char::is_uppercase);
    let candidates = crate::lsp_search::blocking_cancellable(cancel, move |stopped| {
        let mut held = Vec::new();
        for file in spelling.iter().filter(|file| !answered.contains(*file)) {
            if stopped() {
                break;
            }
            let path = std::path::Path::new(file);
            let in_package = path.parent() == package.as_deref();
            // Another package cannot name what its package does not export.
            if (in_package || exported) && constrained(path) {
                held.push((!in_package, file.clone()));
            }
        }
        // The declaration's own package first.
        held.sort();
        held
    })
    .await?
    .unwrap_or_default();
    // A file of a module the server did not load is asked through that one's.
    let candidates = candidates
        .into_iter()
        .map(|(_, file)| file)
        .filter(|file| scope.project_root_of(file).ok() == project)
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Ok(recovery);
    }
    let declared = importers::identities(
        client,
        sources,
        snippet_policy,
        cancel,
        anchor.path,
        anchor.line,
        anchor.character,
    )
    .await?
    .unwrap_or_default();
    let checker = Checker {
        client,
        snippet_policy,
        cancel,
        declared: &declared,
        until,
    };
    for file in candidates {
        let checked = if declared.is_empty() || checker.spent() {
            None
        } else {
            checker
                .uses(sources, (&file, symbol), Spellings::Declared)
                .await?
        };
        match checked {
            Some(checked) => {
                if checked.unplaced {
                    recovery.unchecked.insert(file);
                }
                recovery.snippets.extend(checked.uses);
            }
            None => {
                recovery.unchecked.insert(file);
            }
        }
    }
    Ok(recovery)
}

impl BuildRecovery {
    /// Mark `row` partial for the files left unchecked, which the related
    /// text search of `symbol` reads.
    pub(in super::super) fn disclose(
        &self,
        row: &mut Value,
        symbol: Option<&str>,
        scope: &Scope,
        paths: &PathPolicy,
    ) {
        let Some(symbol) = symbol.filter(|_| self.unscanned || !self.unchecked.is_empty()) else {
            return;
        };
        let files = self.unchecked.iter().cloned().collect::<Vec<_>>();
        let warning = if self.unscanned {
            format!(
                "Files that only another build compiles (build constraints) were not looked for: uses of `{symbol}` there may be missing."
            )
        } else {
            format!(
                "Files that only another build compiles (build constraints) spell `{symbol}` and were not all checked: {}.",
                crate::lsp_search::failure::quoted_paths(paths, &files).join(", ")
            )
        };
        super::uses::lead(
            row,
            PartialReason::CfgGatedFiles,
            warning,
            crate::lsp_search::failure::text_search_lead(
                symbol,
                &scope.root,
                &scope.include,
                (!files.is_empty()).then_some(files.as_slice()),
            ),
        );
    }
}

/// Whether some build leaves out the Go file at `path`: by its name
/// (`x_windows.go`, `x_linux_arm64_test.go`) or a constraint above its
/// package clause.
fn constrained(path: &std::path::Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or_default();
    let stem = stem.strip_suffix("_test").unwrap_or(stem);
    // A name's first part constrains nothing: `linux.go` is in every build.
    let named = stem
        .split_once('_')
        .and_then(|(_, rest)| rest.rsplit('_').next())
        .is_some_and(|part| SYSTEMS.contains(&part) || ARCHITECTURES.contains(&part));
    named
        || std::fs::File::open(path).is_ok_and(|file| {
            std::io::BufReader::new(file)
                .lines()
                .map_while(Result::ok)
                .take_while(|line| !line.starts_with("package "))
                .any(|line| {
                    let line = line.trim_start();
                    line.starts_with("//go:build ")
                        || line
                            .strip_prefix("//")
                            .is_some_and(|rest| rest.trim_start().starts_with("+build "))
                })
        })
}

#[cfg(test)]
mod tests;
