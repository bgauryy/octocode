//! TypeScript build output: the declaration files a package's tsconfig emits
//! to its `outDir` (or `declarationDir`), and the sources under its `rootDir`
//! they were compiled from.
//!
//! A workspace package imported by name resolves, through its `exports` or
//! `types`, to that output, so a language server binds an importer's name to
//! the emitted declaration: a different declaration from the anchor's source.
//! Without a `declarationMap` the server never maps it back, so this does:
//! `<outDir>/<rel>.d.ts` was compiled from `<rootDir>/<rel>.ts` (or `.tsx`;
//! `.d.mts` and `.d.cts` from `.mts` and `.cts`).
//!
//! Shares JSONC parsing and `extends` resolution (`./`, `../`, arrays,
//! `node_modules` packages, `${configDir}`) with [`super::aliases::config`],
//! detects `extends` cycles via canonical path sets (with no fixed depth or
//! ancestor cutoff), and caches parsed emit options per `(path, SourceStamp)`
//! in [`PageMemo`].

use super::aliases::config::{parse_jsonc, read_config_text, resolve_extends};
use crate::page_memo::PageMemo;
use octocode_engine::stamp::{SourceStamp, settle_clock};
use octocode_engine::text::lexical;
use octocode_runtime_base::policy::path::PathPolicy;
use octocode_runtime_base::security::ContentSecurity;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Config files that govern a TypeScript or JavaScript project, first; a
/// project named for its build (`tsc -p tsconfig.types.json`) is
/// `<one of them>.<name>.json` beside them.
const CONFIG_NAMES: [&str; 2] = ["tsconfig.json", "jsconfig.json"];

/// Parsed emit fields of one single config file (before `extends` merging),
/// retained as raw strings so `${configDir}` resolves against whichever leaf
/// config inherits them.
#[derive(Clone, Debug, Default)]
struct ParsedConfig {
    extends: Vec<String>,
    declaration_dir: Option<String>,
    out_dir: Option<String>,
    root_dir: Option<String>,
    include_patterns: Vec<String>,
}

impl ParsedConfig {
    fn heap_bytes(&self) -> usize {
        self.extends
            .iter()
            .map(|item| item.capacity() + size_of::<String>())
            .sum::<usize>()
            + self.declaration_dir.as_ref().map_or(0, String::capacity)
            + self.out_dir.as_ref().map_or(0, String::capacity)
            + self.root_dir.as_ref().map_or(0, String::capacity)
            + self
                .include_patterns
                .iter()
                .map(|item| item.capacity() + size_of::<String>())
                .sum::<usize>()
    }
}

#[derive(Clone)]
struct StampedConfig {
    stamp: SourceStamp,
    parsed: Option<Arc<ParsedConfig>>,
}

/// Settled-stamp cache of single-file `tsconfig`/`jsconfig` parses under `MEMORY`.
static TSCONFIG_EMIT: PageMemo<StampedConfig> = PageMemo::reusable();

/// One package's declaration output and the source directory it mirrors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildOutput {
    /// Canonical directory the declarations are emitted to.
    out_dir: PathBuf,
    /// Canonical directory the emitted tree mirrors.
    root_dir: PathBuf,
}

/// Effective emit options of one config after its `extends` chain.
#[derive(Default)]
struct ResolvedEmit {
    out_dir: Option<PathBuf>,
    root_dir: Option<PathBuf>,
    /// The literal leading directories of `include` and `files`: where the
    /// compiler's own common source directory lies when `rootDir` is unset.
    include_roots: Vec<PathBuf>,
}

impl BuildOutput {
    /// The output of the package compiling source `file` (canonical): the
    /// nearest config above it that emits to an `outDir` and whose `rootDir`
    /// holds the file. The walk stops at the package root (the first
    /// directory holding a `package.json`) or the workspace boundary.
    #[must_use]
    pub fn of_source(file: &Path, policy: &PathPolicy) -> Option<Self> {
        if is_declaration_file(file) {
            return None;
        }
        let in_workspace = policy.workspace_relative(file).is_some();
        for directory in file.ancestors().skip(1) {
            if let Some(output) = Self::in_directory(directory, policy).find(|output| {
                file.starts_with(&output.root_dir) && !file.starts_with(&output.out_dir)
            }) {
                return Some(output);
            }
            if directory.join("package.json").is_file()
                || (in_workspace && policy.workspace_relative(directory).as_deref() == Some("."))
            {
                return None;
            }
        }
        None
    }

