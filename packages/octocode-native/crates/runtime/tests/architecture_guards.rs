//! Architecture guards the `tools/` layer test does not cover: the crate edges
//! of the workspace, and tool knowledge in the shared `response` stage
//! (`octocode-runtime-base`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

include!("../../runtime-base/src/test_support/production_source.rs");

/// Each crate and the workspace crates it may depend on in `[dependencies]`.
/// The graph is one order, lowest first, so no two crates import each other:
/// a new edge is a decision made here, not by a stray `Cargo.toml` line.
const CRATE_EDGES: &[(&str, &[&str])] = &[
    ("io", &[]),
    ("contract-base", &[]),
    ("contract-types", &["contract-base"]),
    ("security", &[]),
    ("engine", &["io", "security"]),
    ("syntax", &["io", "engine", "security"]),
    ("lsp", &["io", "engine", "syntax", "security"]),
    ("github", &["io", "contract-base"]),
    (
        "runtime-base",
        &["io", "contract-types", "engine", "security"],
    ),
    (
        "providers",
        &["io", "contract-types", "engine", "github", "runtime-base"],
    ),
    (
        "tools-shared",
        &[
            "io",
            "contract-types",
            "engine",
            "syntax",
            "security",
            "runtime-base",
        ],
    ),
    (
        "tool-ast",
        &[
            "contract-types",
            "engine",
            "syntax",
            "runtime-base",
            "tools-shared",
        ],
    ),
    (
        "tool-clasify",
        &[
            "io",
            "contract-types",
            "engine",
            "github",
            "runtime-base",
            "providers",
            "tools-shared",
        ],
    ),
    (
        "tool-graph",
        &[
            "io",
            "contract-types",
            "engine",
            "syntax",
            "security",
            "lsp",
            "runtime-base",
            "tools-shared",
        ],
    ),
    (
        "tool-local",
        &[
            "io",
            "contract-types",
            "engine",
            "syntax",
            "security",
            "runtime-base",
            "tools-shared",
        ],
    ),
    (
        "tool-lsp",
        &[
            "io",
            "contract-types",
            "engine",
            "syntax",
            "security",
            "lsp",
            "runtime-base",
            "tools-shared",
        ],
    ),
    (
        "tool-packages",
        &[
            "io",
            "contract-types",
            "engine",
            "github",
            "runtime-base",
            "providers",
        ],
    ),
    ("test-support", &["engine", "syntax"]),
    (
        "tool-github",
        &[
            "io",
            "contract-types",
            "engine",
            "syntax",
            "security",
            "github",
            "runtime-base",
            "providers",
            "tools-shared",
        ],
    ),
    (
        "runtime",
        &[
            "io",
            "contract-types",
            "engine",
            "syntax",
            "lsp",
            "github",
            "runtime-base",
            "providers",
            "tools-shared",
            "tool-ast",
            "tool-clasify",
            "tool-github",
            "tool-graph",
            "tool-local",
            "tool-lsp",
            "tool-packages",
        ],
    ),
    (
        "cli",
        &[
            "io",
            "contract-types",
            "engine",
            "security",
            "lsp",
            "github",
            "runtime-base",
            "providers",
            "runtime",
        ],
    ),
];
/// Where a package name maps to its directory under `crates/`.
fn crate_dir(package: &str) -> &str {
    match package {
        "octocode-native" => "runtime",
        other => other.strip_prefix("octocode-").unwrap_or(other),
    }
}

fn crates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The workspace crates `krate` lists under `[dependencies]` (and target
/// tables), by directory name.
fn workspace_dependencies(krate: &str) -> BTreeSet<String> {
    let text = std::fs::read_to_string(crates_dir().join(krate).join("Cargo.toml"))
        .unwrap_or_else(|error| panic!("read {krate}/Cargo.toml: {error}"));
    let manifest: toml::Value = toml::from_str(&text).expect("manifest parses");
    let mut tables = vec![manifest.get("dependencies")];
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        tables.extend(targets.values().map(|target| target.get("dependencies")));
    }
    tables
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .flat_map(|table| table.iter())
        .filter(|(_, spec)| spec.get("path").is_some())
        .map(|(name, _)| crate_dir(name).to_owned())
        .collect()
}

