//! Choosing and loading the snapshot a query reads.
use super::*;

/// The snapshot directory `options` names, and whether `graph` named it by
/// path. A `graph` path is looked at only where the path policy admits
/// Octocode's outputs; anywhere else it is no snapshot path, the same
/// answer whether or not something is there.
pub(super) fn locate(
    options: &QueryOptions,
    paths: &PathPolicy,
) -> Result<(PathBuf, bool), Failure> {
    if let Some(path) = options
        .graph
        .as_deref()
        .and_then(|spec| paths.validate_output(spec).ok())
        .map(|valid| valid.canonical)
    {
        if path.is_file() {
            return Ok((
                path.parent().map(Path::to_path_buf).unwrap_or_default(),
                true,
            ));
        }
        if path.join(GRAPH_FILE).is_file() {
            return Ok((path, true));
        }
    }
    let home = graph_home(options.workspace.as_deref(), options.home.as_deref())
        .map_err(|message| fail(ErrorCode::WorkspaceRootInvalid, message))?;
    let chosen = match options.graph.as_deref() {
        Some(spec) => {
            let ids = list_snapshots(&home);
            choose_snapshot(&home, &ids, spec)?.ok_or_else(|| {
                fail(
                    ErrorCode::NotFound,
                    format!(
                        "no graph matches {spec:?} under {}; available: {}",
                        home.display(),
                        if ids.is_empty() {
                            "none".into()
                        } else {
                            ids.join(", ")
                        }
                    ),
                )
            })?
        }
        // `latest` alone is checked; the home is listed only without it.
        None => match super::super::snapshots::latest(&home)
            .filter(|id| super::super::snapshots::is_published(&home, id))
            .or_else(|| list_snapshots(&home).pop())
        {
            Some(id) => id,
            None => {
                return Err(fail(
                    ErrorCode::NotFound,
                    format!(
                        "no graph under {}: workspace {} has no snapshot. Build one with graphBuild for the path, then query it with the same path",
                        home.display(),
                        home.parent()
                            .and_then(Path::parent)
                            .unwrap_or(&home)
                            .display()
                    ),
                ));
            }
        },
    };
    Ok((home.join(chosen), false))
}

/// The snapshot `spec` names among `ids` (oldest first): the id itself, else
/// the newest snapshot of the one root whose scope is `spec`, else the
/// newest snapshot of the one root whose ids contain `spec`. A scope or
/// substring that names several roots is ambiguous and lists them; it never
/// picks one silently.
pub(super) fn choose_snapshot(
    home: &Path,
    ids: &[String],
    spec: &str,
) -> Result<Option<String>, Failure> {
    if ids.iter().any(|id| id == spec) {
        return Ok(Some(spec.to_owned()));
    }
    let manifests = ids
        .iter()
        .filter_map(|id| Some((id, super::super::read_snapshot_metadata(&home.join(id))?)))
        .collect::<Vec<_>>();
    let scoped = manifests
        .iter()
        .filter(|(_, manifest)| manifest.scope.as_deref() == Some(spec))
        .collect::<Vec<_>>();
    if !scoped.is_empty() {
        // Newest snapshot of each root carrying that scope.
        let mut newest = BTreeMap::<String, &String>::new();
        for (id, manifest) in &scoped {
            let root = manifest.root.as_deref().unwrap_or_default().to_owned();
            newest.insert(root, id);
        }
        let candidates = newest.into_values().cloned().collect::<Vec<_>>();
        return match candidates.as_slice() {
            [only] => Ok(Some(only.clone())),
            _ => Err(ambiguous_graph(spec, &candidates)),
        };
    }
    let matching = manifests
        .iter()
        .filter(|(id, _)| id.contains(spec))
        .collect::<Vec<_>>();
    let roots = matching
        .iter()
        .map(|(_, manifest)| manifest.root.as_deref().unwrap_or_default())
        .collect::<std::collections::BTreeSet<_>>();
    match matching.as_slice() {
        [] => Ok(None),
        // Oldest first: the last match is that root's newest snapshot.
        [.., (newest, _)] if roots.len() == 1 => Ok(Some((*newest).clone())),
        _ => Err(ambiguous_graph(
            spec,
            &matching
                .iter()
                .map(|(id, _)| (*id).clone())
                .collect::<Vec<_>>(),
        )),
    }
}

