//! `field-effect-coverage.json` stays aligned with the published query schema.
//!
//! A field path is spelled as in `skills-dev/octocode-dev/scripts/tool-inventory.mjs`:
//! `.name` for an object property, `[]` for array items and `{}` for
//! `additionalProperties`, so `ranges[].startLine` and `resources{}.query.ranges[].endLine`.
//! A path with no entry inherits the effects of its nearest declared ancestor;
//! a top-level path falls back to the file's `common` fields. Private
//! `x-cursor` state fields are not published query fields and are skipped.
use super::lock_poison_policy::production_text;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const CONTRACT: &str = include_str!("../../../../octocode-config/contract/tool-contract.json");
const PRESENTATION: &str =
    include_str!("../../../../octocode-config/contract/cli-presentation.json");
const COVERAGE: &str = include_str!("../../runtime-base/src/contracts/field-effect-coverage.json");

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("valid JSON")
}

/// `schema` with `$ref` chains followed through the contract's `$defs`.
fn deref<'a>(contract: &'a Value, mut schema: &'a Value) -> &'a Value {
    let mut hops = 0;
    while let Some(reference) = schema["$ref"].as_str() {
        let pointer = reference.strip_prefix('#').expect("local $ref");
        schema = contract
            .pointer(pointer)
            .unwrap_or_else(|| panic!("$ref {reference} resolves"));
        hops += 1;
        assert!(hops < 64, "$ref chain does not end: {reference}");
    }
    schema
}

/// Whether `schema` or any `$ref` hop it resolves through carries `"x-cursor": true`.
fn is_x_cursor<'a>(contract: &'a Value, mut schema: &'a Value) -> bool {
    let mut hops = 0;
    loop {
        if schema["x-cursor"] == true {
            return true;
        }
        let Some(reference) = schema["$ref"].as_str() else {
            return false;
        };
        let pointer = reference.strip_prefix('#').expect("local $ref");
        schema = contract
            .pointer(pointer)
            .unwrap_or_else(|| panic!("$ref {reference} resolves"));
        hops += 1;
        assert!(hops < 64, "$ref chain does not end: {reference}");
    }
}

/// Every published property path under `schema`, appended to `out`.
fn walk(
    contract: &Value,
    schema: &Value,
    prefix: &str,
    active: &mut Vec<*const Value>,
    out: &mut BTreeSet<String>,
) {
    let schema = deref(contract, schema);
    let id: *const Value = schema;
    if active.contains(&id) {
        return;
    }
    active.push(id);
    if let Some(properties) = schema["properties"].as_object() {
        for (name, child) in properties {
            if is_x_cursor(contract, child) {
                continue;
            }
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}.{name}")
            };
            out.insert(path.clone());
            walk(contract, child, &path, active, out);
        }
    }
    if schema.get("items").is_some() {
        walk(
            contract,
            &schema["items"],
            &format!("{prefix}[]"),
            active,
            out,
        );
    }
    if schema["additionalProperties"].is_object() {
        walk(
            contract,
            &schema["additionalProperties"],
            &format!("{prefix}{{}}"),
            active,
            out,
        );
    }
    for keyword in ["anyOf", "oneOf", "allOf"] {
        for branch in schema[keyword].as_array().into_iter().flatten() {
            walk(contract, branch, prefix, active, out);
        }
    }
    active.pop();
}

/// `path` without its last segment (`.name`, `[]` or `{}`); empty at the top.
fn parent(path: &str) -> &str {
    if let Some(rest) = path.strip_suffix("[]").or_else(|| path.strip_suffix("{}")) {
        return rest;
    }
    path.rfind(['.', '[', '{']).map_or("", |at| &path[..at])
}

/// The effects `path` resolves to: its own entry, else its nearest ancestor's,
/// else the file's `common` entry for the top-level name.
fn resolve<'a>(fields: &'a Value, common: &'a Value, path: &str) -> Option<&'a Value> {
    let mut at = path;
    while !at.is_empty() {
        if let Some(effects) = fields.get(at) {
            return Some(effects);
        }
        at = parent(at);
    }
    let top = path.split(['.', '[', '{']).next().unwrap_or(path);
    common.get(top)
}

/// The paths of `tool`'s query as native reads it, and of the row an agent
/// sends over MCP: a tool whose row is one command (`rgCommand`) publishes a
/// field its read query does not hold.
fn published_paths(contract: &Value, presentation: &Value, tool: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    walk(
        contract,
        &tool["querySchema"],
        "",
        &mut Vec::new(),
        &mut out,
    );
    let sent = presentation["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| entry["name"] == tool["name"])
        .map(|entry| &entry["mcp"]["inputSchema"]);
    if let Some(input) = sent {
        walk(
            input,
            &input["properties"]["queries"]["items"],
            "",
            &mut Vec::new(),
            &mut out,
        );
    }
    out
}

fn tool_name(tool: &Value) -> &str {
    tool["name"].as_str().expect("tool name")
}

fn declared<'a>(coverage: &'a Value, name: &str) -> &'a Value {
    coverage["tools"]
        .get(name)
        .unwrap_or_else(|| panic!("{name} has no entry in field-effect-coverage.json"))
}

