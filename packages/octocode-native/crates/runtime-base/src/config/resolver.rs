mod fields;
mod inspector;
mod layers;
use super::dotenv::{apply_env, merged_env};
use super::types::*;
use super::validation::get_path;
pub(super) use fields::parse_candidate;
use fields::resolve_fields;
#[cfg(test)]
pub(crate) use fields::resolve_sections;
pub use inspector::inspector_data;
use layers::{EnvFiles, LayerState, load_layer};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

/// Where `resolve_fields` took a setting from: its variable, or the file
/// layer at this index.
#[derive(Clone, Copy)]
enum Pick {
    Env,
    File(usize),
}
pub(super) fn resolve_env_token(e: &BTreeMap<String, String>) -> Option<PrivateTokenSelection> {
    for k in ENV_TOKEN_VARS.iter().copied() {
        if let Some(v) = e.get(k).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            return Some(PrivateTokenSelection::new(v.into(), format!("env:{k}")));
        }
    }
    None
}
/// Apply trusted file fallbacks for fields explicitly marked as credentials.
/// They are written only to the effective child environment and never enter
/// `ResolvedConfig`, so inspection and `config get` cannot print their values.
/// An explicit blank classification key is an opt-out, not a missing value.
fn effective_disables_classification(effective: &BTreeMap<String, String>, key: &str) -> bool {
    super::dotenv::is_classification_kill_switch(key)
        && effective
            .get(key)
            .is_some_and(|value| value.trim().is_empty())
}

fn apply_credential_file_fallbacks(
    layers: &[(&Value, &PathBuf, ConfigScope)],
    effective: &mut BTreeMap<String, String>,
    origins: &mut HashMap<String, EnvOrigin>,
) {
    for field in CONFIG_FIELDS.iter().filter(|field| field.credential) {
        let Some(binding) = field.env else {
            continue;
        };
        if effective
            .get(binding.name)
            .is_some_and(|value| !value.trim().is_empty())
            || effective_disables_classification(effective, binding.name)
        {
            continue;
        }
        if let Some((value, path, scope)) = layers.iter().find_map(|(file, path, scope)| {
            get_path(file, field.path)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| (value, *path, *scope))
        }) {
            effective.insert(binding.name.to_owned(), value.to_owned());
            origins.insert(
                binding.name.to_owned(),
                EnvOrigin {
                    scope,
                    path: path.clone(),
                },
            );
        }
    }
}

/// A workspace `.octocoderc` may set a field only when its environment
/// bindings may come from a workspace `.env` — the same trust boundary, so a
/// checked-out repository gains no power through one file it lacks via the
/// other.
pub(super) fn workspace_file_allowed(field: &ConfigFieldSpec) -> bool {
    !field
        .env
        .is_some_and(|binding| PROTECTED_KEYS.contains(&binding.name))
}

/// A workspace file may still set a protected field to a value its
/// environment binding may narrow to (`storage.mode: memory`): protection
/// stops it widening, not opting out.
pub(super) fn workspace_setting_allowed(field: &ConfigFieldSpec, value: &Value) -> bool {
    let scalar = match value {
        Value::String(value) => Some(value.as_str()),
        Value::Bool(true) => Some("true"),
        Value::Bool(false) => Some("false"),
        _ => None,
    };
    workspace_file_allowed(field)
        || scalar.is_some_and(|value| {
            field
                .env
                .is_some_and(|binding| super::dotenv::workspace_may_narrow(binding.name, value))
        })
}

pub(super) fn remove_path(root: &mut Value, field_path: &str) -> bool {
    let (parents, key) = field_path
        .rsplit_once('.')
        .map_or(("", field_path), |(parents, key)| (parents, key));
    let mut current = root;
    for part in parents.split('.').filter(|part| !part.is_empty()) {
        let Some(next) = current.as_object_mut().and_then(|o| o.get_mut(part)) else {
            return false;
        };
        current = next;
    }
    current
        .as_object_mut()
        .is_some_and(|object| object.remove(key).is_some())
}

