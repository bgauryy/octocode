//! Headless `--plugin` CLI subcommands (`list`, `install`, `uninstall`, `keygen`, `sign`, `check`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use tiny_config::{ConfigFile, Store};
use tiny_plugin::manifest::is_valid_plugin_id;
use tiny_plugin::package::{PackageSource, stage_install, uninstall_plugin};

use super::cli_sign::{cmd_check, cmd_keygen, cmd_sign};
use super::tool_index::{reconcile_agent_tools_index, touch_lifecycle_stamp};
use super::triggers::{PluginRuntimeState, build_grant, compute_initial_state, discover_plugins};

/// Runs `tinyeditor --plugin <subcommand> ...` and prints human/CLI output.
#[expect(
    clippy::print_stdout,
    reason = "--plugin subcommands are CLI commands whose output belongs on standard output"
)]
pub fn run_plugin_cli(home: &Path, mut args: impl Iterator<Item = OsString>) -> Result<()> {
    tiny_config::ensure_home(home)?;
    let sub = args
        .next()
        .and_then(|s| s.into_string().ok())
        .unwrap_or_else(|| "help".to_owned());
    let plugins_dir = crate::env("PLUGINS").map_or_else(|| home.join("plugins"), PathBuf::from);
    let mut cfg_file = ConfigFile::new(home);
    let config = cfg_file
        .poll()
        .and_then(Result::ok)
        .map(|(c, _)| c)
        .unwrap_or_default();

    match sub.as_str() {
        "list" | "ls" => {
            cmd_list(home, &plugins_dir, &config.plugins.trusted_keys);
            Ok(())
        }
        // Always rewrite the MCP index and lifecycle stamp even when the step partially failed.
        "install" | "add" => finish_lifecycle_cli(
            cmd_install(home, &plugins_dir, &config, args),
            home,
            &plugins_dir,
            &config.plugins.trusted_keys,
        ),
        "uninstall" | "remove" | "rm" => finish_lifecycle_cli(
            cmd_uninstall(home, &plugins_dir, args),
            home,
            &plugins_dir,
            &config.plugins.trusted_keys,
        ),
        "keygen" => cmd_keygen(args),
        "sign" => cmd_sign(args),
        "check" | "validate" => cmd_check(&config.plugins.trusted_keys, args),
        _ => {
            println!(
                "Usage:\n  \
                 tinyeditor --plugin list\n  \
                 tinyeditor --plugin install [--dev] [--yes] <id | github:owner/repo[@ref] | path>\n  \
                 tinyeditor --plugin uninstall [--purge-data] <id>\n  \
                 tinyeditor --plugin keygen [--force] [out_dir]\n  \
                 tinyeditor --plugin sign <plugin_dir> <private_key_file>\n  \
                 tinyeditor --plugin check <plugin_dir>"
            );
            if sub == "help" || sub == "-h" || sub == "--help" {
                Ok(())
            } else {
                bail!("unknown `--plugin` subcommand `{sub}`")
            }
        }
    }
}

fn finish_lifecycle_cli(
    primary: Result<()>,
    home: &Path,
    plugins_dir: &Path,
    trusted_keys: &[String],
) -> Result<()> {
    touch_lifecycle_stamp(plugins_dir);
    let sync = sync_tool_index(home, plugins_dir, trusted_keys);
    match (primary, sync) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(err), _) => Err(err),
        (Ok(()), Err(idx_err)) => Err(idx_err),
    }
}