#[test]
fn every_published_query_path_resolves_to_an_effect() {
    let (contract, coverage) = (json(CONTRACT), json(COVERAGE));
    let presentation = json(PRESENTATION);
    let common = &coverage["common"]["fields"];
    let mut unresolved = Vec::new();
    for tool in contract["tools"].as_array().expect("tools") {
        let name = tool_name(tool);
        let fields = &declared(&coverage, name)["fields"];
        for path in published_paths(&contract, &presentation, tool) {
            if resolve(fields, common, &path).is_none() {
                unresolved.push(format!("{name}: {path}"));
            }
        }
    }
    assert!(
        unresolved.is_empty(),
        "declare these fields in field-effect-coverage.json, or add an ancestor whose effects they inherit:\n{}",
        unresolved.join("\n")
    );
}

/// Every evidence file the coverage cites exists, relative to the workspace's
/// `crates/` directory, so a moved or deleted test leaves no stale citation
/// behind.
#[test]
fn every_cited_evidence_file_exists() {
    let coverage = json(COVERAGE);
    let mut cited = Vec::new();
    collect_evidence(&coverage, &mut cited);
    assert!(!cited.is_empty(), "the coverage cites no evidence");
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crates directory");
    let missing: Vec<_> = cited
        .iter()
        .filter(|path| !crates.join(path).is_file())
        .collect();
    assert!(
        missing.is_empty(),
        "field-effect-coverage.json cites files that do not exist: {missing:?}"
    );
}

fn collect_evidence<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
    match value {
        Value::Object(entries) => {
            for (key, item) in entries {
                if key == "evidence" {
                    found.extend(
                        item.as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    );
                } else {
                    collect_evidence(item, found);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_evidence(item, found);
            }
        }
        _ => {}
    }
}

#[test]
fn every_declared_key_names_a_published_query_path() {
    let (contract, coverage) = (json(CONTRACT), json(COVERAGE));
    let presentation = json(PRESENTATION);
    let tools = contract["tools"].as_array().expect("tools");
    let names = tools.iter().map(tool_name).collect::<BTreeSet<_>>();
    for declared_tool in coverage["tools"].as_object().expect("tools").keys() {
        assert!(
            names.contains(declared_tool.as_str()),
            "{declared_tool} is not a published tool"
        );
    }
    let mut stale = Vec::new();
    for tool in tools {
        let name = tool_name(tool);
        let paths = published_paths(&contract, &presentation, tool);
        for key in declared(&coverage, name)["fields"]
            .as_object()
            .expect("fields")
            .keys()
        {
            if !paths.contains(key) {
                stale.push(format!("{name}: {key}"));
            }
        }
    }
    let common = coverage["common"]["fields"].as_object().expect("common");
    for key in common.keys() {
        let everywhere = tools
            .iter()
            .all(|tool| published_paths(&contract, &presentation, tool).contains(key));
        if !everywhere {
            stale.push(format!("common: {key}"));
        }
    }
    assert!(
        stale.is_empty(),
        "these keys name no published query path; remove or rename them:\n{}",
        stale.join("\n")
    );
}

#[test]
fn declared_effects_come_from_the_listed_classes() {
    let coverage = json(COVERAGE);
    let classes = coverage["effects"]
        .as_array()
        .expect("effects")
        .iter()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    let mut groups = vec![
        &coverage["envelope"]["fields"],
        &coverage["common"]["fields"],
    ];
    groups.extend(
        coverage["tools"]
            .as_object()
            .expect("tools")
            .values()
            .map(|tool| &tool["fields"]),
    );
    for fields in groups {
        for (key, effects) in fields.as_object().expect("fields") {
            for effect in effects.as_array().expect("effects array") {
                let effect = effect.as_str().expect("effect name");
                assert!(classes.contains(effect), "{key}: unknown effect {effect}");
            }
        }
    }
}

#[test]
fn parent_strips_one_segment() {
    assert_eq!(parent("ranges[].startLine"), "ranges[]");
    assert_eq!(parent("ranges[]"), "ranges");
    assert_eq!(parent("resources{}.query"), "resources{}");
    assert_eq!(parent("resources{}"), "resources");
    assert_eq!(parent("limit"), "");
}

fn snake_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (idx, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() && idx > 0 {
            out.push('_');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

fn collect_rs_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path.to_path_buf());
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        collect_rs_files(&entry.path(), out);
    }
}

fn is_production_rs_file(crates: &Path, file: &Path) -> bool {
    let rel = file
        .strip_prefix(crates)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/");
    let file_name = file
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    !rel.contains("/tests/") && !rel.ends_with("/tests.rs") && !file_name.contains("test")
}

