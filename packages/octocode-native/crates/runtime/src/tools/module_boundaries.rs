//! Module-boundary guards the crate graph cannot express, one crate at a time.
//!
//! [`tool_edges`] keeps the tool crates apart inside each crate: in
//! `octocode-tools-shared` a module reaches only modules of a lower layer, so
//! the shared modules form no cycle; in a tool family crate a tool reaches no
//! other tool. The crate graph (`tests/architecture_guards.rs` `CRATE_EDGES`)
//! keeps one family from another, tools-shared from every tool, and every tool
//! from the runtime.
//!
//! The guard resolves every path the production code of each module names
//! (test files and `#[cfg(test)]` items are skipped: tests may drive several
//! modules together): `use` trees with groups, `self`, `super` and aliases,
//! and inline `crate::`/`super::`/bound paths.
//!
//! The same scanner keeps each crate's top-level modules layered
//! ([`LAYERS`] for this crate, [`BASE_LAYERS`] for `octocode-runtime-base`,
//! [`ENGINE_LAYERS`] for `octocode-engine`, [`SYNTAX_LAYERS`] for
//! `octocode-syntax`), and the areas inside `octocode-runtime-base`'s
//! `contracts` ([`CONTRACT_LAYERS`]): production code of a module never
//! names a module of a higher layer, so the lower layers stay separable from
//! the ones that drive them.
//!
//! The CLI's files are held to a loop size instead of an order
//! ([`MAX_CLI_LOOP`]): a command's parent file and its parts may name each
//! other, but a loop never spreads over several commands.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod scanner;
mod tool_edges;

use scanner::{module_of, named_paths};

/// The crate's top-level production modules, lowest layer first. A module
/// imports only its own layer's lower neighbours and below; a new top-level
/// module is placed here. The tools are crates of their own below this one.
const LAYERS: &[&[&str]] = &[&["build_identity"], &["runtime"]];

/// `octocode-runtime-base`'s top-level modules, lowest layer first: the
/// identifiers and numbers, the contracts, policy, configuration and security,
/// the request kernel (`execution`), response shaping and retained work. The
/// providers are a crate of their own above it (`octocode-providers`).
const BASE_LAYERS: &[&[&str]] = &[
    &[
        "civil_date",
        "digest",
        "id",
        "json_pointer",
        "num",
        "private_file",
        "process_status",
    ],
    &["content", "contracts"],
    &["policy"],
    &["config", "security"],
    &["execution"],
    &["response"],
    &["cache"],
];

/// The areas inside `octocode-runtime-base`'s `contracts`, lowest layer
/// first: the issue type and word tables, the facts read from the embedded
/// schemas, what is built on those facts, the one-text query form, then the
/// reading of a request (`normalize`, `validate`) and its preparation.
///
/// `normalize` and `validate` share a layer because they call each other by
/// design: `normalize` asks `validate` whether a repaired row is one the
/// tool takes, and `validate` normalizes the row it tries. `output_fields`
/// is above them: it checks the results it describes.
///
/// A name `contracts.rs` re-exports counts as the area it comes from. An
/// item `contracts.rs` defines itself (`prepare_rows`) is not followed into
/// the areas its body calls.
const CONTRACT_LAYERS: &[&[&str]] = &[
    &[
        "foreign_words",
        "generated",
        "issue",
        "listing_roles",
        "query_limits",
    ],
    &["schema_facts"],
    &[
        "envelope",
        "field_effects",
        "instructions",
        "private_state",
        "rg_command",
        "security",
        "shared_scope",
    ],
    &["text_query"],
    &["normalize", "validate"],
    &["output_fields", "prepare"],
];

/// The most files of `octocode-cli`'s `cli` module one import loop may hold:
/// a command's file and the parts it is split into.
const MAX_CLI_LOOP: usize = 5;

/// `octocode-engine`'s top-level modules, lowest layer first: shared
/// vocabulary and text below the DTOs (`types`), the DTOs below the graph-fact
/// model and the processes, and all of them below the text search. Redaction is
/// its own crate (`octocode-security`), below this one; the parse engines are
/// `octocode-syntax`, above it ([`SYNTAX_LAYERS`]).
const ENGINE_LAYERS: &[&[&str]] = &[
    &[
        "contain",
        "cpu",
        "deep_stack",
        "host",
        "json_size",
        "memory",
        "num",
        "process_env",
        "scan_budget",
        "stamp",
        "symbol_kind",
    ],
    &["digest"],
    &["text"],
    &["error", "graph"],
    &["process", "types"],
    &["search"],
];