/// A disconnected CLI feature or an implicit default anywhere in the graph
/// silently changes what a reduced build links, even if full builds pass.
#[test]
fn grammar_selection_belongs_to_the_release_entry_point() {
    let mut exposed = BTreeMap::new();
    for &(krate, _) in CRATE_EDGES {
        let text = std::fs::read_to_string(crates_dir().join(krate).join("Cargo.toml")).unwrap();
        let manifest: toml::Table = toml::from_str(&text).unwrap();
        if let Some(deps) = manifest.get("dependencies").and_then(toml::Value::as_table) {
            for (name, spec) in deps {
                if name.starts_with("tree-sitter-") {
                    assert_eq!(krate, "syntax", "{name} belongs to the grammar registry");
                    assert_eq!(
                        spec.get("optional").and_then(toml::Value::as_bool),
                        Some(true),
                        "{name}"
                    );
                }
                if matches!(
                    name.as_str(),
                    "octocode-syntax" | "octocode-lsp" | "octocode-native"
                ) {
                    assert_eq!(
                        spec.get("default-features").and_then(toml::Value::as_bool),
                        Some(false),
                        "{krate} enables defaults on {name}"
                    );
                    assert!(
                        spec.get("features").is_none(),
                        "{krate} hardwires features on {name}"
                    );
                }
            }
        }
        if matches!(krate, "cli" | "runtime" | "syntax") {
            let grammars: BTreeSet<_> = manifest["features"]
                .as_table()
                .unwrap()
                .keys()
                .filter(|name| name.starts_with("tree-sitter-"))
                .cloned()
                .collect();
            exposed.insert(krate, grammars);
        }
    }
    assert!(!exposed["syntax"].is_empty());
    assert_eq!(exposed["syntax"], exposed["runtime"]);
    assert_eq!(exposed["runtime"], exposed["cli"]);
}

#[test]
fn workspace_crate_edges_are_the_declared_ones() {
    for (krate, allowed) in CRATE_EDGES {
        let found = workspace_dependencies(krate);
        let allowed = allowed.iter().map(|name| (*name).to_owned()).collect();
        assert_eq!(
            found, allowed,
            "`{krate}` depends on other workspace crates"
        );
    }
    let members = std::fs::read_dir(crates_dir())
        .expect("read crates/")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<BTreeSet<_>>();
    let declared = CRATE_EDGES
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect::<BTreeSet<_>>();
    assert_eq!(members, declared, "a crate is missing from CRATE_EDGES");
}

/// `ARCHITECTURE.md` states the crate edges in one sentence (`a` → `b`, `c`;
/// leaves named without an arrow); it lists exactly `CRATE_EDGES`.
#[test]
fn architecture_doc_lists_the_declared_crate_edges() {
    let doc = std::fs::read_to_string(crates_dir().join("../ARCHITECTURE.md")).expect("read doc");
    let line = doc
        .lines()
        .find(|line| line.contains("`CRATE_EDGES`):"))
        .expect("the crate-edge sentence");
    let names = |text: &str| -> BTreeSet<String> {
        text.split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    };
    let mut documented = BTreeMap::new();
    for part in line.split_once("):").expect("edge list").1.split(';') {
        match part.split_once('→') {
            Some((krate, edges)) => {
                let krate = names(krate).into_iter().next().expect("crate name");
                documented.insert(krate, names(edges));
            }
            None => documented.extend(names(part).into_iter().map(|leaf| (leaf, BTreeSet::new()))),
        }
    }
    let declared = CRATE_EDGES
        .iter()
        .map(|(krate, edges)| {
            let edges = edges.iter().map(|name| (*name).to_owned()).collect();
            ((*krate).to_owned(), edges)
        })
        .collect::<BTreeMap<_, BTreeSet<_>>>();
    assert_eq!(
        documented, declared,
        "ARCHITECTURE.md crate edges differ from CRATE_EDGES"
    );
}

#[test]
fn workspace_crate_edges_form_no_cycle() {
    let position: BTreeMap<&str, usize> = CRATE_EDGES
        .iter()
        .enumerate()
        .map(|(at, (name, _))| (*name, at))
        .collect();
    for (krate, allowed) in CRATE_EDGES {
        for dependency in *allowed {
            assert!(
                position[dependency] < position[krate],
                "`{krate}` -> `{dependency}` points up the declared order"
            );
        }
    }
}