/// Resolves `tool`'s native implementation crate and primary module under
/// `crates/`, plus the `src` of every other crate whose manifest description
/// names the tool (structureSearch's code-shape engine), matching
/// `skills-dev/octocode-dev/scripts/tool-inventory.mjs`.
fn resolve_tool_module(
    crates: &Path,
    tool: &str,
    all_tool_snakes: &BTreeSet<String>,
) -> Option<(String, Vec<PathBuf>)> {
    let snake = snake_case(tool);
    let mut crate_dirs: Vec<String> = std::fs::read_dir(crates)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            path.join("Cargo.toml")
                .is_file()
                .then(|| entry.file_name().to_string_lossy().into_owned())
        })
        .collect();
    crate_dirs.sort();

    let word = regex::Regex::new(&format!(r"\b{}\b", regex::escape(tool))).expect("word regex");
    let desc_re = regex::Regex::new(r#"(?m)^description\s*=\s*"([^"]*)""#).expect("desc regex");
    let named: Vec<String> = crate_dirs
        .iter()
        .filter(|dir| {
            let manifest =
                std::fs::read_to_string(crates.join(dir).join("Cargo.toml")).unwrap_or_default();
            desc_re
                .captures(&manifest)
                .and_then(|cap| cap.get(1))
                .is_some_and(|desc| word.is_match(desc.as_str()))
        })
        .cloned()
        .collect();
    let mut owner_crate = None;
    for dir in &crate_dirs {
        let base = crates.join(dir).join("src").join(&snake);
        let rs = crates.join(dir).join("src").join(format!("{snake}.rs"));
        if base.exists() || rs.exists() {
            owner_crate = Some(dir.clone());
            break;
        }
    }
    let own_module = owner_crate.is_some();
    if !own_module && named.len() == 1 {
        owner_crate = named.first().cloned();
    }
    let owner_crate = owner_crate?;
    let crate_src = crates.join(&owner_crate).join("src");
    let mut roots = Vec::new();
    for entry in std::fs::read_dir(&crate_src).ok()?.flatten() {
        let path = entry.path();
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if stem == snake || !all_tool_snakes.contains(stem) {
            roots.push(path);
        }
    }
    // A second engine: another crate whose description names the tool.
    if own_module {
        roots.extend(
            named
                .iter()
                .filter(|dir| **dir != owner_crate)
                .map(|dir| crates.join(dir).join("src")),
        );
    }
    // Shared source-view windowing (`localFetch` & `ghGetFileContent`) and
    // the structural rule compiler (`structureSearch` `rule.*`).
    if matches!(tool, "localFetch" | "ghGetFileContent") {
        roots.push(crates.join("tools-shared/src/source_view"));
    }
    if tool == "structureSearch" {
        roots.push(crates.join("syntax/src/structural/octo"));
    }
    Some((owner_crate, roots))
}

#[test]
fn every_tool_resolves_to_native_module_and_wires_published_leaf_fields_in_production_source() {
    let (contract, coverage) = (json(CONTRACT), json(COVERAGE));
    let presentation = json(PRESENTATION);
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crates directory");
    let tools = contract["tools"].as_array().expect("tools");
    let all_tool_snakes: BTreeSet<String> = tools
        .iter()
        .map(|tool| snake_case(tool_name(tool)))
        .collect();

    let mut missing_modules = Vec::new();
    let mut unwired_fields = Vec::new();
    for tool in tools {
        let name = tool_name(tool);
        let Some((_owner, mut roots)) = resolve_tool_module(crates, name, &all_tool_snakes) else {
            missing_modules.push(name.to_owned());
            continue;
        };
        for cited in declared(&coverage, name)["evidence"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let cited_path = crates.join(cited);
            if is_production_rs_file(crates, &cited_path) {
                roots.push(cited_path);
            }
        }
        let mut rs_files = Vec::new();
        for root in &roots {
            collect_rs_files(root, &mut rs_files);
        }
        rs_files.retain(|file| is_production_rs_file(crates, file));
        rs_files.sort();
        rs_files.dedup();
        assert!(
            !rs_files.is_empty(),
            "{name} resolved to 0 production Rust files"
        );

        let mut corpus = String::new();
        for file in &rs_files {
            let raw = std::fs::read_to_string(file).expect("production source");
            corpus.push_str(&production_text(&raw));
            corpus.push('\n');
        }

        for path in published_paths(&contract, &presentation, tool) {
            let last_seg = path.rsplit('.').next().unwrap_or(&path);
            let leaf = last_seg.trim_end_matches(['[', ']', '{', '}']);
            if leaf.is_empty() {
                continue;
            }
            let snake = snake_case(leaf);
            let pattern = if leaf == snake {
                format!(r"\b{}\b", regex::escape(leaf))
            } else {
                format!(r"\b({}|{})\b", regex::escape(leaf), regex::escape(&snake))
            };
            let re = regex::Regex::new(&pattern).expect("leaf identifier regex");
            if !re.is_match(&corpus) {
                unwired_fields.push(format!("{name}: {path} (expected `{leaf}` or `{snake}`)"));
            }
        }
    }

    assert!(
        missing_modules.is_empty(),
        "tools with no native module under crates/: {missing_modules:?}"
    );
    assert!(
        unwired_fields.is_empty(),
        "published query fields missing from native production source:\n{}",
        unwired_fields.join("\n")
    );
}
