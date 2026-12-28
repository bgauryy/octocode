//! The `extensions` a `match` or `symbols` query keeps files by: the filter a
//! structureSearch `files` listing runs, so the field means the same on every
//! operation. A file is read when it passes this one and every other the query
//! sends (`include`, `exclude`, `testCode`, `parser`); a file it leaves out is
//! no file of the scope, so nothing counts or discloses it.

use octocode_engine::search::fs_query::{has_extension, normalize_extensions};
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::{Continuation, add_hints, fresh_query_row};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

/// The diagnostic code of files whose names select no grammar.
pub(super) const UNSUPPORTED_LANGUAGE: &str = "structural.language.unsupported";

pub(super) const UNREAD_RECOVERY: &str =
    "Search the text or map file names to a grammar with parserGlobs.";

/// A query's `extensions`, as a listing normalizes them; none keeps every file.
#[derive(Clone, Debug, Default)]
pub(super) struct ExtensionFilter(Vec<String>);

impl ExtensionFilter {
    pub(super) fn of<T: ToString>(extensions: &[T]) -> Self {
        Self(normalize_extensions(
            extensions.iter().map(ToString::to_string).collect(),
        ))
    }

    /// The extensions a file passes by, as a snapshot binds them.
    pub(super) fn names(&self) -> &[String] {
        &self.0
    }

    pub(super) fn is_set(&self) -> bool {
        !self.0.is_empty()
    }

    /// Whether the file at `path` passes.
    pub(super) fn keeps(&self, path: &Path) -> bool {
        !self.is_set()
            || path
                .file_name()
                .is_some_and(|name| has_extension(&name.to_string_lossy(), &self.0))
    }

    /// Whether a walk takes the entry at `path`: a file that passes, or any
    /// directory (a link to one is the walk's to disclose).
    pub(super) fn admits(&self, path: &Path, file_type: Option<std::fs::FileType>) -> bool {
        self.keeps(path)
            || match file_type {
                Some(kind) if kind.is_dir() => true,
                Some(kind) if kind.is_file() => false,
                _ => path.is_dir(),
            }
    }

    /// Whether files named `*.extension` pass.
    pub(super) fn keeps_extension(&self, extension: &str) -> bool {
        !self.is_set() || self.0.iter().any(|kept| kept == extension)
    }

    /// The extensions of the filter no file of the scan is read by: those
    /// `reads` refuses and none of the `read` files has (`parserGlobs` can
    /// map a name no grammar claims).
    pub(super) fn unread<'a>(
        &self,
        reads: impl Fn(&str) -> bool,
        read: impl Iterator<Item = &'a Path> + Clone,
    ) -> BTreeSet<String> {
        self.0
            .iter()
            .filter(|extension| {
                !reads(extension)
                    && !read
                        .clone()
                        .any(|path| Self(vec![(*extension).clone()]).keeps(path))
            })
            .cloned()
            .collect()
    }

    /// Whether `unread` is every extension of the filter: no file could be
    /// read, and the diagnostic that names them is the whole answer.
    pub(super) fn all_in(&self, unread: &BTreeSet<String>) -> bool {
        self.is_set() && self.0.iter().all(|extension| unread.contains(extension))
    }

    /// Say on the empty page `out` that nothing was searched, since no file of
    /// `query`'s scope passes, and lead to the scope without the filter, as an
    /// empty listing does: no match there is no fact about the rule.
    pub(super) fn explain_miss(
        &self,
        out: &mut Value,
        query: &Value,
        (withheld, one_file): (usize, bool),
    ) {
        let listed = self.0.join(", ");
        if withheld > 0 {
            let files = octocode_engine::text::counted(withheld as u64, "file", "files");
            add_hints(
                out,
                [format!(
                    "Nothing searched: every file extensions ({listed}) keeps is withheld by the security path policy ({files}; credential-named files and sensitive directories), and no query field lifts that."
                )],
            );
            return;
        }
        let globs = ["include", "exclude"]
            .iter()
            .any(|field| query.get(field).is_some_and(|value| !value.is_null()));
        let cause = if one_file {
            format!("the file at path does not pass extensions ({listed})")
        } else if globs {
            format!("no file passes extensions ({listed}) with include/exclude")
        } else {
            format!("no file passes extensions ({listed})")
        };
        add_hints(
            out,
            [format!(
                "Nothing searched: {cause}; the related[] structureSearch request drops extensions."
            )],
        );
        let mut broader = fresh_query_row(ToolId::StructureSearch, query);
        if let Some(fields) = broader.as_object_mut() {
            fields.shift_remove("extensions");
        }
        out["calls"]["broadenSearch"] =
            Continuation::related_input(ToolId::StructureSearch, json!({"queries": [broader]}))
                .build();
    }

    /// The page of `query`, whose `path` is one file that does not pass: it
    /// is not read, as a listing of it is empty.
    pub(super) fn excluded_file(&self, query: &Value) -> Value {
        let mut out = json!({"files": [], "filesScanned": 0, "status": "empty"});
        self.explain_miss(&mut out, query, (0, true));
        out
    }
}

/// The diagnostic `code` that names the `extensions` a scan read no file by,
/// between the words of its message, with what does read such files.
pub(super) fn unread_diagnostic(
    code: &str,
    (before, after): (&str, &str),
    extensions: &BTreeSet<String>,
    recovery: &str,
) -> Option<Value> {
    let listed = extensions
        .iter()
        .map(|extension| format!(".{extension}"))
        .collect::<Vec<_>>()
        .join(", ");
    (!extensions.is_empty()).then(|| {
        let omitted: BTreeSet<_> = extensions
            .iter()
            .filter(|_| code == UNSUPPORTED_LANGUAGE)
            .filter_map(|ext| octocode_syntax::signatures::languages::missing_optional_grammar(ext))
            .map(|name| format!("--grammar {name}"))
            .collect();
        let recovery = if omitted.is_empty() {
            recovery.to_owned()
        } else {
            let flags = omitted.into_iter().collect::<Vec<_>>().join(" ");
            format!(
                "Use a build with {flags} for omitted grammars or search the text with localSearch."
            )
        };
        json!({
            "code": code,
            "severity": "warning",
            "stage": "scan",
            "message": format!("{before} {listed} {after}"),
            "recovery": recovery,
        })
    })
}