    /// The output declaration `file` (canonical) belongs to: the nearest
    /// config above it whose `outDir` holds it, stopping at the workspace
    /// boundary when inside one.
    #[must_use]
    pub fn containing(file: &Path, policy: &PathPolicy) -> Option<Self> {
        if !is_declaration_file(file) {
            return None;
        }
        let in_workspace = policy.workspace_relative(file).is_some();
        for directory in file.ancestors().skip(1) {
            if let Some(output) =
                Self::in_directory(directory, policy).find(|output| output.holds(file))
            {
                return Some(output);
            }
            if in_workspace && policy.workspace_relative(directory).as_deref() == Some(".") {
                return None;
            }
        }
        None
    }

    /// The outputs the configs in `directory` emit ([`configs_in`]), each
    /// that names an `outDir`, in that order.
    fn in_directory<'a>(
        directory: &'a Path,
        policy: &'a PathPolicy,
    ) -> impl Iterator<Item = Self> + 'a {
        configs_in(directory)
            .into_iter()
            .filter_map(move |config| Self::of_config(&config, directory, policy))
    }

    /// The output `config` (in `directory`) emits, when it names an `outDir`.
    fn of_config(config: &Path, directory: &Path, policy: &PathPolicy) -> Option<Self> {
        let mut visited = HashSet::new();
        let options = resolve_options(config, directory, policy, &mut visited)?;
        let out_dir = options.out_dir?;
        let root_dir = options
            .root_dir
            .or_else(|| common_root(&options.include_roots))
            .unwrap_or_else(|| directory.to_path_buf());
        let canonical = |path: PathBuf| std::fs::canonicalize(&path).unwrap_or(path);
        let (out_dir, root_dir) = (canonical(out_dir), canonical(root_dir));
        (out_dir != root_dir).then_some(Self { out_dir, root_dir })
    }

    /// Whether `file` (canonical) is a declaration file of this output.
    #[must_use]
    pub fn holds(&self, file: &Path) -> bool {
        is_declaration_file(file) && file.starts_with(&self.out_dir)
    }

    /// The existing source (canonical) a declaration `file` of this output
    /// was compiled from; `None` for a file outside the output or a source
    /// that no longer exists.
    #[must_use]
    pub fn source_of(&self, file: &Path) -> Option<PathBuf> {
        if !self.holds(file) {
            return None;
        }
        let relative = file.strip_prefix(&self.out_dir).ok()?.to_str()?;
        let (stem, sources): (&str, &[&str]) = if let Some(stem) = relative.strip_suffix(".d.mts") {
            (stem, &["mts"])
        } else if let Some(stem) = relative.strip_suffix(".d.cts") {
            (stem, &["cts"])
        } else {
            (relative.strip_suffix(".d.ts")?, &["ts", "tsx"])
        };
        sources
            .iter()
            .map(|extension| self.root_dir.join(format!("{stem}.{extension}")))
            .find(|source| source.is_file())
            .map(|source| std::fs::canonicalize(&source).unwrap_or(source))
    }
}

/// `.d.ts`, `.d.mts` or `.d.cts`.
#[must_use]
pub fn is_declaration_file(file: &Path) -> bool {
    file.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            [".d.ts", ".d.mts", ".d.cts"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
        })
}

/// The project configs in `directory`: `tsconfig.json` and `jsconfig.json`,
/// then each `tsconfig.<name>.json` or `jsconfig.<name>.json` in name order.
/// A package can emit its declarations from such a build config while its
/// `tsconfig.json` only type-checks (`noEmit`).
fn configs_in(directory: &Path) -> Vec<PathBuf> {
    let mut configs = CONFIG_NAMES
        .iter()
        .map(|name| directory.join(name))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    let mut named = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    CONFIG_NAMES.iter().any(|config| {
                        config.strip_suffix(".json").is_some_and(|stem| {
                            name.strip_prefix(stem)
                                .and_then(|rest| rest.strip_prefix('.'))
                                .and_then(|rest| rest.strip_suffix(".json"))
                                .is_some_and(|middle| !middle.is_empty())
                        })
                    })
                })
                && path.is_file()
        })
        .collect::<Vec<_>>();
    named.sort();
    configs.extend(named);
    configs
}

fn read_single_config(config: &Path, policy: &PathPolicy) -> Option<Arc<ParsedConfig>> {
    let validated = policy.validate_read(config).ok()?;
    let canonical = &validated.canonical;
    let key = canonical.to_string_lossy().into_owned();
    let meta = std::fs::metadata(canonical).ok()?;
    if let Some(stamp) = SourceStamp::of(&meta)
        && let Some(cached) = TSCONFIG_EMIT.get(&key, "", |hit| {
            (hit.stamp == stamp).then(|| hit.parsed.clone())
        })
        && let Some(hit) = cached
    {
        return hit;
    }
    let settled = SourceStamp::settled(&meta, settle_clock());
    let parsed = read_config_text(policy, &ContentSecurity::new(), canonical)
        .and_then(|text| parse_jsonc(&text))
        .map(|value| Arc::new(parse_fields(&value)));
    if let Some(stamp) = settled {
        let bytes = key.capacity()
            + size_of::<StampedConfig>()
            + parsed.as_deref().map_or(0, ParsedConfig::heap_bytes);
        TSCONFIG_EMIT.put(
            key,
            String::new(),
            bytes,
            StampedConfig {
                stamp,
                parsed: parsed.clone(),
            },
        );
    }
    parsed
}

