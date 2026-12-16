//! Fixtures the code-graph test modules share: a temporary tree, ingested
//! into its own workspace and asked through the graph query engine.
use super::store::{GraphOutput, IngestOptions, QueryOptions};
use octocode_runtime_base::test_support::Fixture;
use serde_json::Value;
use std::path::Path;

/// Write each `(path, text)` under `dir` of `root` (`""`: the root itself).
pub(super) fn write_under(root: &Fixture, dir: &str, files: &[(&str, &str)]) {
    for (path, text) in files {
        let relative = if dir.is_empty() {
            (*path).to_owned()
        } else {
            format!("{dir}/{path}")
        };
        root.write(&relative, text);
    }
}

/// The scanned-file set of a fixture.
pub(super) fn known(files: &[&str]) -> std::collections::BTreeSet<String> {
    files.iter().map(|file| (*file).to_owned()).collect()
}

/// A temporary directory holding `files`.
pub(super) fn fixture(files: &[(&str, &str)]) -> Fixture {
    let temp = Fixture::new();
    write_under(&temp, "", files);
    temp
}

/// A Cargo package manifest for a crate named `app`.
pub(super) const CARGO_APP: (&str, &str) = (
    "Cargo.toml",
    "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
);

/// Ingests `scan` into the snapshots of `workspace` (the path policy's
/// root), as graphBuild does.
pub(super) fn ingest(workspace: &Path, scan: &Path) -> GraphOutput {
    super::store::ingest(
        &IngestOptions {
            path: scan.to_path_buf(),
            workspace: Some(workspace.to_path_buf()),
            refresh: true,
            ..Default::default()
        },
        &octocode_runtime_base::test_support::workspace_policy(workspace),
        &octocode_runtime_base::security::ContentSecurity::new(),
        &octocode_runtime_base::execution::cancel::NeverCancel,
        None,
    )
}

/// One graph query against the latest snapshot of `workspace`.
pub(super) fn ask(workspace: &Path, op: &str, target: Option<&str>) -> Value {
    ask_with(workspace, op, target, |_| {})
}

pub(super) fn ask_with(
    workspace: &Path,
    op: &str,
    target: Option<&str>,
    tweak: impl FnOnce(&mut QueryOptions),
) -> Value {
    let mut options = QueryOptions {
        op: op.into(),
        target: target.map(str::to_owned),
        workspace: Some(workspace.to_path_buf()),
        limit: Some(1000),
        ..Default::default()
    };
    tweak(&mut options);
    super::store::query(
        &options,
        &octocode_runtime_base::test_support::workspace_policy(workspace),
    )
    .value
}

/// The `id` of every result row.
pub(super) fn result_ids(out: &Value) -> Vec<&str> {
    out["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["id"].as_str())
        .collect()
}

/// The result row whose `id` is `id`, as stated ([`stated_rows`]).
pub(super) fn result_row(out: &Value, id: &str) -> Value {
    stated_rows(out)
        .into_iter()
        .find(|row| row["id"] == id)
        .unwrap_or_else(|| panic!("no {id} row: {out}"))
}

/// An answer's rows whole, as an agent reads them: a value the page states
/// once for every row (`kind`, `edge`, `depth`, `confidence`, `language`)
/// on each row that omits it, and a symbol node's `path` and `symbolName`,
/// which its `id` names, back beside it.
pub(super) fn stated_rows(answer: &Value) -> Vec<Value> {
    let rows = answer["rows"].as_array().cloned().unwrap_or_default();
    // A value moves only when every row shares it: no row states it then.
    let moved = ["kind", "edge", "depth", "confidence", "language"]
        .into_iter()
        .filter(|key| rows.iter().all(|row| row.get(*key).is_none()))
        .filter_map(|key| Some((key, answer.get(key)?.clone())))
        .collect::<Vec<_>>();
    rows.into_iter()
        .map(|mut row| {
            if let Some(fields) = row.as_object_mut() {
                for (key, shared) in &moved {
                    fields.insert((*key).to_owned(), shared.clone());
                }
                stated_names(fields);
            }
            row
        })
        .collect()
}

/// A node's `path` and `symbolName` its `id` (`path#name`, a member
/// `path#Parent.name`) names, back beside it when it leaves them out.
pub(super) fn stated_names(node: &mut serde_json::Map<String, Value>) {
    let Some((file, qualified)) = node
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| id.split_once('#'))
        .map(|(file, qualified)| (file.to_owned(), qualified.to_owned()))
    else {
        return;
    };
    let last = qualified
        .rsplit('.')
        .next()
        .unwrap_or(&qualified)
        .to_owned();
    node.entry("path").or_insert_with(|| Value::String(file));
    node.entry("symbolName")
        .or_insert_with(|| Value::String(last));
}

/// The member lists of a `cycles` answer.
pub(super) fn cycle_members(out: &Value) -> Vec<Value> {
    out["rows"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| row["nodes"].clone())
        .collect()
}

/// The row offset where `out`'s next page resumes, when rows remain.
pub(super) fn next_offset(out: &GraphOutput) -> Option<usize> {
    use super::store::{Channel, Resume};
    out.next
        .iter()
        .find_map(|(channel, resume)| match (channel, resume) {
            (Channel::NextPage, Resume::Row { offset, .. }) => Some(*offset),
            (Channel::NextPage, Resume::Query(next)) => next.offset,
            _ => None,
        })
}

/// The graphQuery request that continues `out` on its next page.
pub(super) fn next_query(out: &GraphOutput) -> Option<&super::store::QueryOptions> {
    use super::store::{Channel, Resume};
    out.next
        .iter()
        .find_map(|(channel, resume)| match (channel, resume) {
            (Channel::NextPage, Resume::Query(next)) => Some(next.as_ref()),
            _ => None,
        })
}

/// An `issues` answer's rows whole, as an agent reads them: a field a row
/// omits is the one its detector's `summary.notes` entry `{detector,
/// shared}` states (an evidence key under `evidence`), and its controls are
/// the shared ones and its own.
pub(super) fn issue_rows(answer: &Value) -> Vec<Value> {
    let notes = answer["summary"]["notes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let shared = |detector: &Value| {
        notes
            .iter()
            .find(|note| note["detector"] == *detector && note.get("shared").is_some())
            .and_then(|note| note["shared"].as_object().cloned())
            .unwrap_or_default()
    };
    let mut rows = answer["rows"].as_array().cloned().unwrap_or_default();
    for row in &mut rows {
        for (key, value) in shared(&row["detector"]) {
            match (key.as_str(), value) {
                ("evidence", Value::Object(common)) => {
                    let mut evidence = common;
                    evidence.extend(row["evidence"].as_object().cloned().unwrap_or_default());
                    row["evidence"] = Value::Object(evidence);
                }
                ("controls", Value::Array(mut common)) => {
                    common.extend(row["controls"].as_array().cloned().unwrap_or_default());
                    row["controls"] = Value::Array(common);
                }
                (_, value) => row[key.as_str()] = value,
            }
        }
    }
    rows
}
