//! `lsp-servers.json`: the user's own server entries, consulted before the
//! built-in routes (see [`super::catalog`]).

use super::catalog::spec_for_extension;
use super::invocation::{is_interpreter_eval_launch, resolve_server_invocation};
use super::types::LspDiscoveryOptions;
use crate::commands::is_rejected_shell;
use crate::types::{LspLanguageServerConfig, ServerSource};
use octocode_engine::stamp::{SourceStamp, settle_clock};
use octocode_io::memo::Memo;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Deserialize)]
struct UserServerSpec {
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(rename = "languageId")]
    language_id: String,
    #[serde(rename = "initializationOptions")]
    initialization_options: Option<Value>,
    /// Options merged over `initializationOptions` when the workspace is code
    /// Octocode fetched and the user trusts (`lsp.trustFetchedCode`): the
    /// server's light first load (no dependencies), as rust-analyzer's
    /// `cargo.noDeps` is the built-in one's.
    #[serde(rename = "fetchedInitializationOptions")]
    fetched_initialization_options: Option<Value>,
    /// Resident-memory cap for this server's process tree, in MiB; unset
    /// takes the host-derived default. `0` disables the cap.
    #[serde(rename = "maxMemoryMb")]
    max_memory_mb: Option<u32>,
    /// Extra environment variables for the server process.
    env: Option<HashMap<String, String>>,
    /// File or directory names that mark this language's project root: the
    /// nearest ancestor of a file holding one roots its server, within the
    /// file's repository. Unset, the built-in project rules decide.
    #[serde(rename = "rootMarkers", default)]
    root_markers: Vec<String>,
}

impl UserServerSpec {
    /// Entries with one launch share document-ID choices; a different server
    /// or configuration must not lend its choices to this client.
    fn same_launch(&self, other: &Self) -> bool {
        self.command == other.command
            && self.args == other.args
            && self.initialization_options == other.initialization_options
            && self.fetched_initialization_options == other.fetched_initialization_options
            && self.max_memory_mb == other.max_memory_mb
            && self.env == other.env
    }

    /// A launch no entry may use: a shell, or an interpreter told to evaluate
    /// its arguments.
    fn is_rejected_launch(&self) -> bool {
        is_rejected_shell(&self.command) || is_interpreter_eval_launch(&self.command, &self.args)
    }
}

/// The fields of one entry; any other is reported, never fatal.
const ENTRY_FIELDS: [&str; 8] = [
    "command",
    "args",
    "languageId",
    "initializationOptions",
    "fetchedInitializationOptions",
    "maxMemoryMb",
    "env",
    "rootMarkers",
];

/// One `lsp-servers.json`: the entries that can route, and what is wrong with
/// the rest, by extension (`None`: the whole file). A wrong entry costs only
/// itself. Messages name fields, never values: an `env` entry may hold a secret.
struct ParsedConfig {
    servers: HashMap<String, UserServerSpec>,
    problems: Vec<(Option<String>, String)>,
}

/// Stamp state of an `lsp-servers.json` path for memoized lookups (including
/// ENOENT negative caching).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfigFileStamp {
    Missing,
    File(SourceStamp),
    Symlink(SourceStamp, Option<SourceStamp>),
}

#[derive(Clone)]
struct CachedUserConfig {
    stamp: ConfigFileStamp,
    parsed: Option<Arc<ParsedConfig>>,
}

static USER_CONFIG_CACHE: Memo<PathBuf, CachedUserConfig> = super::route::reusable_config_memo();

fn parsed_config_weight(path: &Path, parsed: Option<&ParsedConfig>) -> usize {
    let parsed_bytes = parsed.map_or(0, |cfg| {
        std::mem::size_of::<ParsedConfig>()
            + cfg.servers.len() * (std::mem::size_of::<UserServerSpec>() + 64)
            + cfg
                .problems
                .iter()
                .map(|(ext, msg)| ext.as_ref().map_or(0, String::len) + msg.len() + 32)
                .sum::<usize>()
    });
    path.as_os_str().len() + std::mem::size_of::<CachedUserConfig>() + parsed_bytes
}

