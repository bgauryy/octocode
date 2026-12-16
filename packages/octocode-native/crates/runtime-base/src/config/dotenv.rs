use super::types::{
    ENV_TOKEN_VARS, EnvApplyReport, HOME_TRUSTED_ENV_KEYS, KNOWN_ENV, PROTECTED_KEYS,
    WORKSPACE_NARROW_ONLY,
};
use std::collections::BTreeMap;

/// Proxy and SSL environment variables are read case-insensitively by HTTP/TLS
/// clients on every platform, so block all casings unconditionally on every OS.
const ALWAYS_CI_PROTECTED_KEYS: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

fn keys_match(left: &str, right: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        left.eq_ignore_ascii_case(right)
    } else {
        left == right
    }
}

fn key_norm(key: &str, case_insensitive: bool) -> String {
    if case_insensitive {
        key.to_ascii_uppercase()
    } else {
        key.to_owned()
    }
}

fn is_classification_kill_switch_with(key: &str, case_insensitive: bool) -> bool {
    super::field::CLASSIFICATION_API
        .env_name()
        .is_some_and(|name| keys_match(name, key, case_insensitive))
}

/// The classification credential's variable: present-but-blank in the
/// process env, it disables clasify and every classification feature, and no
/// home `.env` or config-file fallback may refill it.
pub(super) fn is_classification_kill_switch(key: &str) -> bool {
    is_classification_kill_switch_with(key, cfg!(windows))
}

fn workspace_may_narrow_with(key: &str, value: &str, case_insensitive: bool) -> bool {
    WORKSPACE_NARROW_ONLY.iter().any(|(name, safe)| {
        keys_match(name, key, case_insensitive) && value.trim().eq_ignore_ascii_case(safe)
    })
}

/// Home-trusted switches stay home-trusted (a checked-out repository must not
/// widen where octocode writes), but a workspace may set the narrowing value
/// the contract names, so a project that opts out of persistence keeps working.
pub(super) fn workspace_may_narrow(key: &str, value: &str) -> bool {
    workspace_may_narrow_with(key, value, cfg!(windows))
}

#[cfg(test)]
pub(super) fn is_api_key(key: &str) -> bool {
    is_api_key_with(key, cfg!(windows))
}

fn is_api_key_with(key: &str, case_insensitive: bool) -> bool {
    KNOWN_ENV
        .iter()
        .any(|known| known.kind == "key" && keys_match(known.name, key, case_insensitive))
}

fn is_token_var(key: &str, case_insensitive: bool) -> bool {
    ENV_TOKEN_VARS
        .iter()
        .any(|token| keys_match(token, key, case_insensitive))
}

pub fn parse_env(text: Option<&str>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(text) = text else { return out };
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    for raw in text.split('\n') {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let normalized = trimmed
            .strip_prefix("export ")
            .map(str::trim)
            .unwrap_or(trimmed);
        let Some((raw_key, raw_value)) = normalized.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        if key.is_empty() {
            continue;
        }
        // Strip at most ONE matching outer quote pair (`"..."` or `'...'`):
        // preserves inner quotes (`"'v'"` -> `'v'`) and leaves unmatched
        // quotes untouched.
        let trimmed_value = raw_value.trim();
        let value = trimmed_value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .or_else(|| {
                trimmed_value
                    .strip_prefix('\'')
                    .and_then(|s| s.strip_suffix('\''))
            })
            .unwrap_or(trimmed_value);
        out.insert(key.to_owned(), value.to_owned());
    }
    out
}

/// The home and workspace `.env` files merged: the workspace wins per key,
/// except an API key the home file sets.
pub(crate) struct MergedEnv {
    pub map: BTreeMap<String, String>,
    /// Which file each key in `map` came from: `global` or `project`.
    pub sources: BTreeMap<String, String>,
    /// Workspace keys dropped because the key is protected and the home file
    /// sets it: the home value stands and the workspace value is reported.
    pub(crate) workspace_protected: Vec<String>,
}

pub(crate) fn apply_env(
    merged: MergedEnv,
    target: &mut BTreeMap<String, String>,
) -> EnvApplyReport {
    apply_env_with(merged, target, cfg!(windows))
}

