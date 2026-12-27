//! What a build's walk left out of the graph: the files no graph grammar
//! parses (`leads::unparsed`'s record and sentence, as structureSearch names the
//! ones no AST grammar does), and, when the scan parsed no file, what the
//! walk skipped, as every local tool discloses it (the walk's ledger,
//! `leads::skipped`'s sentence and lead).
use super::*;
use octocode_runtime_base::id::ToolId;
use octocode_runtime_base::response::result::ToolError;
use octocode_tools_shared::empty_walk::Cause;
use octocode_tools_shared::leads::skipped;
use octocode_tools_shared::leads::unparsed::{Reader, SourceTypes, Unparsed};

#[cfg(test)]
thread_local! {
    /// Tests: how many times `note_skipped` / `collect_disclosure` walked the scope.
    pub(crate) static SKIPPED_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A build's reading of a file no grammar parses: no node or edge holds it.
const BUILD: Reader = Reader {
    grammar: "graph grammar",
    unread: ["it is not in the graph", "they are not in the graph"],
};

/// The build's own walk of `root` (its flags, `exclude` and default prune),
/// listing every file: the files `keep` leaves out that the build does not
/// read as script-bearing markup (its scan counts those itself,
/// `markupNotLinked`), and what the walk left out of the graph source files
/// it could hold (ignored, dot and default-excluded paths, as every local
/// walk records them). `None` when `stop` ended the walk, which then proves
/// no count.
fn walk_scope(
    root: &Path,
    options: &IngestOptions,
    paths: &PathPolicy,
    keep: &dyn Fn(&Path) -> bool,
    stop: &(dyn Fn() -> bool + Sync),
    walk_snapshot: Option<&octocode_engine::search::walk::WalkSnapshot>,
) -> Option<(
    Unparsed,
    octocode_runtime_base::policy::discovery::WalkSkips,
)> {
    let markup = octocode_syntax::signatures::languages::SCRIPT_BEARING_MARKUP;
    let admission = crate::ast_graph::walk_scope::build_admission(paths, root);
    let query_options = octocode_engine::types::FileSystemQueryOptions {
        path: root.to_string_lossy().into_owned(),
        recursive: Some(true),
        ignore: options.walk.ignore,
        global_ignore: paths.global_ignore(),
        entry_type: Some(octocode_engine::types::EntryType::File),
        default_exclude_dir: Some(octocode_runtime_base::policy::prune::walk_names(
            options.walk.default_excludes,
            &[],
        )),
        exclude: (!options.exclude.is_empty()).then(|| options.exclude.clone()),
        names_only: true,
        ..Default::default()
    };
    let walked = if let Some(snapshot) = walk_snapshot {
        match octocode_engine::search::fs_query::query_file_system_from_snapshot(
            snapshot,
            query_options.clone(),
            &|path: &Path, kind, _| admission.admit(path, kind, |_| true),
            stop,
        )
        .ok()?
        {
            Some(walked) => walked,
            None => {
                #[cfg(test)]
                SKIPPED_WALKS.with(|walks| walks.set(walks.get() + 1));
                octocode_engine::search::fs_query::query_file_system(
                    query_options,
                    &|path: &Path, kind, _| admission.admit(path, kind, |_| true),
                    stop,
                )
                .ok()?
            }
        }
    } else {
        #[cfg(test)]
        SKIPPED_WALKS.with(|walks| walks.set(walks.get() + 1));
        octocode_engine::search::fs_query::query_file_system(
            query_options,
            &|path: &Path, kind, _| admission.admit(path, kind, |_| true),
            stop,
        )
        .ok()?
    };
    admission.record_left_out((&walked.ignored, &walked.hidden, &walked.pruned_dirs), keep);
    let mut found = Unparsed::default();
    for entry in &walked.entries {
        let path = Path::new(&entry.path);
        let extension = octocode_engine::text::extension_of(&entry.path, true, "");
        if keep(path) || markup.contains(&extension.as_str()) {
            continue;
        }
        found.record(path, shown(paths, root, path));
    }
    Some((found, admission.skipped()))
}

/// `path`, under the snapshot `root`, as the build's rows name it: from the
/// workspace, or, outside it, from the root the receipt states.
fn shown(paths: &PathPolicy, root: &Path, path: &Path) -> String {
    paths.workspace_relative(path).unwrap_or_else(|| {
        path.strip_prefix(root).map_or_else(
            |_| path.display().to_string(),
            octocode_engine::text::slash_path,
        )
    })
}

/// The source types a build's disclosure judges unparsed files by: every
/// grammar's beside parsed files; none when it parsed no file, so every
/// such file is named.
fn read_by(parsed_any: bool) -> Option<SourceTypes> {
    parsed_any.then(|| SourceTypes::read_by(None))
}

/// The hints of the files a build left out for want of a graph grammar.
/// A build that parsed no file names every one of them; beside parsed files
/// the ones of no known type are named (they could be source) and the rest
/// are a count per type.
fn unparsed_hints(found: &Unparsed, read: Option<&SourceTypes>) -> Vec<String> {
    let (named, typed) = found.disclosed(&BUILD, read, None);
    let typed = typed.as_ref().and_then(Value::as_object).map(|counts| {
        let listed = counts
            .iter()
            .map(|(name, files)| format!("{name} {files}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("Files of types with no graph grammar are not in the graph: {listed}.")
    });
    named.into_iter().chain(typed).collect()
}

fn cause_name(cause: Cause) -> &'static str {
    match cause {
        Cause::Ignored => "ignored",
        Cause::Hidden => "hidden",
        Cause::DefaultExcluded => "defaultExcluded",
    }
}

fn parse_cause(name: &str) -> Option<Cause> {
    match name {
        "ignored" => Some(Cause::Ignored),
        "hidden" => Some(Cause::Hidden),
        "defaultExcluded" => Some(Cause::DefaultExcluded),
        _ => None,
    }
}

/// Computes the skipped-path disclosure for `root` once during a fresh build
/// so it can be persisted in `manifest.json` and reused by `reused: true`
/// `graphBuild` replies with zero repo walks.
pub(in crate::ast_graph::store) fn collect_disclosure(
    root: &Path,
    options: &IngestOptions,
    paths: &PathPolicy,
    parsed_any: bool,
    cancel: &dyn CancellationCheck,
    walk_snapshot: Option<&octocode_engine::search::walk::WalkSnapshot>,
) -> Option<Value> {
    let mapped = octocode_engine::search::glob::set(
        root,
        options
            .language_globs
            .values()
            .flatten()
            .map(String::as_str),
        "parserGlobs",
    )
    .ok()?;
    let parsed = octocode_syntax::signatures::graph_facts::graph_fact_extensions();
    let keep = |path: &Path| {
        parsed.contains(&octocode_engine::text::extension_of(
            &path.to_string_lossy(),
            true,
            "",
        )) || mapped
            .as_ref()
            .is_some_and(|set| octocode_engine::search::glob::matches(set, path, false))
    };
    let stop = || cancel.check().is_err();
    let (found, walked) = walk_scope(root, options, paths, &keep, &stop, walk_snapshot)?;
    let read = read_by(parsed_any);
    let warnings = unparsed_hints(&found, read.as_ref());
    let entries = found
        .skipped(read.as_ref())
        .into_iter()
        .map(|mut entry| {
            if paths.workspace_relative(&entry.path).is_none() {
                entry.path = shown(paths, root, Path::new(&entry.path));
            }
            entry
        })
        .collect();
    let skipped_paths = skipped::unparsed_paths(entries, false)
        .ok()
        .flatten()
        .and_then(|s| serde_json::to_value(s).ok());
    let mut record = serde_json::Map::new();
    if !warnings.is_empty() {
        record.insert("warnings".into(), json!(warnings));
    }
    if let Some(skipped_paths) = skipped_paths {
        record.insert("skippedPaths".into(), skipped_paths);
    }
    if !parsed_any && let Some(disclosure) = skipped::unsearched_ledger(ToolId::GraphBuild, &walked)
    {
        record.insert("unsearchedWarning".into(), json!(disclosure.text));
        record.insert(
            "unsearchedCauses".into(),
            json!(
                disclosure
                    .causes
                    .iter()
                    .copied()
                    .map(cause_name)
                    .collect::<Vec<_>>()
            ),
        );
    }
    Some(Value::Object(record))
}

fn apply_disclosure(
    query: &GraphBuildQuery,
    disclosure: &Value,
    parsed_any: bool,
    out: &mut Value,
) {
    let warnings = disclosure["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if !warnings.is_empty() {
        octocode_runtime_base::response::paging::push_warnings(out, warnings);
    }
    if let Some(skipped_paths) = disclosure.get("skippedPaths")
        && !skipped_paths.is_null()
    {
        out["skippedPaths"] = skipped_paths.clone();
    }
    if parsed_any {
        return;
    }
    if let Some(text) = disclosure["unsearchedWarning"].as_str() {
        let causes = disclosure["unsearchedCauses"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(parse_cause)
            .collect::<Vec<_>>();
        octocode_runtime_base::response::paging::push_warnings(out, [text.to_owned()]);
        if !causes.is_empty() {
            let lead = skipped::lead(ToolId::GraphBuild, query, &causes);
            octocode_runtime_base::response::result::attach_related(
                out,
                octocode_runtime_base::response::result::required_call(lead),
            );
        }
    }
}

/// Names what the build of `root` left out. Reads the persisted disclosure
/// recorded in `manifest.json` when available (zero repo walks on reused
/// snapshots), falling back to a walk only for snapshots without one.
pub(super) fn note_skipped(
    query: &GraphBuildQuery,
    root: &Path,
    snapshot_dir: Option<&Path>,
    paths: &PathPolicy,
    context: &ExecutionContext,
    out: &mut Value,
) -> Result<(), ToolError> {
    if out["graph"].is_null() {
        return Ok(());
    }
    let parsed_any = out["scan"]["filesScanned"].as_u64().unwrap_or(0) > 0;
    if let Some(manifest) = snapshot_dir.and_then(shared_manifest)
        && let Some(disclosure) = manifest.get("skippedDisclosure")
        && disclosure.is_object()
    {
        apply_disclosure(query, disclosure, parsed_any, out);
        return Ok(());
    }
    let options = IngestOptions::of_query(query, root.to_path_buf());
    let Ok(mapped) = octocode_engine::search::glob::set(
        root,
        options
            .language_globs
            .values()
            .flatten()
            .map(String::as_str),
        "parserGlobs",
    ) else {
        return Ok(());
    };
    let parsed = octocode_syntax::signatures::graph_facts::graph_fact_extensions();
    let keep = |path: &Path| {
        parsed.contains(&octocode_engine::text::extension_of(
            &path.to_string_lossy(),
            true,
            "",
        )) || mapped
            .as_ref()
            .is_some_and(|set| octocode_engine::search::glob::matches(set, path, false))
    };
    let stop = || context.check().is_err();
    let Some((found, walked)) = walk_scope(root, &options, paths, &keep, &stop, None) else {
        return Ok(());
    };
    let read = read_by(parsed_any);
    octocode_runtime_base::response::paging::push_warnings(
        out,
        unparsed_hints(&found, read.as_ref()),
    );
    // Each file the hint counts is its own `unparsed` entry; the walk
    // finished, so the list is whole.
    // Inside the workspace the response names each entry from it.
    let entries = found
        .skipped(read.as_ref())
        .into_iter()
        .map(|mut entry| {
            if paths.workspace_relative(&entry.path).is_none() {
                entry.path = shown(paths, root, Path::new(&entry.path));
            }
            entry
        })
        .collect();
    if let Some(skipped) = skipped::unparsed_paths(entries, false)? {
        out["skippedPaths"] = serde_json::to_value(skipped).map_err(skipped::skipped_path_error)?;
    }
    if parsed_any {
        return Ok(());
    }
    let Some(disclosure) = skipped::unsearched_ledger(ToolId::GraphBuild, &walked) else {
        return Ok(());
    };
    // The same build with exactly the skipping causes lifted.
    let lead = skipped::lead(ToolId::GraphBuild, query, &disclosure.causes);
    // The build's receipt is evidence (an id and counts), so the sentence
    // limits it as a warning and the row needs the call that lifts the
    // causes (the rule `skipped::attach` applies to the search tools).
    octocode_runtime_base::response::paging::push_warnings(out, [disclosure.text]);
    octocode_runtime_base::response::result::attach_related(
        out,
        octocode_runtime_base::response::result::required_call(lead),
    );
    Ok(())
}