/// Load and parse `lsp-servers.json` at `path`, memoizing both parsed entries
/// and ENOENT misses validated by `symlink_metadata`. Unsettled recent writes
/// bypass caching so rapid edits are always observed.
fn load_user_config(path: &Path) -> Option<Arc<ParsedConfig>> {
    let key = path.to_path_buf();
    let now = settle_clock();
    let stamp = match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Some(ConfigFileStamp::Missing)
        }
        Err(_) => None,
        Ok(meta) if meta.file_type().is_symlink() => {
            SourceStamp::settled(&meta, now).and_then(|link| match std::fs::metadata(path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Some(ConfigFileStamp::Symlink(link, None))
                }
                Ok(target_meta) if target_meta.is_file() => SourceStamp::settled(&target_meta, now)
                    .map(|target| ConfigFileStamp::Symlink(link, Some(target))),
                _ => None,
            })
        }
        Ok(meta) if meta.file_type().is_file() => {
            SourceStamp::settled(&meta, now).map(ConfigFileStamp::File)
        }
        Ok(_) => None,
    };

    if let Some(stamp) = stamp
        && let Some(hit) = USER_CONFIG_CACHE.get(&key)
        && hit.value.stamp == stamp
    {
        if hit.age >= octocode_engine::memory::IDLE / 2 {
            USER_CONFIG_CACHE.touch(&key, octocode_engine::memory::IDLE);
        }
        return hit.value.parsed.clone();
    }

    if stamp == Some(ConfigFileStamp::Missing) {
        let weight = parsed_config_weight(path, None);
        USER_CONFIG_CACHE.insert(
            key,
            CachedUserConfig {
                stamp: ConfigFileStamp::Missing,
                parsed: None,
            },
            weight,
            Some(octocode_engine::memory::IDLE),
        );
        return None;
    }

    let parsed = read_user_config(path).map(|content| Arc::new(parse_user_config(&content)));
    if let Some(stamp) = stamp {
        let weight = parsed_config_weight(path, parsed.as_deref());
        USER_CONFIG_CACHE.insert(
            key,
            CachedUserConfig {
                stamp,
                parsed: parsed.clone(),
            },
            weight,
            Some(octocode_engine::memory::IDLE),
        );
    } else {
        USER_CONFIG_CACHE.remove(&key);
    }
    parsed
}

fn parse_user_config(content: &str) -> ParsedConfig {
    let mut parsed = ParsedConfig {
        servers: HashMap::new(),
        problems: Vec::new(),
    };
    let root = match serde_json::from_str::<Value>(content) {
        Ok(root) => root,
        Err(error) => {
            parsed.problems.push((
                None,
                format!(
                    "is not valid JSON (line {}, column {}), so none of its servers apply",
                    error.line(),
                    error.column()
                ),
            ));
            return parsed;
        }
    };
    let Some(entries) = root.get("languageServers").and_then(Value::as_object) else {
        parsed.problems.push((
            None,
            "has no `languageServers` object, so none of its servers apply".to_owned(),
        ));
        return parsed;
    };
    for (extension, entry) in entries {
        let mut problem = |message: String| {
            parsed.problems.push((Some(extension.clone()), message));
        };
        if !extension.starts_with('.') {
            problem(
                "is no file extension: a key starts with `.` (`.c`), so it routes nothing"
                    .to_owned(),
            );
            continue;
        }
        if let Some(fields) = entry.as_object() {
            for unknown in fields
                .keys()
                .filter(|field| !ENTRY_FIELDS.contains(&field.as_str()))
            {
                problem(format!(
                    "has unknown field `{unknown}`, which is ignored (fields: {})",
                    ENTRY_FIELDS.join(", ")
                ));
            }
        }
        let Ok(server) = serde_json::from_value::<UserServerSpec>(entry.clone()) else {
            problem(
                "is ignored: `command` and `languageId` are required strings, `args` and `rootMarkers` string arrays, `maxMemoryMb` a number, `env` an object of strings"
                    .to_owned(),
            );
            continue;
        };
        if server.is_rejected_launch() {
            problem(
                "is ignored: its `command` is a shell or an interpreter told to evaluate its arguments"
                    .to_owned(),
            );
            continue;
        }
        if server
            .root_markers
            .iter()
            .any(|marker| !is_marker_name(marker))
        {
            problem(
                "is ignored: each `rootMarkers` entry is a file or directory name relative to an ancestor (`Package.swift`), never empty, absolute or climbing with `..`"
                    .to_owned(),
            );
            continue;
        }
        parsed.servers.insert(extension.clone(), server);
    }
    parsed
}