/// `octocode-syntax`'s top-level modules, lowest layer first: which grammar
/// parses a source below the parses (`signatures`), the parses below the
/// compact view (`minify`), and both below the structural matching and fact
/// scans that compose them.
const SYNTAX_LAYERS: &[&[&str]] = &[
    &["grammar"],
    &["signatures"],
    // Compact views read comments and strings from the grammars' parses.
    &["minify"],
    &["fact_scan", "structural"],
];

/// Whether `path` is mounted only for tests: it, or a module above it, is
/// declared `mod <name>;` under `#[cfg(test)]`.
fn mounted_for_tests(src: &Path, path: &Path) -> bool {
    // `a/b.rs` is module `b`, declared in `a.rs` (in `lib.rs` at the root).
    let (Some(name), Some(dir)) = (
        path.file_stem().and_then(|name| name.to_str()),
        path.parent(),
    ) else {
        return false;
    };
    let parent = if dir == src {
        src.join("lib.rs")
    } else {
        dir.with_extension("rs")
    };
    let Ok(text) = std::fs::read_to_string(&parent) else {
        return false;
    };
    let declaration = format!("mod {name};");
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let gated = lines.iter().enumerate().any(|(at, line)| {
        line.ends_with(&declaration)
            && lines[..at]
                .iter()
                .rev()
                .find(|line| !line.is_empty())
                .is_some_and(|line| line.starts_with("#[cfg(") && line.contains("test"))
    });
    gated || (dir != src && mounted_for_tests(src, &parent))
}

fn layer_of(layers: &[&[&str]], module: &str) -> Option<usize> {
    layers.iter().position(|layer| layer.contains(&module))
}

fn is_test_file(path: &Path) -> bool {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    stem == "tests"
        || stem == "test_support"
        || stem.ends_with("_tests")
        || path.components().any(|part| {
            let part = part.as_os_str().to_str().unwrap_or("");
            part == "tests" || part == "test_support" || part.ends_with("_tests")
        })
}

/// Every production `.rs` file under `path`, sorted.
pub(super) fn rust_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        if path.extension().is_some_and(|ext| ext == "rs") && !is_test_file(path) {
            out.push(path.to_owned());
        }
        return;
    }
    let mut entries: Vec<_> = std::fs::read_dir(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for entry in entries {
        rust_files(&entry, out);
    }
}

/// The production files of module `name` under `dir`: its `name.rs` and
/// everything under `name/`.
fn module_files(dir: &Path, name: &str, out: &mut Vec<PathBuf>) {
    for root in [dir.join(format!("{name}.rs")), dir.join(name)] {
        if root.exists() {
            rust_files(&root, out);
        }
    }
}

/// The production code of the source file `path`: no comments, literals or
/// test-only items.
fn production_code(path: &Path) -> String {
    let source = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    octocode_runtime_base::test_support::code_only(
        &octocode_runtime_base::test_support::production_text(&source),
    )
}

/// Every import in `src`'s production code from a top-level module into a
/// module of a higher layer of `layers`.
fn upward_imports(src: &Path, layers: &[&[&str]]) -> Vec<String> {
    upward_imports_in(src, None, layers)
}