pub(super) fn ambiguous_graph(spec: &str, candidates: &[String]) -> Failure {
    let mut out = GraphOutput::error(
        ErrorCode::InvalidInput,
        format!(
            "{} graphs match {spec:?}; pass one exact snapshot id as graph",
            candidates.len()
        ),
    );
    out.value["candidates"] = json!(candidates);
    Box::new(out)
}

/// How a query decodes its snapshot. Production reads only the authenticated
/// blocks an operation needs; tests also decode the whole file, the oracle
/// the selective reader must match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decode {
    Selective,
    #[cfg(test)]
    Full,
}

pub(super) fn load(
    options: &QueryOptions,
    paths: &PathPolicy,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Result<Graph, Failure> {
    load_with(options, paths, cancel, Decode::Selective)
}

pub(super) fn load_with(
    options: &QueryOptions,
    paths: &PathPolicy,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    decode: Decode,
) -> Result<Graph, Failure> {
    let selective = decode == Decode::Selective;
    let (dir, explicit_path) = locate(options, paths)?;
    // A snapshot is an output: it may lie under an output root
    // (`local.graphHome`), which no local tool reads.
    let dir = paths
        .validate_output(&dir)
        .map_err(|error| fail(error.shared_code(), error.message))?
        .canonical;
    let manifest = super::super::snapshots::shared_manifest(&dir).ok_or_else(|| {
        integrity_failure(
            format!("{} has no readable manifest", dir.display()),
            &Value::Null,
        )
    })?;
    let valid_registry = manifest["registryIdentity"]
        .as_str()
        .is_some_and(|identity| {
            identity.len() == 64
                && identity
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        && manifest["registryExtensions"]
            .as_array()
            .is_some_and(|extensions| {
                extensions.iter().all(|extension| {
                    extension
                        .as_str()
                        .is_some_and(|extension| !extension.is_empty())
                })
            });
    if !valid_registry {
        return Err(integrity_failure(
            "graph manifest has no valid captured registry inventory; rebuild it with graphBuild",
            &manifest,
        ));
    }
    // Every later read, hash, mention scan and `git -C` runs under the
    // manifest's root, which its digest does not cover: it must be the
    // canonical spelling of a directory inside the allowed roots.
    let root = manifest["root"].as_str().unwrap_or_default();
    let allowed = paths
        .validate_location(root)
        .map_err(|error| fail(error.shared_code(), error.message))?;
    if let Some(file) = manifest.get("fileScope") {
        let file = file.as_str().map(Path::new);
        if file.and_then(Path::parent) != Some(Path::new(root)) {
            return Err(integrity_failure(
                "invalid single-file graph scope",
                &manifest,
            ));
        }
    }
    if allowed.canonical != Path::new(root) {
        return Err(integrity_failure(
            format!(
                "{MANIFEST_FILE} root {root:?} is not a canonical path; rebuild it with graphBuild"
            ),
            &manifest,
        ));
    }
    if let Some(message) = super::super::foreign_analysis(&manifest) {
        return Err(foreign_analysis_refusal(message, &manifest));
    }
    let expected = manifest["graph"]["sha256"]
        .as_str()
        .ok_or_else(|| integrity_failure("graph manifest digest is missing", &manifest))?;
    let point = selective && matches!(options.op.as_str(), "node" | "find" | "candidates");
    let evidence = matches!(options.op.as_str(), "witnesses" | "unresolved");
    let (t, selective, validation) = match decode {
        Decode::Selective => {
            let mut reader =
                super::super::format::SnapshotReader::open(&dir.join(GRAPH_FILE), expected, cancel)
                    .map_err(|message| decode_failure(message, &manifest, cancel))?;
            let tables = if evidence {
                match &options.snapshots {
                    Some(reads) => reads.read(&dir, &manifest, &options.op, &mut reader, cancel),
                    None => reader
                        .evidence_tables(options.op == "witnesses", cancel)
                        .map(Into::into),
                }
            } else if point {
                match options
                    .snapshots
                    .as_ref()
                    .and_then(|reads| reads.retained_topology(&dir, &manifest))
                {
                    // The whole topology answers what its lookup would.
                    Some(tables) => Ok(tables),
                    None => reader
                        .point_tables(matches!(options.op.as_str(), "node" | "find"), cancel)
                        .map(Into::into),
                }
            } else {
                match &options.snapshots {
                    Some(reads) => reads.read(&dir, &manifest, &options.op, &mut reader, cancel),
                    None => reader.topology_tables(cancel).map(Into::into),
                }
            }
            .map_err(|message| decode_failure(message, &manifest, cancel))?;
            (tables, Some(std::cell::RefCell::new(reader)), None)
        }
        #[cfg(test)]
        Decode::Full => {
            let (tables, reader, validation) = full_decode(&dir, expected, cancel)?;
            (tables.into(), reader, validation)
        }
    };
    let id = manifest["id"].as_str().unwrap_or_default().to_owned();
    #[cfg(not(test))]
    let _: Option<Value> = validation;
    let scope_prefix = options
        .scope
        .as_deref()
        .and_then(|scope| scope.strip_prefix(root).ok())
        .map(octocode_engine::text::slash_path)
        .filter(|relative| !relative.is_empty());
    Ok(Graph {
        explicit_path: explicit_path.then_some(dir),
        scope_prefix,
        id,
        manifest,
        t,
        selective,
        #[cfg(test)]
        validation,
        ..Default::default()
    })
}

/// The refusal of a snapshot another analysis version built: it exists, but
/// nothing of `graph.bin` is opened (`snapshotIncompatible`), and `related`
/// is the build that replaces it, with the snapshot's own scan options.
fn foreign_analysis_refusal(message: String, manifest: &Value) -> Failure {
    let mut out = GraphOutput::error(ErrorCode::SnapshotIncompatible, message);
    if let Some(build) = reingest_call(manifest) {
        out.value["related"] = json!([build]);
    }
    Box::new(out)
}

#[cfg(test)]
type FullDecode = (
    super::super::format::GraphTables,
    Option<std::cell::RefCell<super::super::format::SnapshotReader>>,
    Option<Value>,
);

/// The whole snapshot decoded and validated at once: the test oracle.
#[cfg(test)]
fn full_decode(
    dir: &Path,
    expected: &str,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Result<FullDecode, Failure> {
    let bytes = super::super::read_graph_file(&dir.join(GRAPH_FILE))
        .map_err(|message| fail(ErrorCode::Decode, message))?;
    let (tables, digest) = super::super::format::decode_with_cancel(&bytes, cancel)
        .map_err(|message| decode_failure(message, &Value::Null, cancel))?;
    if digest != expected {
        return Err(fail(
            ErrorCode::Decode,
            "graph.bin does not match its manifest digest; rebuild graph",
        ));
    }
    let validation = super::super::format::full_validation(&bytes, &tables)
        .map_err(|message| fail(ErrorCode::Decode, message))?;
    Ok((tables, None, Some(validation)))
}

pub(super) fn decode_failure(
    message: impl std::fmt::Display,
    manifest: &Value,
    cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
) -> Failure {
    if let Err(cancelled) = cancel.check() {
        fail(ErrorCode::Cancelled, cancelled)
    } else {
        integrity_failure(message.to_string(), manifest)
    }
}

/// A snapshot that fails its integrity checks (a checksum that does not
/// match, a truncated or empty `graph.bin`, a missing digest): reading it
/// again cannot help, so it is refused like a snapshot of another analysis
/// version (`snapshotIncompatible`), with the build that replaces it as the
/// lead, `refresh` so the damaged files are not reused.
pub(super) fn integrity_failure(message: impl Into<String>, manifest: &Value) -> Failure {
    let mut message = message.into();
    if !message.contains("graphBuild") {
        message.push_str("; rebuild it with graphBuild (refresh:true)");
    }
    let mut out = GraphOutput::error(ErrorCode::SnapshotIncompatible, message);
    if manifest["root"]
        .as_str()
        .is_some_and(|root| !root.is_empty())
        && let Some(mut build) = reingest_call(manifest)
    {
        build["input"]["queries"][0]["refresh"] = json!(true);
        out.value["related"] = json!([build]);
    }
    Box::new(out)
}