/// Files of `response/` that may name a `ToolId` variant in production code,
/// each with its reason. The stage is shared: any other tool-specific branch
/// belongs to the tool and reaches the stage through its output.
const TOOL_AWARE_RESPONSE_FILES: &[(&str, &str)] = &[(
    "result/error.rs",
    "missing_path_lead: the one structureSearch tree lead every local tool gives a missing path",
)];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn response_names_no_tool_outside_its_allowlist() {
    let response = Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime-base/src/response");
    let pattern = regex::Regex::new(r"\bToolId::[A-Z][a-z]\w*").expect("static pattern");
    let mut files = Vec::new();
    rust_files(&response, &mut files);
    let mut offenders = Vec::new();
    for file in files {
        let shown = file
            .strip_prefix(&response)
            .expect("under response")
            .to_string_lossy()
            .replace('\\', "/");
        if shown.contains("test")
            || TOOL_AWARE_RESPONSE_FILES
                .iter()
                .any(|(name, _)| *name == shown)
        {
            continue;
        }
        let source = std::fs::read_to_string(&file).expect("read source");
        let code = code_only(&production_text(&source));
        if let Some(hit) = pattern.find(&code) {
            offenders.push(format!("{shown}: {}", hit.as_str()));
        }
    }
    assert!(
        offenders.is_empty(),
        "tool knowledge in response/: {offenders:?}"
    );
}

#[test]
fn every_allowlisted_response_file_still_names_a_tool() {
    let response = Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime-base/src/response");
    let pattern = regex::Regex::new(r"\bToolId::[A-Z][a-z]\w*").expect("static pattern");
    for (name, _) in TOOL_AWARE_RESPONSE_FILES {
        let source = std::fs::read_to_string(response.join(name)).expect("allowlisted file exists");
        let code = code_only(&production_text(&source));
        assert!(
            pattern.is_match(&code),
            "{name} no longer needs its allowlist entry"
        );
    }
}

/// Every unit-test module in production `crates/*/src/**/*.rs` sits in its own
/// `tests.rs` file (`#[cfg(test)] mod tests;`), never as an inline
/// `#[cfg(test)] mod tests { ... }` block inside a production module.
#[test]
fn production_modules_declare_sibling_test_files_not_inline_test_blocks() {
    let inline = regex::Regex::new(r"(?s)#\[cfg\(test\)\]\s*mod\s+tests\s*\{").expect("pattern");
    let mut offenders = Vec::new();
    for (krate, _) in CRATE_EDGES {
        let src = crates_dir().join(krate).join("src");
        if !src.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        for file in files {
            let shown = file
                .strip_prefix(crates_dir())
                .expect("under crates/")
                .to_string_lossy()
                .replace('\\', "/");
            if shown.contains("/tests/")
                || shown.contains("_tests/")
                || shown.ends_with("/tests.rs")
                || shown.ends_with("_tests.rs")
            {
                continue;
            }
            let source = std::fs::read_to_string(&file).expect("read source");
            let stripped = code_only(&source);
            if inline.is_match(&stripped) {
                offenders.push(shown);
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "inline `#[cfg(test)] mod tests {{ ... }}` in production modules (move to sibling `tests.rs`): {offenders:?}"
    );
}

/// Every direct dependency declared in `crates/*/Cargo.toml` (normal, build,
/// dev, and target-specific) must be documented in that crate's section of
/// `docs/DEPENDENCY_AUDIT.md`.
#[test]
fn dependency_audit_doc_lists_every_manifest_dependency() {
    let audit = std::fs::read_to_string(crates_dir().join("../docs/DEPENDENCY_AUDIT.md"))
        .expect("read docs/DEPENDENCY_AUDIT.md");
    let mut sections: BTreeMap<String, String> = BTreeMap::new();
    for part in audit.split("\n## ").skip(1) {
        let first_line = part.lines().next().unwrap_or("");
        if let Some((_, rest)) = first_line.split_once("`crates/")
            && let Some((dir, _)) = rest.split_once('`')
        {
            sections.insert(dir.to_owned(), part.to_owned());
        } else if first_line.starts_with("Other crates") {
            let mut cur_dir: Option<String> = None;
            for line in part.lines().skip(1) {
                if let Some(rest) = line.strip_prefix("- `octocode-")
                    && let Some((suffix, _)) = rest.split_once('`')
                {
                    let dir = if suffix == "native" {
                        "runtime".to_owned()
                    } else {
                        suffix.to_owned()
                    };
                    cur_dir = Some(dir);
                } else if line.starts_with("## ") {
                    break;
                }
                if let Some(dir) = &cur_dir {
                    let entry = sections.entry(dir.clone()).or_default();
                    entry.push_str(line);
                    entry.push('\n');
                }
            }
        }
    }

    let mut missing = Vec::new();
    for (krate, _) in CRATE_EDGES {
        let sec = sections
            .get(*krate)
            .unwrap_or_else(|| panic!("`{krate}` has no section in docs/DEPENDENCY_AUDIT.md"));
        let text = std::fs::read_to_string(crates_dir().join(krate).join("Cargo.toml"))
            .expect("read Cargo.toml");
        let manifest: toml::Value = toml::from_str(&text).expect("manifest parses");
        let mut dep_tables = vec![
            manifest.get("dependencies"),
            manifest.get("dev-dependencies"),
            manifest.get("build-dependencies"),
        ];
        if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
            for target in targets.values() {
                dep_tables.push(target.get("dependencies"));
                dep_tables.push(target.get("dev-dependencies"));
                dep_tables.push(target.get("build-dependencies"));
            }
        }
        for dep in dep_tables
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
            .flat_map(toml::map::Map::keys)
        {
            let spelled = format!("`{dep}`");
            let grammar_shorthand = dep
                .strip_prefix("tree-sitter-")
                .is_some_and(|lang| sec.contains(&format!("`-{lang}`")));
            if !sec.contains(&spelled) && !grammar_shorthand {
                missing.push(format!("{krate}: `{dep}`"));
            }
        }
    }
    missing.sort();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "dependencies missing from their crate section in docs/DEPENDENCY_AUDIT.md: {missing:?}"
    );
}

