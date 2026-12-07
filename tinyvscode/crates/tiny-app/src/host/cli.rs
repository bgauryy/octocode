//! Headless `--plugin` CLI subcommands (`list`, `install`, `uninstall`, `keygen`, `sign`, `check`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use tiny_config::{ConfigFile, Store};
use tiny_plugin::package::{PackageSource, stage_install, uninstall_plugin};
use tiny_plugin::sig::{generate_keypair, sign_directory, verify_directory};

use super::tool_index::reconcile_agent_tools_index;
use super::triggers::{build_grant, discover_plugins};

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
        // The index is rewritten even after a failed step: the folder or grant may have changed.
        "install" | "add" => cmd_install(home, &plugins_dir, &config, args).and(sync_tool_index(
            home,
            &plugins_dir,
            &config.plugins.trusted_keys,
        )),
        "uninstall" | "remove" | "rm" => cmd_uninstall(home, &plugins_dir, args).and(
            sync_tool_index(home, &plugins_dir, &config.plugins.trusted_keys),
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
                 tinyeditor --plugin keygen [out_dir]\n  \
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
            super::triggers::PluginRuntimeState::Disabled => "disabled",
            super::triggers::PluginRuntimeState::NeedsApproval { .. } => "needs-approval",
            super::triggers::PluginRuntimeState::Faulted(_) => "faulted",
            super::triggers::PluginRuntimeState::PendingTrigger
            | super::triggers::PluginRuntimeState::Active => "enabled",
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
    let manifest = staged.manifest.clone();
    let trust = staged.trust.clone();
    let manifest_sha = staged.manifest_sha256.clone();
    let (dest, _) = staged.commit(plugins_dir)?;
    if (!needs_consent || yes)
        && let Ok((store, _)) = Store::open(home)
    {
        let grant = build_grant(&manifest, &trust, &manifest_sha, true);
        store.set_plugin_grant(&manifest.id, &grant)?;
    }
    if needs_consent && !yes {
        println!(
            "Installed to {} (pending permission approval in Extension Manager, or pass `--yes`).",
            dest.display()
        );
    } else {
        println!(
            "Installed and enabled `{}` at {}",
            manifest.id,
            dest.display()
        );
    }
    Ok(())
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
    let trash = home.join("trash");
    uninstall_plugin(plugins_dir, Some(&trash), &id)?;
    if let Ok((store, _)) = Store::open(home) {
        let _ = store.remove_plugin_grant(&id);
        if purge {
            let cleared = store.plugin_clear_all(&id)?;
            println!("Uninstalled `{id}` and purged {cleared} stored key(s).");
            return Ok(());
        }
    }
    println!("Uninstalled `{id}`.");
    Ok(())
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin keygen` prints generated key files and public key to standard output"
)]
fn cmd_keygen(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let out_dir = args
        .next()
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    std::fs::create_dir_all(&out_dir)
        .with_context(|| format!("could not create {}", out_dir.display()))?;
    let (seed_b64, pub_b64, fp) = generate_keypair()?;
    let key_path = out_dir.join("publisher.key");
    let pub_path = out_dir.join("publisher.pub");
    std::fs::write(&key_path, format!("{seed_b64}\n"))?;
    std::fs::write(&pub_path, format!("{pub_b64}\n"))?;
    println!("Key ID:      author:{fp}");
    println!("Public key:  {pub_b64}");
    println!("Wrote {} and {}", pub_path.display(), key_path.display());
    Ok(())
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin sign` prints signature details to standard output"
)]
fn cmd_sign(mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let dir = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("`--plugin sign` needs <plugin_dir> <private_key_file>"))?;
    let key_file = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("`--plugin sign` needs <private_key_file>"))?;
    let seed = std::fs::read_to_string(&key_file)
        .with_context(|| format!("could not read {}", key_file.display()))?;
    let sig = sign_directory(&dir, seed.trim(), None)?;
    println!(
        "Signed {} (key_id={}, sha256={})",
        dir.display(),
        sig.key_id,
        sig.package_sha256
    );
    Ok(())
}

#[expect(
    clippy::print_stdout,
    reason = "`--plugin check` prints verification summary to standard output"
)]
fn cmd_check(trusted_keys: &[String], mut args: impl Iterator<Item = OsString>) -> Result<()> {
    let dir = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("`--plugin check` needs <plugin_dir>"))?;
    let (sha, trust) = verify_directory(&dir, trusted_keys)?;
    let plugin = tiny_plugin::Plugin::from_folder(&dir, Box::new(tiny_plugin::NoHost))?;
    plugin.validate_module_imports()?;
    let m = plugin.manifest();
    println!(
        "OK: {} ({}) v{} [{}] sha256={sha}",
        m.name,
        m.id,
        m.version,
        trust.badge_label()
    );
    Ok(())
}