/// What one consulted `lsp-servers.json` holds, for `lsp-server status`.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserConfigReport {
    pub path: String,
    /// `user` or `project`.
    pub source: &'static str,
    /// `missing`, `ignored` (a project file `lsp.trustProjectConfig` does not
    /// trust), `unreadable` or `read`.
    pub state: &'static str,
    /// Extensions it routes.
    pub extensions: Vec<String>,
    pub problems: Vec<String>,
}

/// One report per `lsp-servers.json` a lookup in `workspace_root` could read,
/// a project file nothing trusts included.
pub fn user_config_reports(
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Vec<UserConfigReport> {
    let direct_project = Path::new(workspace_root).join(PROJECT_CONFIG);
    let trusted = user_config_paths(workspace_root, options);
    let mut entries: Vec<((PathBuf, ServerSource), bool)> = Vec::new();
    if options.trusts_project() {
        for (path, source) in trusted {
            // Always report the direct workspace project config and user home
            // config; include ancestor project configs only when they exist so
            // reports stay focused and never spam missing parent directories.
            if matches!(source, ServerSource::User) || path == direct_project || path.exists() {
                entries.push(((path, source), true));
            }
        }
    } else {
        entries.extend(trusted.into_iter().map(|entry| (entry, true)));
        // Report the direct workspace project config (even when missing) plus
        // any existing ancestor project config within the repository.
        let mut reported_direct = false;
        for dir in project_config_dirs(Path::new(workspace_root), options) {
            let candidate = dir.join(PROJECT_CONFIG);
            if candidate == direct_project {
                reported_direct = true;
                entries.push(((candidate, ServerSource::Project), false));
            } else if candidate.exists() {
                entries.push(((candidate, ServerSource::Project), false));
            }
        }
        if !reported_direct {
            entries.push(((direct_project, ServerSource::Project), false));
        }
    }
    entries
        .into_iter()
        .map(|((path, source), consulted)| {
            let mut report = UserConfigReport {
                path: path.to_string_lossy().into_owned(),
                source: if matches!(source, ServerSource::Project) {
                    "project"
                } else {
                    "user"
                },
                state: "missing",
                extensions: Vec::new(),
                problems: Vec::new(),
            };
            if !path.exists() {
                return report;
            }
            if !consulted {
                report.state = "ignored";
                report.problems.push(
                    "is ignored: a project's servers apply only with lsp.trustProjectConfig"
                        .to_owned(),
                );
                return report;
            }
            let Some(parsed) = load_user_config(&path) else {
                report.state = "unreadable";
                report
                    .problems
                    .push("cannot be read, so none of its servers apply".to_owned());
                return report;
            };
            report.state = "read";
            report.extensions = parsed.servers.keys().cloned().collect();
            report.extensions.sort();
            report.problems = parsed
                .problems
                .iter()
                .map(|(extension, message)| match extension {
                    Some(extension) => format!("`{extension}` {message}"),
                    None => message.clone(),
                })
                .collect();
            report
        })
        .collect()
}

/// What is wrong in a consulted `lsp-servers.json` that changes how `extension`
/// routes: the whole file, or an entry for it or a language-family sibling.
pub fn user_config_problems_for(
    extension: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Vec<String> {
    let mut problems = Vec::new();
    for (path, _) in user_config_paths(workspace_root, options) {
        let Some(parsed) = load_user_config(&path) else {
            continue;
        };
        let name = path.to_string_lossy();
        for (entry, message) in &parsed.problems {
            let applies = entry.as_deref().is_none_or(|entry| {
                entry == extension || family_siblings(extension).contains(&entry)
            });
            if applies {
                problems.push(match entry {
                    Some(entry) => format!("{name}: `{entry}` {message}"),
                    None => format!("{name} {message}"),
                });
            }
        }
    }
    problems
}

/// What is wrong with the route of `path`: the `lsp-servers.json` problems that
/// change it, a database it names that holds nothing, and a user's entry whose
/// program does not resolve (a built-in that is not installed is no
/// misconfiguration).
pub fn route_problems(
    path: &str,
    config: Option<&LspLanguageServerConfig>,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Vec<String> {
    if options.opens_fetched_code(path, workspace_root) {
        return vec![super::types::FETCHED_CODE_REFUSAL.to_owned()];
    }
    let extension = Path::new(path)
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let mut problems = user_config_problems_for(&extension, workspace_root, options);
    let Some(config) = config else {
        return problems;
    };
    if crate::family::is_c_family(config.language_id.as_deref()) {
        problems.extend(crate::clangd_database::configured_database_problem(config));
    }
    if matches!(config.source, ServerSource::User | ServerSource::Project)
        && !super::probe::server_command_resolves(config)
    {
        problems.push(format!(
            "`{}` from lsp-servers.json does not resolve to an executable",
            config.command
        ));
    }
    problems
}

/// One entry's launch, and the command the entry spells (what resolution
/// was asked for, before it chose a program).
pub(super) struct UserServer {
    pub(super) config: LspLanguageServerConfig,
    pub(super) command: String,
    /// The entry's `fetchedInitializationOptions`.
    pub(super) fetched_options: Option<Value>,
}

pub(super) fn user_server_for_extension(
    extension: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<UserServer> {
    let UserEntry {
        parsed,
        key,
        language_id,
        source,
    } = user_entry_for_extension(extension, workspace_root, options)?;
    let server = &parsed.servers[&key];
    let trust_workspace = options.trusts_project();
    // The entry is the user's choice wherever its program resolves.
    let (command, args, _) = resolve_server_invocation(
        &server.command,
        server.args.clone(),
        workspace_root,
        trust_workspace,
        options.invocation_dir.as_deref(),
        &options.env,
    );
    Some(UserServer {
        config: LspLanguageServerConfig {
            command,
            args: Some(args),
            workspace_root: workspace_root.to_owned(),
            language_id: Some(language_id),
            document_language_ids: parsed
                .servers
                .iter()
                .filter(|(_, candidate)| server.same_launch(candidate))
                .map(|(extension, entry)| (extension.clone(), entry.language_id.clone()))
                .collect(),
            initialization_options: server.initialization_options.clone(),
            env: server.env.clone(),
            max_memory_mb: server.max_memory_mb,
            source,
            light_load: false,
        },
        command: server.command.clone(),
        fetched_options: server.fetched_initialization_options.clone(),
    })
}

/// The `languageId` configured in `lsp-servers.json` for `extension` (or a
/// family sibling) from `workspace_root`; `None` when no entry routes it.
pub(super) fn user_language_id_for_extension(
    extension: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<String> {
    user_entry_for_extension(extension, workspace_root, options).map(|entry| entry.language_id)
}

/// Every extension configured in consulted `lsp-servers.json` files (with its
/// `rootMarkers`), deduplicated in priority order so directory discovery can
/// detect and route custom-configured languages (e.g. `.php`, `.rb`, `.kt`).
pub(super) fn user_configured_extensions(
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Vec<(String, Vec<String>)> {
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    for (path, _) in user_config_paths(workspace_root, options) {
        let Some(parsed) = load_user_config(&path) else {
            continue;
        };
        let mut servers = parsed.servers.iter().collect::<Vec<_>>();
        servers.sort_by_key(|(a, _)| *a);
        for (extension, server) in servers {
            if server.is_rejected_launch() {
                continue;
            }
            if !found.iter().any(|(known, _)| known == extension) {
                found.push((extension.clone(), server.root_markers.clone()));
            }
        }
    }
    found
}

/// Each `rootMarkers` name of the entries in the `lsp-servers.json` files a
/// lookup in `workspace_root` consults, with the source extensions (without
/// the dot) its entry routes: its own and its language family's.
pub(super) fn user_root_marker_sources(
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    for (path, _) in user_config_paths(workspace_root, options) {
        let Some(parsed) = load_user_config(&path) else {
            continue;
        };
        let mut servers = parsed.servers.iter().collect::<Vec<_>>();
        servers.sort_by_key(|(a, _)| *a);
        for (extension, server) in servers {
            let mut sources = Vec::<String>::new();
            for routed in std::iter::once(extension.as_str())
                .chain(family_siblings(extension).iter().copied())
                .filter_map(|routed| routed.strip_prefix('.'))
            {
                if !sources.iter().any(|known| known == routed) {
                    sources.push(routed.to_owned());
                }
            }
            for marker in &server.root_markers {
                found.push((marker.clone(), sources.clone()));
            }
        }
    }
    found
}

/// The `rootMarkers` of the user entry that routes `extension` from
/// `workspace_root`; `None` when no entry routes it or the entry names none.
pub(super) fn user_root_markers(
    extension: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<Vec<String>> {
    let UserEntry { parsed, key, .. } =
        user_entry_for_extension(extension, workspace_root, options)?;
    let markers = &parsed.servers.get(&key)?.root_markers;
    (!markers.is_empty()).then(|| markers.clone())
}

/// The language server root of `file_path`: where its user entry's
/// `rootMarkers` place it, else the built-in project rules
/// ([`resolve_workspace_root_for_file`]). The entry is looked up from the
/// built-in root, where a trusted project `lsp-servers.json` lives.
///
/// [`resolve_workspace_root_for_file`]: crate::workspace::resolve_workspace_root_for_file
pub fn workspace_root_for_file(
    file_path: &str,
    options: &LspDiscoveryOptions,
) -> octocode_engine::error::Result<String> {
    let built_in = crate::workspace::resolve_workspace_root_for_file(file_path.to_owned())?;
    let extension = octocode_engine::text::extension_of(file_path, true, "");
    let marked = (!extension.is_empty())
        .then(|| user_root_markers(&format!(".{extension}"), &built_in, options))
        .flatten()
        .and_then(|markers| crate::workspace::marked_root_for_file(file_path, &markers));
    Ok(marked.unwrap_or(built_in))
}

/// The consulted `lsp-servers.json` entry that routes one extension.
struct UserEntry {
    parsed: Arc<ParsedConfig>,
    /// The entry's own key: the extension, or the family sibling that routes it.
    key: String,
    language_id: String,
    source: ServerSource,
}

/// The entry that routes `extension` from `workspace_root`: the first consulted
/// file holding one, for the extension or a language-family sibling.
fn user_entry_for_extension(
    extension: &str,
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Option<UserEntry> {
    for (config_path, source) in user_config_paths(workspace_root, options) {
        let Some(parsed) = load_user_config(&config_path) else {
            continue;
        };
        // An entry for one extension of a language family routes the whole
        // family (`.ts` also `.mts`, `.cts`, `.tsx`): one project, one
        // server, not two project models split by spelling. The entry's own
        // extension keeps its language id; a sibling takes the built-in one.
        let (key, language_id) = match parsed.servers.get(extension) {
            Some(server) => (extension.to_owned(), server.language_id.clone()),
            None => {
                let Some((key, spec)) = family_siblings(extension).iter().find_map(|sibling| {
                    parsed.servers.get(*sibling)?;
                    Some(((*sibling).to_owned(), spec_for_extension(extension)?))
                }) else {
                    continue;
                };
                (key, spec.language_id.to_owned())
            }
        };
        if parsed.servers[&key].is_rejected_launch() {
            continue;
        }
        return Some(UserEntry {
            parsed,
            key,
            language_id,
            source,
        });
    }
    None
}

/// Whether `marker` names a file or directory relative to an ancestor.
fn is_marker_name(marker: &str) -> bool {
    let path = Path::new(marker);
    !marker.is_empty()
        && path
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
}

/// The extensions one `lsp-servers.json` entry also routes, in the order
/// they are tried: the other spellings of a language, whose files (headers and
/// sources, stubs and modules) are one project to one server.
fn family_siblings(extension: &str) -> &'static [&'static str] {
    match extension {
        ".ts" | ".mts" | ".cts" | ".tsx" => &[".ts", ".tsx", ".mts", ".cts"],
        ".js" | ".mjs" | ".cjs" | ".jsx" => &[".js", ".jsx", ".mjs", ".cjs"],
        ".c" | ".h" | ".cpp" | ".cc" | ".cxx" | ".c++" | ".hpp" | ".hh" | ".hxx" | ".inl"
        | ".ipp" | ".tpp" | ".cppm" | ".ixx" | ".cu" | ".cuh" => &[
            ".c", ".cpp", ".cc", ".cxx", ".c++", ".h", ".hpp", ".hh", ".hxx", ".inl", ".ipp",
            ".tpp", ".cppm", ".ixx", ".cu", ".cuh",
        ],
        ".py" | ".pyi" => &[".py", ".pyi"],
        ".scala" | ".sc" | ".sbt" => &[".scala", ".sc", ".sbt"],
        _ => &[],
    }
}

/// A project's own `lsp-servers.json`, relative to its root.
const PROJECT_CONFIG: &str = ".octocode/lsp-servers.json";

/// An `lsp-servers.json` file's text, read up to the engine's language-server
/// read bound ([`crate::MAX_LSP_SOURCE_BYTES`]); `None` when it is
/// missing, unreadable, larger than the bound or not UTF-8.
fn read_user_config(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let bytes = octocode_io::read::read_limited(file, crate::MAX_LSP_SOURCE_BYTES).ok()??;
    String::from_utf8(bytes).ok()
}

/// Directories consulted for project `.octocode/lsp-servers.json`: `workspace_root`
/// and its ancestors up to the enclosing `.git` repository root when inside a
/// repository, or `workspace_root` alone for a plain directory outside git (so
/// `~/.octocode/lsp-servers.json` above `~/scratch` is never mistaken for a
/// project config). Also skips any ancestor whose `.octocode` is `octocode_home`.
fn project_config_dirs<'a>(
    workspace_root: &'a Path,
    options: &LspDiscoveryOptions,
) -> Vec<&'a Path> {
    let candidates = if crate::workspace::repository_root(workspace_root).is_some() {
        crate::workspace::within_repository(workspace_root)
    } else {
        vec![workspace_root]
    };
    candidates
        .into_iter()
        .filter(|dir| {
            options
                .octocode_home
                .as_deref()
                .is_none_or(|home| dir.join(".octocode") != home)
        })
        .collect()
}

/// The `lsp-servers.json` files consulted, in order, each with the source
/// its entries report. Walks ancestors of `workspace_root` up to the
/// repository root (stopping at `.git`) so a `rootMarkers`-narrowed subproject
/// never loses its repo-root `.octocode/lsp-servers.json`.
pub(super) fn user_config_paths(
    workspace_root: &str,
    options: &LspDiscoveryOptions,
) -> Vec<(PathBuf, ServerSource)> {
    let mut paths = Vec::new();
    if options.trusts_project() {
        for dir in project_config_dirs(Path::new(workspace_root), options) {
            paths.push((dir.join(PROJECT_CONFIG), ServerSource::Project));
        }
    }
    if let Some(home) = &options.octocode_home {
        paths.push((home.join("lsp-servers.json"), ServerSource::User));
    }
    paths
}

#[cfg(test)]
mod tests;