/// The tool name `name` most likely meant, when one is close
/// (case-insensitive edit distance).
pub(crate) fn nearest_tool_name(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    crate::id::ToolId::ALL
        .into_iter()
        .map(|id| {
            let candidate = id.as_str();
            let distance = crate::contracts::levenshtein(&name, &candidate.to_ascii_lowercase());
            (distance, candidate)
        })
        .filter(|(distance, candidate)| *distance <= 3 && *distance * 3 <= candidate.len())
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// Each v19 tool name v20 dropped, with the v20 tools that do its work
/// (docs/V20.md, tool map). It only words the unknown-name warning: a v19
/// name is no alias, stays unknown and is never listed. The v19 names v20
/// kept (`ghGetFileContent`, `ghSearchHistory`, `ghGetHistoryItem`,
/// `ghCloneRepo`, `localSearch`) are tools and need no entry.
pub(super) const V19_SUCCESSORS: [(&str, &[crate::id::ToolId]); 5] = {
    use crate::id::ToolId;
    [
        (
            "ghSearch",
            &[
                ToolId::GhSearchCode,
                ToolId::GhSearchRepo,
                ToolId::GhStructure,
            ],
        ),
        ("npmSearch", &[ToolId::ArtifactSearch]),
        ("localGetFileContent", &[ToolId::LocalFetch]),
        ("lspGetSemantics", &[ToolId::LspSearch]),
        (
            "localAnalyzeGraph",
            &[ToolId::GraphBuild, ToolId::GraphQuery],
        ),
    ]
};

/// A tool-list entry no tool has, quoted with what it likely meant: for a v19
/// name the v20 tools that took its work ([`V19_SUCCESSORS`]), else the
/// nearest spelling.
fn unknown_tool_entry(name: &str) -> String {
    if let Some((_, successors)) = V19_SUCCESSORS.iter().find(|(v19, _)| *v19 == name) {
        let successors: Vec<String> = successors
            .iter()
            .map(|id| format!("\"{}\"", id.as_str()))
            .collect();
        return format!("\"{name}\" (a v19 tool; in v20: {})", successors.join(", "));
    }
    match nearest_tool_name(name) {
        Some(nearest) => format!("\"{name}\" (did you mean \"{nearest}\"?)"),
        None => format!("\"{name}\""),
    }
}

/// The tool-list settings: each names tools by their wire name.
const TOOL_LIST_FIELDS: [&ConfigFieldSpec; 2] = [field::TOOLS_ENABLED, field::TOOLS_DISABLED];

/// The tool settings a preset other than `default` overrides on MCP
/// (`execution::availability::preset_lists`).
const PRESET_OVERRIDES: [&ConfigFieldSpec; 5] = [
    field::TOOLS_ENABLED,
    field::TOOLS_DISABLED,
    field::LOCAL_ENABLED,
    field::TOOLS_ENABLE_CLONE,
    field::TOOLS_ENABLE_SECURITY,
];

/// One warning per overridden setting a layer sets, so a preset never
/// silences a setting without saying so.
fn preset_overrides(
    resolved: &ResolvedConfig,
    sources: &HashMap<&'static str, SettingSource>,
    source_of: &dyn Fn(&ConfigFieldSpec) -> Option<PathBuf>,
) -> Vec<ConfigDiagnostic> {
    if resolved.tools.preset == ToolPreset::Default {
        return Vec::new();
    }
    let preset = get_config_value(resolved, field::TOOLS_PRESET.path)
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default();
    PRESET_OVERRIDES
        .iter()
        .filter(|field| {
            sources
                .get(field.path)
                .is_some_and(|source| !matches!(source, SettingSource::Default))
        })
        .map(|field| ConfigDiagnostic {
            severity: Severity::Warning,
            code: PRESET_OVERRIDE_CODE.into(),
            field_path: Some(field.path.into()),
            message: format!(
                "{} is ignored on MCP: {}={preset} chooses the MCP tools alone",
                field.display_name(),
                field::TOOLS_PRESET.path
            ),
            source_path: source_of(field),
        })
        .collect()
}

/// A warning per tool-list setting that names a tool no tool has. Non-fatal:
/// the name is ignored, but a typo in an allowlist would otherwise leave no
/// tools without a word.
fn unknown_tool_names(
    resolved: &ResolvedConfig,
    source_of: &dyn Fn(&ConfigFieldSpec) -> Option<PathBuf>,
) -> Vec<ConfigDiagnostic> {
    TOOL_LIST_FIELDS
        .iter()
        .filter_map(|field| {
            let names = get_config_value(resolved, field.path)?;
            let unknown: Vec<String> = names
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .filter(|name| crate::id::ToolId::from_name(name).is_none())
                .map(unknown_tool_entry)
                .collect();
            (!unknown.is_empty()).then(|| ConfigDiagnostic {
                severity: Severity::Warning,
                code: UNKNOWN_TOOL_NAME_CODE.into(),
                field_path: Some(field.path.into()),
                message: format!(
                    "{} names no tool: {}; the name is ignored",
                    field.display_name(),
                    unknown.join(", ")
                ),
                source_path: source_of(field),
            })
        })
        .collect()
}

/// Credential-bound settings are forwarded through the environment, not
/// resolved; their environment values are still validated here, so an
/// invalid one is reported and skipped (a file value may then apply).
fn drop_invalid_credential_env(
    files: &EnvFiles<'_>,
    effective: &mut BTreeMap<String, String>,
    env_origins: &mut HashMap<String, EnvOrigin>,
    diagnostics: &mut Vec<ConfigDiagnostic>,
) {
    for field in CONFIG_FIELDS.iter().filter(|field| field.credential) {
        let Some(binding) = field.env else { continue };
        let Some(raw) = effective
            .get(binding.name)
            .filter(|value| !value.trim().is_empty())
        else {
            continue;
        };
        if parse_candidate(field, &Value::String(raw.clone()), true, binding.normalize).is_none() {
            diagnostics.push(files.invalid(field, binding.name));
            effective.remove(binding.name);
            env_origins.remove(binding.name);
        }
    }
}

pub fn resolve_config(input: &ConfigInput) -> ConfigOutput {
    fn text(file: &FileInput) -> Option<&str> {
        match file {
            FileInput::Read { text, .. } => Some(text),
            _ => None,
        }
    }
    let merged = merged_env(text(&input.global_env), text(&input.project_env));
    let mut effective = input.env.clone();
    let mut diagnostics = Vec::new();
    let dotenv = apply_env(merged, &mut effective);
    let (project_file, project_state) =
        load_layer(&input.project_config_file, true, &mut diagnostics);
    let (global_file, global_state) = load_layer(&input.config_file, false, &mut diagnostics);
    let layers: Vec<(&Value, &PathBuf, ConfigScope)> = project_file
        .iter()
        .map(|file| {
            (
                file,
                input.project_config_file.path(),
                ConfigScope::Workspace,
            )
        })
        .chain(
            global_file
                .iter()
                .map(|file| (file, input.config_file.path(), ConfigScope::Home)),
        )
        .collect();
    let files: Vec<&Value> = layers.iter().map(|(file, _, _)| *file).collect();
    let env_files = EnvFiles {
        dotenv: &dotenv,
        input,
    };
    let mut env_origins = env_files.origins();
    drop_invalid_credential_env(
        &env_files,
        &mut effective,
        &mut env_origins,
        &mut diagnostics,
    );
    apply_credential_file_fallbacks(&layers, &mut effective, &mut env_origins);
    let mut env_warnings = vec![];
    let mut type_errors = vec![];
    let (resolved, picks) = resolve_fields(
        &files,
        &effective,
        &input.os_home,
        &mut |field, name| env_warnings.push(env_files.invalid(field, name)),
        &mut |message| {
            type_errors.push(ConfigDiagnostic {
                severity: Severity::Error,
                code: "generated_config_contract_error".into(),
                field_path: None,
                message,
                source_path: None,
            });
        },
    );
    diagnostics.extend(type_errors);
    diagnostics.extend(env_warnings);
    let setting_sources = env_files.setting_sources(picks, &layers);
    let source_path = |field: &ConfigFieldSpec| -> Option<PathBuf> {
        match setting_sources.get(field.path)? {
            SettingSource::Process | SettingSource::Default => None,
            SettingSource::HomeEnv => Some(input.global_env.path().clone()),
            SettingSource::WorkspaceEnv => Some(input.project_env.path().clone()),
            SettingSource::HomeFile => Some(input.config_file.path().clone()),
            SettingSource::WorkspaceFile => Some(input.project_config_file.path().clone()),
        }
    };
    diagnostics.extend(unknown_tool_names(&resolved, &source_path));
    diagnostics.extend(preset_overrides(&resolved, &setting_sources, &source_path));
    if input.runtime_surface == RuntimeSurface::Mcp
        && resolved.tools.preset == ToolPreset::Default
        && resolved.tools.enabled.as_ref().is_some_and(Vec::is_empty)
    {
        diagnostics.push(ConfigDiagnostic {
            severity: Severity::Warning,
            code: EMPTY_TOOLS_ENABLED_CODE.into(),
            field_path: Some(field::TOOLS_ENABLED.path.into()),
            message: format!(
                "{} is an empty list: no tools will be exposed on MCP",
                field::TOOLS_ENABLED.display_name()
            ),
            source_path: source_path(field::TOOLS_ENABLED),
        });
    }
    // Diagnostics are data returned to tools and printed before an output
    // envelope exists. Scrub once here for both JSON and startup stderr;
    // source_path remains the exact filesystem locator.
    for diagnostic in &mut diagnostics {
        diagnostic.message = crate::security::scrub_error_text(&diagnostic.message);
        if let Some(field) = &mut diagnostic.field_path {
            *field = crate::security::scrub_error_text(field);
        }
    }
    let token = resolve_env_token(&effective);
    let config_path =
        (global_state != LayerState::Absent).then(|| input.config_file.path().clone());
    let project_config_path =
        (project_state != LayerState::Absent).then(|| input.project_config_file.path().clone());
    ConfigOutput {
        home: super::octocode_home(&input.env, &input.cwd, &input.os_home),
        resolved,
        effective_env: effective,
        env_origins,
        setting_sources,
        dotenv,
        diagnostics,
        token,
        config_path,
        project_config_path,
    }
}
pub(crate) fn get_config_value(resolved: &ResolvedConfig, path: &str) -> Option<Value> {
    if path.is_empty() {
        return None;
    }
    get_path(&serde_json::to_value(resolved).ok()?, path).cloned()
}
pub fn is_persistent_storage_enabled(resolved: &ResolvedConfig) -> bool {
    resolved.storage.mode == StorageMode::Persistent
}

/// Whether a call may reuse what an earlier call computed, and keep what it
/// computes for a later one (`storage.cache`). Off, calls run in a
/// cache-bypass scope ([`octocode_io::memo::is_cache_bypassed`]) and no reuse
/// store is opened; what one call issues for the next (continuation pages,
/// `ghCloneRepo` checkouts) follows `storage.mode` alone.
pub fn is_cache_enabled(resolved: &ResolvedConfig) -> bool {
    resolved.storage.cache
}

/// Whether results of local reads may be saved to disk. Under
/// `security.credentialFiles: allow` a row can hold what redaction left of a
/// credential file, so those results stay in memory; provider answers, clones
/// and graph snapshots hold none and follow `storage.mode`.
pub fn saves_local_results(resolved: &ResolvedConfig) -> bool {
    is_persistent_storage_enabled(resolved)
        && resolved.security.credential_files == CredentialFilesPolicy::Withhold
}

/// Whether local results may be saved to disk for a later call to reuse
/// (saved language-server symbols, the local index, outlines): local results
/// are saved ([`saves_local_results`]) and caching is on
/// ([`is_cache_enabled`]).
pub fn saves_cached_local_results(resolved: &ResolvedConfig) -> bool {
    saves_local_results(resolved) && is_cache_enabled(resolved)
}

#[cfg(test)]
mod tests;