/// [`upward_imports`] between the modules directly inside `parent`, or the
/// crate's top-level ones. A name `parent`'s own file re-exports counts as
/// the module it comes from.
fn upward_imports_in(src: &Path, parent: Option<&str>, layers: &[&[&str]]) -> Vec<String> {
    let dir = parent.map_or_else(|| src.to_owned(), |parent| src.join(parent));
    let reexports: BTreeMap<String, String> = parent
        .map(|parent| production_code(&src.join(parent).with_extension("rs")))
        .map(|code| named_paths(&code, &[]))
        .unwrap_or_default()
        .into_iter()
        .filter(|path| path.len() > 1 && layer_of(layers, &path[0]).is_some())
        .filter_map(|path| Some((path.last()?.clone(), path[0].clone())))
        .collect();
    let mut violations = Vec::new();
    let mut tops: Vec<String> = std::fs::read_dir(&dir)
        .expect("read src/")
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() && path.extension().is_none_or(|ext| ext != "rs") {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_owned();
            (name != "lib" && !mounted_for_tests(src, &path)).then_some(name)
        })
        .collect();
    tops.sort();
    tops.dedup();
    for top in &tops {
        let layer = layer_of(layers, top)
            .unwrap_or_else(|| panic!("{}/{top} is in no layer: place it there", dir.display()));
        let mut files = Vec::new();
        module_files(&dir, top, &mut files);
        for path in files {
            if mounted_for_tests(src, &path) {
                continue;
            }
            for named in named_paths(&production_code(&path), &module_of(src, &path)) {
                let inside = match parent {
                    Some(parent) if named.first().is_none_or(|first| first != parent) => continue,
                    Some(_) => &named[1..],
                    None => &named[..],
                };
                let Some(imported) = inside.first() else {
                    continue;
                };
                let imported = reexports
                    .get(imported)
                    .filter(|_| layer_of(layers, imported).is_none())
                    .unwrap_or(imported);
                if let Some(above) = layer_of(layers, imported).filter(|above| *above > layer) {
                    let shown = path
                        .strip_prefix(src)
                        .unwrap_or(&path)
                        .display()
                        .to_string();
                    violations.push(format!(
                        "{shown} ({top}, layer {layer}) -> {imported} (layer {above})"
                    ));
                }
            }
        }
    }
    violations.sort();
    violations.dedup();
    violations
}

/// Which production files of `src`'s module `root` name which others, by
/// module path. A name a file only re-exports leads to the file it comes
/// from as well.
fn file_imports(src: &Path, root: &str) -> BTreeMap<Vec<String>, BTreeSet<Vec<String>>> {
    let mut files = Vec::new();
    module_files(src, root, &mut files);
    files.retain(|path| !mounted_for_tests(src, path));
    let modules: BTreeSet<Vec<String>> = files.iter().map(|path| module_of(src, path)).collect();
    let named: BTreeMap<Vec<String>, Vec<Vec<String>>> = files
        .iter()
        .map(|path| {
            let module = module_of(src, path);
            // A file names its child modules without a `use`: bind them for
            // the reader, then drop those bindings from what it found. A
            // `mod` declaration alone is no import.
            let children: Vec<&str> = modules
                .iter()
                .filter(|other| other.len() == module.len() + 1 && other.starts_with(&module))
                .filter_map(|other| other.last().map(String::as_str))
                .collect();
            let code = format!(
                "use self::{{{}}};\n{}",
                children.join(", "),
                production_code(path)
            );
            let paths = named_paths(&code, &module);
            (module, paths.into_iter().skip(children.len()).collect())
        })
        .collect();
    let file_of = |path: &[String]| {
        (1..=path.len())
            .rev()
            .map(|len| path[..len].to_vec())
            .find(|module| modules.contains(module))
    };
    named
        .iter()
        .map(|(module, paths)| {
            let mut reached = BTreeSet::new();
            let mut seen = BTreeSet::new();
            let mut open: Vec<&Vec<String>> = paths.iter().collect();
            while let Some(path) = open.pop() {
                let Some(file) = file_of(path).filter(|_| seen.insert(path)) else {
                    continue;
                };
                if let Some(name) = path.get(file.len())
                    && file != *module
                {
                    open.extend(named[&file].iter().filter(|from| from.last() == Some(name)));
                }
                if file != *module {
                    reached.insert(file);
                }
            }
            (module.clone(), reached)
        })
        .collect()
}

/// The import loops of more than `limit` files, each as its files.
fn loops_over(
    limit: usize,
    imports: &BTreeMap<Vec<String>, BTreeSet<Vec<String>>>,
) -> BTreeSet<Vec<String>> {
    let reach: BTreeMap<&Vec<String>, BTreeSet<&Vec<String>>> = imports
        .keys()
        .map(|start| {
            let mut reached = BTreeSet::new();
            let mut open = vec![start];
            while let Some(file) = open.pop() {
                open.extend(imports[file].iter().filter(|next| reached.insert(*next)));
            }
            (start, reached)
        })
        .collect();
    reach
        .iter()
        .map(|(file, reached)| {
            reached
                .iter()
                .filter(|other| reach[*other].contains(file))
                .map(|other| other.join("/"))
                .collect::<Vec<_>>()
        })
        .filter(|files| files.len() > limit)
        .collect()
}