/// Every tool-name string literal in `runtime-base/src/contracts/validate/`
/// names a live `ToolId`, preventing stale hardcoded tool names in validation
/// and repair diagnostics, and no `validate/messages*` file exceeds 1,100 lines.
#[test]
fn validate_tool_literals_match_canonical_tool_ids_and_messages_stay_bounded() {
    let validate_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime-base/src/contracts/validate");
    let tool_like = regex::Regex::new(
        r"^((gh|local|lsp|structure|graph|artifact|security)[A-Z][A-Za-z]*|clasify[A-Za-z]*)$",
    )
    .expect("tool-literal pattern");
    let mut files = Vec::new();
    rust_files(&validate_dir, &mut files);
    files.sort();

    let mut seen_canonical = 0usize;
    let mut stale_literals = Vec::new();
    let mut oversized_messages = Vec::new();

    for file in files {
        let shown = file
            .strip_prefix(&validate_dir)
            .expect("under validate/")
            .to_string_lossy()
            .replace('\\', "/");
        let source = std::fs::read_to_string(&file).expect("read validate source");
        if shown.starts_with("messages") {
            let line_count = source.lines().count();
            if line_count > 1_100 {
                oversized_messages.push(format!("{shown} ({line_count} lines)"));
            }
        }
        if shown.contains("test") {
            continue;
        }
        let prod = production_text(&source);
        let bytes = prod.as_bytes();
        let mut at = 0usize;
        while at < bytes.len() {
            let end = skip_token(bytes, at);
            if bytes[at] == b'"' && end >= at + 2 {
                let literal = &prod[at + 1..end - 1];
                if tool_like.is_match(literal) {
                    if octocode_runtime_base::id::ToolId::from_name(literal).is_some() {
                        seen_canonical += 1;
                    } else {
                        let line = prod[..at].bytes().filter(|b| *b == b'\n').count() + 1;
                        stale_literals.push(format!("{shown}:{line}: \"{literal}\""));
                    }
                }
            }
            at = end.max(at + 1);
        }
    }

    assert!(
        oversized_messages.is_empty(),
        "validate/messages modules exceed 1,100-line ceiling: {oversized_messages:?}"
    );
    assert!(
        seen_canonical > 0,
        "expected validate/ production modules to exercise canonical ToolId literals"
    );
    assert!(
        stale_literals.is_empty(),
        "stale or non-canonical tool-name string literals in validate/: {stale_literals:?}"
    );
}