pub(super) fn apply_env_with(
    merged: MergedEnv,
    target: &mut BTreeMap<String, String>,
    case_insensitive: bool,
) -> EnvApplyReport {
    let MergedEnv {
        map,
        sources,
        workspace_protected,
        ..
    } = merged;
    let mut report = EnvApplyReport {
        sources,
        keys: map.keys().cloned().collect(),
        skipped_workspace_protected: workspace_protected,
        ..Default::default()
    };
    // Snapshot existing keys before mutating target.
    let mut before_by_norm: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    for (k, v) in target.iter() {
        let nk = key_norm(k, case_insensitive);
        let entry = before_by_norm.entry(nk).or_insert((false, false));
        entry.0 = true;
        if !v.trim().is_empty() {
            entry.1 = true;
        }
    }
    let before_state = |key: &str| -> (bool, bool) {
        before_by_norm
            .get(&key_norm(key, case_insensitive))
            .copied()
            .unwrap_or((false, false))
    };
    // Capture source decisions before mutating target: the GitHub token
    // variables keep their declared priority within a source, and a lower
    // source's token cannot mask a higher source's. Tokens are API keys, so
    // the home file outranks the workspace one.
    let from_home = |key: &str| report.sources.get(key).map(String::as_str) == Some("global");
    let process_selected = target
        .iter()
        .any(|(key, value)| is_token_var(key, case_insensitive) && !value.trim().is_empty());
    let home_selected = map.iter().any(|(key, value)| {
        from_home(key) && is_token_var(key, case_insensitive) && !value.trim().is_empty()
    });
    for (key, value) in &map {
        let workspace = report.sources.get(key).map(String::as_str) == Some("project");
        if !dotenv_may_set_with(key, value, workspace, case_insensitive) {
            report.skipped_protected.push(key.clone());
        } else {
            let (defined, non_blank) = before_state(key);
            let shadowed = is_token_var(key, case_insensitive)
                && (process_selected || (home_selected && workspace));
            if non_blank
                || shadowed
                || (is_classification_kill_switch_with(key, case_insensitive) && defined)
            {
                report.skipped_existing.push(key.clone());
            } else {
                if case_insensitive {
                    target.retain(|existing_key, _| {
                        existing_key == key || !existing_key.eq_ignore_ascii_case(key)
                    });
                }
                target.insert(key.clone(), value.clone());
                report.applied.push(key.clone());
            }
        }
    }
    report
}

fn dotenv_may_set_with(key: &str, value: &str, workspace: bool, case_insensitive: bool) -> bool {
    !is_protected_key_with(key, case_insensitive)
        || if workspace {
            workspace_may_narrow_with(key, value, case_insensitive)
        } else {
            HOME_TRUSTED_ENV_KEYS
                .iter()
                .any(|trusted| keys_match(trusted, key, case_insensitive))
        }
}

/// Whether a `.env` in this scope may set `key=value`. A protected key loads
/// only from the home file when it is home-trusted, or from a workspace file
/// when the value narrows. Loading and editing share this one rule.
pub(super) fn dotenv_may_set(key: &str, value: &str, workspace: bool) -> bool {
    dotenv_may_set_with(key, value, workspace, cfg!(windows))
}

// Windows env vars are case-insensitive: match protected keys the same way
// there so a `.env` `Gh_Token=…` cannot dodge the exact-case check and fold
// into `GH_TOKEN`. Proxy/SSL keys are matched case-insensitively on every OS.
fn is_protected_key_with(key: &str, case_insensitive: bool) -> bool {
    PROTECTED_KEYS.contains(&key)
        || ALWAYS_CI_PROTECTED_KEYS
            .iter()
            .any(|protected| protected.eq_ignore_ascii_case(key))
        || (case_insensitive
            && PROTECTED_KEYS
                .iter()
                .any(|protected| protected.eq_ignore_ascii_case(key)))
}

/// One `.env` file's nonblank entries.
fn file_env(text: Option<&str>) -> BTreeMap<String, String> {
    let mut env = parse_env(text);
    env.retain(|_, value| !value.trim().is_empty());
    env
}

pub(crate) fn merged_env(global: Option<&str>, project: Option<&str>) -> MergedEnv {
    merged_env_with(global, project, cfg!(windows))
}

pub(super) fn merged_env_with(
    global: Option<&str>,
    project: Option<&str>,
    case_insensitive: bool,
) -> MergedEnv {
    let global = file_env(global);
    let project = file_env(project);
    let mut merged = MergedEnv {
        map: BTreeMap::new(),
        sources: BTreeMap::new(),
        workspace_protected: vec![],
    };
    let mut by_norm: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in global {
        let nk = key_norm(&k, case_insensitive);
        if let Some(prev) = by_norm.insert(nk, k.clone())
            && prev != k
        {
            merged.map.remove(&prev);
            merged.sources.remove(&prev);
        }
        merged.sources.insert(k.clone(), "global".into());
        merged.map.insert(k, v);
    }
    for (k, v) in project {
        let nk = key_norm(&k, case_insensitive);
        let existing = by_norm.get(&nk).cloned();
        // A workspace value for a protected key must not evict the trusted
        // home value for that key; it is dropped and reported.
        if existing.is_some() && !dotenv_may_set_with(&k, &v, true, case_insensitive) {
            merged.workspace_protected.push(k);
            continue;
        }
        // An API key the home file sets stays the home one.
        if existing.is_some() && is_api_key_with(&k, case_insensitive) {
            continue;
        }
        if let Some(prev) = existing
            && prev != k
        {
            merged.map.remove(&prev);
            merged.sources.remove(&prev);
        }
        by_norm.insert(nk, k.clone());
        merged.sources.insert(k.clone(), "project".into());
        merged.map.insert(k, v);
    }
    merged
}

pub(crate) fn parse_boolean_env(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}
pub(crate) fn parse_string_array_env(value: Option<&str>) -> Option<Vec<String>> {
    let s = value?.trim();
    if s.is_empty() {
        None
    } else {
        Some(
            s.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests;