fn parse_fields(value: &Value) -> ParsedConfig {
    let extends = match value.get("extends") {
        Some(Value::String(one)) => vec![one.clone()],
        Some(Value::Array(many)) => many
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    };
    let compiler = value.get("compilerOptions");
    let string_opt = |key: &str| {
        compiler
            .and_then(|options| options.get(key))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let include_patterns = ["include", "files"]
        .iter()
        .filter_map(|key| value.get(*key).and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    ParsedConfig {
        extends,
        declaration_dir: string_opt("declarationDir"),
        out_dir: string_opt("outDir"),
        root_dir: string_opt("rootDir"),
        include_patterns,
    }
}

/// Expand TypeScript 5.5 `${configDir}` against `leaf_dir`, else resolve
/// relative to the declaring config's own `declaring_dir`.
fn resolve_option_path(raw: &str, declaring_dir: &Path, leaf_dir: &Path) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("${configDir}") {
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        if rest.is_empty() {
            lexical(leaf_dir)
        } else {
            lexical(&leaf_dir.join(rest))
        }
    } else {
        lexical(&declaring_dir.join(raw))
    }
}

/// Effective emit options of `config`, merging its `extends` chain without a
/// fixed depth cap while terminating cycles via canonical path tracking.
fn resolve_options(
    config: &Path,
    leaf_dir: &Path,
    policy: &PathPolicy,
    visited: &mut HashSet<PathBuf>,
) -> Option<ResolvedEmit> {
    let canonical = std::fs::canonicalize(config).unwrap_or_else(|_| config.to_path_buf());
    if !visited.insert(canonical.clone()) {
        return None;
    }
    let parsed = read_single_config(&canonical, policy);
    let Some(parsed) = parsed else {
        visited.remove(&canonical);
        return None;
    };
    let directory = canonical.parent().unwrap_or(leaf_dir);
    let mut resolved = ResolvedEmit::default();
    for base in &parsed.extends {
        let expanded = if let Some(rest) = base.strip_prefix("${configDir}") {
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            format!("{}/{rest}", leaf_dir.display())
        } else {
            base.clone()
        };
        let Some(base_path) = resolve_extends(directory, &expanded) else {
            continue;
        };
        if let Some(parent) = resolve_options(&base_path, leaf_dir, policy, visited) {
            if parent.out_dir.is_some() {
                resolved.out_dir = parent.out_dir;
            }
            if parent.root_dir.is_some() {
                resolved.root_dir = parent.root_dir;
            }
            if !parent.include_roots.is_empty() {
                resolved.include_roots = parent.include_roots;
            }
        }
    }
    visited.remove(&canonical);

    if let Some(out) = parsed
        .declaration_dir
        .as_deref()
        .or(parsed.out_dir.as_deref())
    {
        resolved.out_dir = Some(resolve_option_path(out, directory, leaf_dir));
    }
    if let Some(root) = parsed.root_dir.as_deref() {
        resolved.root_dir = Some(resolve_option_path(root, directory, leaf_dir));
    }
    if !parsed.include_patterns.is_empty() {
        resolved.include_roots = parsed
            .include_patterns
            .iter()
            .map(|pattern| {
                if let Some(rest) = pattern.strip_prefix("${configDir}/") {
                    literal_root(leaf_dir, rest)
                } else if pattern == "${configDir}" {
                    lexical(leaf_dir)
                } else {
                    literal_root(directory, pattern)
                }
            })
            .collect();
    }
    Some(resolved)
}

/// The literal directories `pattern` starts with (`src/**/*` → `src`).
fn literal_root(directory: &Path, pattern: &str) -> PathBuf {
    let mut root = directory.to_path_buf();
    let parts = pattern
        .trim_start_matches("./")
        .split('/')
        .collect::<Vec<_>>();
    for (index, part) in parts.iter().enumerate() {
        let last = index + 1 == parts.len();
        if part.contains(['*', '?', '{', '[']) || (last && part.contains('.')) {
            break;
        }
        root.push(part);
    }
    lexical(&root)
}

/// The deepest directory every one of `roots` lies under.
fn common_root(roots: &[PathBuf]) -> Option<PathBuf> {
    let (first, rest) = roots.split_first()?;
    let mut common = first.clone();
    for root in rest {
        while !root.starts_with(&common) {
            if !common.pop() {
                return None;
            }
        }
    }
    Some(common)
}