/// Rewrites the `MCP` plugin tool index after an install or uninstall, so a `tinyeditor --mcp`
/// started without a window lists exactly the enabled plugins' tools.
fn sync_tool_index(home: &Path, plugins_dir: &Path, trusted_keys: &[String]) -> Result<()> {
    let store = Store::open(home).ok().map(|(s, _)| s);
    reconcile_agent_tools_index(home, plugins_dir, trusted_keys, store.as_ref())
        .map(|_| ())
        .context(
            "the plugin change is done, but the MCP tool index (`plugins/.agent-tools.json`) was not \
             updated; open tinyeditor to rewrite it",
        )
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin list` prints installed plugins to standard output"
)]
fn cmd_list(home: &Path, plugins_dir: &Path, trusted_keys: &[String]) {
    let store = Store::open(home).ok().map(|(s, _)| s);
    let (plugins, errors) = discover_plugins(plugins_dir, trusted_keys, store.as_ref());
    if plugins.is_empty() && errors.is_empty() {
        println!("No plugins installed in {}", plugins_dir.display());
        return;
    }
    for item in plugins {
        let state = match &item.initial_state {
            PluginRuntimeState::Disabled => "disabled",
            PluginRuntimeState::NeedsApproval { .. } => "needs-approval",
            PluginRuntimeState::Faulted(_) => "faulted",
            PluginRuntimeState::PendingTrigger | PluginRuntimeState::Active => "enabled",
        };
        println!(
            "{:<20} {:<10} {:<16} [{}] {}",
            item.manifest.id,
            item.manifest.version,
            state,
            item.trust.badge_label(),
            item.manifest.description
        );
    }
    for (path, err) in errors {
        println!("INVALID {}: {err}", path.display());
    }
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin install` prints permissions, trust tier, and receipt to standard output"
)]
fn print_staged_summary(staged: &tiny_plugin::package::StagedInstall, perms: &[&str]) {
    println!(
        "Plugin: {} ({}) v{} [{}]",
        staged.manifest.name,
        staged.manifest.id,
        staged.manifest.version,
        staged.trust.badge_label()
    );
    if !perms.is_empty() {
        println!("  Permissions: {}", perms.join(", "));
    }
    if !staged.manifest.host_permissions.is_empty() {
        println!(
            "  Network hosts: {}",
            staged.manifest.host_permissions.join(", ")
        );
    }
    let contribs = staged.contribution_summary();
    if !contribs.is_empty() {
        println!("  Contributes: {}", contribs.join(" · "));
    }
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin install` prints permissions, trust tier, and receipt to standard output"
)]
fn cmd_install(
    home: &Path,
    plugins_dir: &Path,
    config: &tiny_config::Config,
    args: impl Iterator<Item = OsString>,
) -> Result<()> {
    let (mut dev, mut yes, mut spec) = (false, false, None);
    for arg in args {
        let s = arg
            .into_string()
            .map_err(|_| anyhow!("non-UTF-8 argument to `--plugin install`"))?;
        match s.as_str() {
            "--dev" => dev = true,
            "--yes" | "-y" => yes = true,
            _ if s.starts_with('-') => bail!("unknown flag `{s}` for `--plugin install`"),
            _ => spec = Some(s),
        }
    }
    let raw = spec.ok_or_else(|| {
        anyhow!("`--plugin install` needs a source (<id>, github:owner/repo, or path)")
    })?;
    let source = PackageSource::parse(&raw, dev)?;
    let staged = stage_install(
        plugins_dir,
        &source,
        config.plugins.registry_url.as_deref(),
        &config.plugins.trusted_keys,
    )?;
    let perms: Vec<&str> = staged
        .manifest
        .permissions
        .iter()
        .map(|p| p.name())
        .collect();
    let needs_consent = !perms.is_empty() || !staged.manifest.host_permissions.is_empty();
    print_staged_summary(&staged, &perms);
    let manifest = staged.manifest.clone();
    let trust = staged.trust.clone();
    let manifest_sha = staged.manifest_sha256.clone();
    let (dest, _) = staged.commit(plugins_dir)?;
    let has_wasm = dest.join("plugin.wasm").is_file();
    if !needs_consent || yes {
        let (store, _) = Store::open(home).with_context(|| {
            format!(
                "installed `{}` to {}, but could not open state store to persist approval grant \
                 (plugin remains pending approval)",
                manifest.id,
                dest.display()
            )
        })?;
        let grant = build_grant(&manifest, &trust, &manifest_sha, true);
        store.set_plugin_grant(&manifest.id, &grant).with_context(|| {
            format!(
                "installed `{}` to {}, but could not save approval grant (plugin remains pending approval)",
                manifest.id,
                dest.display()
            )
        })?;
        println!(
            "Installed and enabled `{}` at {}",
            manifest.id,
            dest.display()
        );
        return Ok(());
    }
    let existing = Store::open(home).ok().and_then(|(s, _)| {
        let saved = s.plugin_grant(&manifest.id).ok().flatten()?;
        Some((s, saved))
    });
    let state = compute_initial_state(
        &manifest,
        &trust,
        has_wasm,
        existing.as_ref().map(|(_, g)| g),
    );
    match state {
        PluginRuntimeState::PendingTrigger | PluginRuntimeState::Active => {
            if let Some((store, grant)) = existing {
                save_updated_grant(&store, grant, &manifest.id, manifest_sha, &dest)?;
            }
            println!(
                "Installed and enabled `{}` at {}",
                manifest.id,
                dest.display()
            );
        }
        PluginRuntimeState::Disabled => {
            println!(
                "Installed `{}` at {} (disabled in Extension Manager).",
                manifest.id,
                dest.display()
            );
        }
        _ => {
            println!(
                "Installed to {} (pending permission approval in Extension Manager, or pass `--yes`).",
                dest.display()
            );
        }
    }
    Ok(())
}

/// Keeps an approved plugin approved across a reinstall: its grant names the new manifest.
fn save_updated_grant(
    store: &Store,
    mut grant: tiny_config::Grant,
    id: &str,
    manifest_sha256: String,
    dest: &Path,
) -> Result<()> {
    grant.manifest_sha256 = manifest_sha256;
    store.set_plugin_grant(id, &grant).with_context(|| {
        format!(
            "installed `{id}` to {}, but could not save its updated grant \
             (it asks for approval again on the next start)",
            dest.display()
        )
    })
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin uninstall` prints confirmation to standard output"
)]
fn cmd_uninstall(
    home: &Path,
    plugins_dir: &Path,
    args: impl Iterator<Item = OsString>,
) -> Result<()> {
    let (mut purge, mut target_id) = (false, None);
    for arg in args {
        let s = arg
            .into_string()
            .map_err(|_| anyhow!("non-UTF-8 argument to `--plugin uninstall`"))?;
        match s.as_str() {
            "--purge-data" => purge = true,
            _ if s.starts_with('-') => bail!("unknown flag `{s}` for `--plugin uninstall`"),
            _ => target_id = Some(s),
        }
    }
    let id = target_id.ok_or_else(|| anyhow!("`--plugin uninstall` requires <id>"))?;
    if !is_valid_plugin_id(&id) {
        bail!("invalid plugin id `{id}`");
    }
    let trash = home.join("trash");
    let pkg_path = plugins_dir.join(&id);
    let had_package = std::fs::symlink_metadata(&pkg_path).is_ok();
    if had_package {
        uninstall_plugin(plugins_dir, if purge { None } else { Some(&trash) }, &id)?;
    }
    let retry_flag = if purge { " --purge-data" } else { "" };
    let (store, _) = Store::open(home).with_context(|| {
        if had_package {
            format!(
                "removed package files for `{id}`, but could not open state store to clean up \
                 grant/data (re-run `--plugin uninstall{retry_flag} {id}` to finish)"
            )
        } else {
            format!("could not open state store while uninstalling `{id}`")
        }
    })?;
    let had_grant = store
        .plugin_grant(&id)
        .with_context(|| format!("could not inspect approval grant for `{id}`"))?
        .is_some();
    store
        .remove_plugin_grant(&id)
        .with_context(|| format!("could not remove approval grant for `{id}`"))?;
    if purge {
        let cleared = store
            .plugin_clear_all(&id)
            .with_context(|| format!("could not purge stored data for `{id}`"))?;
        let purged_trash = purge_trashed_plugin_copies(&trash, &id);
        if !had_package && !had_grant && cleared == 0 && purged_trash == 0 {
            bail!("plugin `{id}` is not installed and has no stored grant or data");
        }
        println!("Uninstalled `{id}` and purged {cleared} stored key(s).");
        return Ok(());
    }
    if !had_package && !had_grant {
        bail!("plugin `{id}` is not installed at {}", pkg_path.display());
    }
    println!("Uninstalled `{id}`.");
    Ok(())
}

pub(crate) fn purge_trashed_plugin_copies(trash_dir: &Path, id: &str) -> usize {
    let prefix = format!("plugin-{id}-");
    let Ok(entries) = std::fs::read_dir(trash_dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(&prefix))
            && std::fs::remove_dir_all(entry.path()).is_ok()
        {
            removed += 1;
        }
    }
    removed
}