const UPWARD: &str = "a module imports a higher layer; move the shared piece down or pass it in through a trait the lower layer defines";

/// Production code never imports a higher layer: `id` and `num` below the
/// contracts, the request kernel (`execution`) below response shaping, and
/// response below retained work (`octocode-runtime-base`); the build identity
/// below the runtime engine that drives the tools.
#[test]
fn top_level_modules_import_only_lower_layers() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut violations = upward_imports(&crate_dir.join("src"), LAYERS);
    violations.extend(upward_imports(
        &crate_dir.join("../runtime-base/src"),
        BASE_LAYERS,
    ));
    assert!(
        violations.is_empty(),
        "{UPWARD}:\n  {}",
        violations.join("\n  ")
    );
}

/// The contract's areas are read in one direction: the facts and the issue
/// type below the query text, both below the reading of a request
/// ([`CONTRACT_LAYERS`]).
#[test]
fn contract_areas_import_only_lower_layers() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime-base/src");
    let violations = upward_imports_in(&base, Some("contracts"), CONTRACT_LAYERS);
    assert!(
        violations.is_empty(),
        "{UPWARD}:\n  {}",
        violations.join("\n  ")
    );
}

/// No import loop in the CLI holds more than [`MAX_CLI_LOOP`] files, so a
/// command can be changed without reading the others.
///
/// The reader sees the paths a file names, not every use: a method called on
/// another file's type, a name taken through a glob, and a name built by a
/// macro add no edge here, though `graphQuery` `cycles` with `uses` edges
/// may count them.
#[test]
fn cli_import_loops_stay_small() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cli/src");
    let loops = loops_over(MAX_CLI_LOOP, &file_imports(&src, "cli"));
    assert!(
        loops.is_empty(),
        "an import loop of more than {MAX_CLI_LOOP} files; move the piece they share into a file that imports none of them:\n  {}",
        loops
            .iter()
            .map(|files| format!("{} files: {}", files.len(), files.join(" ")))
            .collect::<Vec<_>>()
            .join("\n  ")
    );
}

/// The engine's and the parse engines' modules form no cycle: each imports
/// only its own and lower layers of [`ENGINE_LAYERS`] and [`SYNTAX_LAYERS`].
#[test]
fn engine_modules_import_only_lower_layers() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut violations = upward_imports(&crates.join("engine/src"), ENGINE_LAYERS);
    violations.extend(upward_imports(&crates.join("syntax/src"), SYNTAX_LAYERS));
    assert!(
        violations.is_empty(),
        "{UPWARD}:\n  {}",
        violations.join("\n  ")
    );
}

/// A tool's own file walk starts from `octocode_tools_shared::pruned_walk*`
/// (the default prune, credential stores and ignore policy every walk shares),
/// never a raw `ignore::WalkBuilder`: a prune rule changed there reaches every
/// walk. Only `octocode-tools-shared`'s `lib.rs` and `policy/` (in
/// `octocode-runtime-base`) build one. (The engine's own walks live in its
/// crate.)
#[test]
fn tool_walks_start_from_the_shared_pruned_walk() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crates directory");
    let builders = [
        crates.join("tools-shared/src/lib.rs"),
        crates.join("runtime-base/src/policy"),
    ];
    let raw = ["WalkBuilder", "::new("].concat();
    let mut violations = Vec::new();
    for src in octocode_runtime_base::test_support::runtime_crate_sources() {
        let mut files = Vec::new();
        rust_files(&src, &mut files);
        violations.extend(
            files
                .iter()
                .filter(|file| !builders.iter().any(|builder| file.starts_with(builder)))
                .filter(|file| !mounted_for_tests(&src, file))
                .filter(|file| std::fs::read_to_string(file).is_ok_and(|text| text.contains(&raw)))
                .map(|file| file.display().to_string()),
        );
    }
    assert!(
        violations.is_empty(),
        "start these walks from octocode_tools_shared::pruned_walk*:\n  {}",
        violations.join("\n  ")
    );
}
