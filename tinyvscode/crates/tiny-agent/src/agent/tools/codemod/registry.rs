//! Explicit, tested transform bundles. Code is data until a separate pinned run.
use super::{
    Context, Mutex, Result, State, ToolScope, Value, ensure, json, normalized_script_input, sandbox,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    id: String,
    name: String,
    description: String,
    version: String,
    runtime: String,
    source: String,
    input_schema: Value,
    output_schema: Value,
    fixtures: Vec<Fixture>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    input: Value,
    output: Value,
}

pub(super) fn manifest_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["id","name","description","version","runtime","source","inputSchema","outputSchema","fixtures"],"properties":{
        "id":{"type":"string","description":"Origin-qualified home/name-version"},"name":{"type":"string"},"description":{"type":"string"},"version":{"type":"string"},"runtime":{"type":"string","enum":["node","python"]},"source":{"type":"string"},"inputSchema":{"type":"object"},"outputSchema":{"type":"object"},"fixtures":{"type":"array","minItems":1,"items":{"type":"object","additionalProperties":false,"required":["input","output"],"properties":{"input":{},"output":{}}}}
    }})
}

pub(super) fn runtime(scope: &ToolScope, args: &Value) -> Result<String> {
    match args["action"].as_str() {
        Some("save") => Ok(args["manifest"]["runtime"]
            .as_str()
            .context("Manifest runtime missing")?
            .into()),
        Some("run") => {
            let (manifest, digest) = load(
                &root(scope)?,
                args["id"].as_str().context("Missing codemod ID")?,
            )?;
            ensure!(
                args["digest"] == digest,
                "Codemod digest changed; inspect again"
            );
            Ok(manifest.runtime)
        }
        _ => Ok(args["runtime"]
            .as_str()
            .context("Missing codemod runtime")?
            .into()),
    }
}

fn root(scope: &ToolScope) -> Result<PathBuf> {
    let home = &scope
        .harness
        .as_ref()
        .context("Named codemods require a personal profile")?
        .personal_home;
    let root = home.join("codemods");
    if !root.exists() {
        fs::create_dir(&root)?;
    }
    ensure!(
        !fs::symlink_metadata(&root)?.file_type().is_symlink(),
        "Codemod registry cannot be a symlink"
    );
    Ok(root)
}
fn path(root: &Path, id: &str) -> Result<PathBuf> {
    let id = id
        .strip_prefix("home/")
        .context("Use an origin-qualified home/<id> codemod ID")?;
    ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')),
        "Invalid codemod ID"
    );
    Ok(root.join(format!("{id}.json")))
}
fn load(root: &Path, id: &str) -> Result<(Manifest, String)> {
    let file = path(root, id)?;
    ensure!(
        !fs::symlink_metadata(&file)?.file_type().is_symlink(),
        "Codemod cannot be a symlink"
    );
    let bytes = fs::read(file)?;
    let digest = hex::encode(Sha256::digest(&bytes));
    let manifest: Manifest = serde_json::from_slice(&bytes)?;
    ensure!(manifest.id == id, "Codemod ID mismatch");
    Ok((manifest, digest))
}
fn run(manifest: &Manifest, input: &Value, state: &Mutex<State>) -> Result<Value> {
    crate::tools::validate(&manifest.input_schema, input, "codemod input")
        .map_err(anyhow::Error::msg)?;
    let output = sandbox::run(&manifest.runtime, &manifest.source, input, state)?;
    crate::tools::validate(&manifest.output_schema, &output, "codemod output")
        .map_err(anyhow::Error::msg)?;
    Ok(output)
}

pub(super) fn execute(scope: &ToolScope, args: &Value, state: &Mutex<State>) -> Result<Value> {
    let root = root(scope)?;
    let action = args["action"]
        .as_str()
        .context("Choose a registry action")?;
    let payload = match action {
        "list" => {
            let query = args["query"].as_str().unwrap_or("").to_lowercase();
            let offset = args["offset"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0);
            let mut rows = Vec::new();
            for file in fs::read_dir(&root)? {
                let file = file?;
                if file.path().extension().is_none_or(|ext| ext != "json") {
                    continue;
                }
                let id = format!(
                    "home/{}",
                    file.path()
                        .file_stem()
                        .context("Codemod filename")?
                        .to_string_lossy()
                );
                let (m, digest) = load(&root, &id)?;
                if format!("{} {} {}", m.id, m.name, m.description)
                    .to_lowercase()
                    .contains(&query)
                {
                    rows.push(json!({"id":m.id,"name":m.name,"description":m.description,"runtime":m.runtime,"version":m.version,"digest":digest}));
                }
            }
            rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
            let total = rows.len();
            let limit = args["limit"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(total);
            let end = offset.saturating_add(limit).min(total);
            json!({"codemods":rows.into_iter().skip(offset).take(limit).collect::<Vec<_>>(),"total":total,"nextOffset":(end<total).then_some(end)})
        }
        "inspect" | "run" => {
            let id = args["id"].as_str().context("Missing codemod ID")?;
            let (manifest, digest) = load(&root, id)?;
            if action == "inspect" {
                json!({"manifest":manifest,"digest":digest})
            } else {
                ensure!(
                    args["digest"] == digest,
                    "Codemod changed; inspect and pass its current digest"
                );
                json!({"id":id,"digest":digest,"output":run(&manifest, &normalized_script_input(args.get("inputJson")), state)?})
            }
        }
        "save" => {
            let manifest: Manifest = serde_json::from_value(args["manifest"].clone())
                .context("Invalid codemod manifest")?;
            ensure!(
                !manifest.name.trim().is_empty()
                    && !manifest.description.trim().is_empty()
                    && !manifest.version.trim().is_empty(),
                "Manifest requires name, description and version"
            );
            ensure!(
                matches!(manifest.runtime.as_str(), "node" | "python"),
                "Named script bundles support node or python; use one-off wasm for precompiled modules"
            );
            ensure!(
                !manifest.fixtures.is_empty(),
                "Save requires successful input/output fixtures"
            );
            for fixture in &manifest.fixtures {
                ensure!(
                    run(&manifest, &fixture.input, state)? == fixture.output,
                    "Codemod fixture failed"
                );
            }
            let target = path(&root, &manifest.id)?;
            let bytes = serde_json::to_vec(&manifest)?;
            let digest = hex::encode(Sha256::digest(&bytes));
            let mut temp = tempfile::NamedTempFile::new_in(&root)?;
            temp.write_all(&bytes)?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(target)
                .map_err(|e| e.error)
                .context("ID already exists; save a distinct version ID")?;
            json!({"saved":manifest.id,"digest":digest,"fixturesPassed":manifest.fixtures.len()})
        }
        _ => anyhow::bail!("Unknown codemod registry action"),
    };
    Ok(json!({"content":[{"type":"text","text":payload.to_string()}]}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_paths_cannot_escape_or_shadow_origins() {
        let root = Path::new("registry");
        for bad in [
            "../outside",
            "home/../outside",
            "workspace/name",
            "home/a/b",
            "home/",
        ] {
            assert!(path(root, bad).is_err());
        }
        assert_eq!(
            path(root, "home/sort-v1").unwrap(),
            root.join("sort-v1.json")
        );
    }
}
