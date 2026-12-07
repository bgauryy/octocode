//! Manifest-first plugin discovery, `PLUGIN_GRANTS` consent/escalation checks, and lazy `[[trigger]]` matching.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use tiny_config::{Grant, Store};
use tiny_plugin::manifest::{PluginManifest, TriggerKind};
use tiny_plugin::sig::{TrustTier, sha256_hex, verify_directory};

/// Runtime lifecycle state of an installed plugin in a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginRuntimeState {
    /// Approved and waiting for a matching `[[trigger]]` before compiling `.wasm`.
    PendingTrigger,
    /// Active `.wasm` worker running (or data-only plugin ready).
    Active,
    /// Blocked until the user approves initial or escalated capabilities / changed signer.
    NeedsApproval { reasons: Vec<String> },
    /// Explicitly disabled by the user in Extension Manager.
    Disabled,
    /// Isolated after repeated worker traps or load failure.
    Faulted(String),
}

/// Manifest-verified plugin discovered from `<plugins_dir>/<folder>/plugin.toml` without compiling `.wasm`.
#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub dir: PathBuf,
    pub manifest: PluginManifest,
    pub manifest_sha256: String,
    pub trust: TrustTier,
    pub initial_state: PluginRuntimeState,
    pub has_wasm: bool,
}

/// Scans `<plugins_dir>/*/plugin.toml`, verifies signatures and `PLUGIN_GRANTS`, and determines
/// initial lazy/consent state without instantiating `wasmi` modules on the startup path.
pub fn discover_plugins(
    plugins_dir: &Path,
    extra_trusted_keys: &[String],
    store: Option<&Store>,
) -> (Vec<DiscoveredPlugin>, Vec<(PathBuf, String)>) {
    // First finish any update a crash interrupted, so its plugin is found at its own folder.
    let recovery_errors = tiny_plugin::package::recover_interrupted_updates(plugins_dir);
    let mut folders: Vec<PathBuf> = std::fs::read_dir(plugins_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            !name.starts_with('.') && path.join("plugin.toml").is_file()
        })
        .collect();
    folders.sort();

    let grants = store
        .and_then(|s| s.plugin_grants().ok())
        .unwrap_or_default();
    let mut discovered = Vec::new();
    let mut errors = recovery_errors;

    for folder in folders {
        match inspect_folder(
            &folder,
            extra_trusted_keys,
            grants.get_key_value_for(&folder, &grants),
        ) {
            Ok(item) => discovered.push(item),
            Err(err) => errors.push((folder, format!("{err:#}"))),
        }
    }
    (discovered, errors)
}

trait GrantLookup {
    fn get_key_value_for<'a>(
        &self,
        _folder: &Path,
        map: &'a std::collections::BTreeMap<String, Grant>,
    ) -> &'a std::collections::BTreeMap<String, Grant> {
        map
    }
}
impl GrantLookup for std::collections::BTreeMap<String, Grant> {}

fn inspect_folder(
    folder: &Path,
    extra_trusted_keys: &[String],
    grants: &std::collections::BTreeMap<String, Grant>,
) -> Result<DiscoveredPlugin> {
    let toml_path = folder.join("plugin.toml");
    let meta = std::fs::metadata(&toml_path)
        .with_context(|| format!("could not read {}", toml_path.display()))?;
    if meta.len() > 1 << 20 {
        bail!("{} exceeds 1 MiB", toml_path.display());
    }
    let bytes = std::fs::read(&toml_path)
        .with_context(|| format!("could not read {}", toml_path.display()))?;
    let text = String::from_utf8(bytes)
        .with_context(|| format!("{} is not UTF-8", toml_path.display()))?;
    let dir_hint = folder.file_name().and_then(|n| n.to_str());
    let manifest = PluginManifest::parse_any(&text, dir_hint)?;
    let manifest_sha256 = sha256_hex(text.as_bytes());
    let (_, trust) = verify_directory(folder, extra_trusted_keys)?;
    let has_wasm = folder.join("plugin.wasm").is_file();

    let initial_state =
        compute_initial_state(&manifest, &trust, has_wasm, grants.get(&manifest.id));
    Ok(DiscoveredPlugin {
        dir: folder.to_path_buf(),
        manifest,
        manifest_sha256,
        trust,
        initial_state,
        has_wasm,
    })
}

/// Evaluates consent & escalation state for `manifest` against an optional saved [`Grant`].
pub fn compute_initial_state(
    manifest: &PluginManifest,
    trust: &TrustTier,
    has_wasm: bool,
    saved: Option<&Grant>,
) -> PluginRuntimeState {
    let req_perms: Vec<String> = manifest
        .permissions
        .iter()
        .map(|p| p.name().to_owned())
        .collect();
    let req_hosts = &manifest.host_permissions;
    let signer = trust.signer_pubkey();

    if let Some(grant) = saved {
        if !grant.enabled {
            return PluginRuntimeState::Disabled;
        }
        let reasons = grant.escalation_reasons(&req_perms, req_hosts, signer);
        if !reasons.is_empty() {
            return PluginRuntimeState::NeedsApproval { reasons };
        }
        return if has_wasm {
            PluginRuntimeState::PendingTrigger
        } else {
            PluginRuntimeState::Active
        };
    }

    // Legacy `api = 2..4` folder plugins or zero-permission v1 plugins run without blocking on consent;
    // any v1 plugin requesting capabilities or network hosts requires explicit user approval first.
    if manifest.manifest_version.is_some() && (!req_perms.is_empty() || !req_hosts.is_empty()) {
        let mut reasons: Vec<String> = req_perms
            .iter()
            .map(|p| format!("requests `{p}`"))
            .collect();
        for host in req_hosts {
            reasons.push(format!("requests network host `{host}`"));
        }
        return PluginRuntimeState::NeedsApproval { reasons };
    }

    if has_wasm {
        PluginRuntimeState::PendingTrigger
    } else {
        PluginRuntimeState::Active
    }
}

/// Builds a [`Grant`] representing user approval (or disablement) of `manifest` + `trust`.
pub fn build_grant(
    manifest: &PluginManifest,
    trust: &TrustTier,
    manifest_sha256: &str,
    enabled: bool,
) -> Grant {
    Grant {
        enabled,
        permissions: manifest
            .permissions
            .iter()
            .map(|p| p.name().to_owned())
            .collect(),
        host_permissions: manifest.host_permissions.clone(),
        signer_pubkey: trust.signer_pubkey().map(str::to_owned),
        manifest_sha256: manifest_sha256.to_owned(),
    }
}

/// Whether `manifest` wants immediate activation after Frame 1 (`startup`, visible status/right/bottom views,
/// or legacy `api = 2..4` plugins with no `[[trigger]]`).
pub fn wants_post_frame_activation(manifest: &PluginManifest) -> bool {
    if manifest.manifest_version.is_none() || manifest.triggers.is_empty() {
        return true;
    }
    if manifest
        .triggers
        .iter()
        .any(|t| t.kind == TriggerKind::Startup)
    {
        return true;
    }
    !manifest.status.is_empty()
}

/// Whether opening `rel_path` in the workspace satisfies any `language` or `file_glob` `[[trigger]]`.
pub fn matches_file_trigger(manifest: &PluginManifest, rel_path: &str) -> bool {
    let ext = Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    manifest
        .triggers
        .iter()
        .any(|t| t.matches_language(ext) || t.matches_file(rel_path))
}
