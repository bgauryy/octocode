use super::super::config_view::on_path;
use super::super::mcp_clients::{ClientSpec, ConfigFormat, EntryShape};
use super::super::mcp_manage::{self, Method, Target};
use super::super::tool_package::ToolPackage;
use super::{
    Existing, InstallArgs, already_installed, command_line, dry_run_report, dry_run_text,
    entry_lists_local_tools, entry_preset, server_spec,
};
use octocode_runtime_base::config::ToolPreset;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub(super) fn rollback_destination(backup: &Path) -> PathBuf {
    let name = backup
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let Some(without_bak) = name.strip_suffix(".bak") else {
        return backup.to_path_buf();
    };
    if without_bak.is_empty() || without_bak == "." || without_bak == ".." {
        return backup.to_path_buf();
    }
    // `backup_path(".claude.json")` writes `..claude.json.bak` (`strip_prefix('.')` ->
    // `.claude.json`), while a manual `.claude.json.bak` also targets `.claude.json`
    // (never `claude.json`, which no client reads).
    if without_bak == ".claude.json" {
        return backup.with_file_name(".claude.json");
    }
    // A hidden backup is the rolling `.{name}.bak`; otherwise `{name}.bak`.
    if let Some(stripped) = without_bak.strip_prefix('.')
        && !stripped.is_empty()
        && stripped != "."
    {
        return backup.with_file_name(stripped);
    }
    backup.with_file_name(without_bak)
}

pub(super) fn is_valid_rollback_target(backup: &Path, dest: &Path) -> bool {
    if dest == backup {
        return false;
    }
    let Some(ext) = dest.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    if !matches!(ext, "json" | "jsonc" | "toml") {
        return false;
    }
    let Some(stem) = dest.file_stem().and_then(|value| value.to_str()) else {
        return false;
    };
    if stem.is_empty() || stem == "." || stem == ".." {
        return false;
    }
    let check_dir = dest.parent().and_then(|parent| {
        std::fs::canonicalize(parent)
            .ok()
            .or_else(|| Some(parent.to_path_buf()))
    });
    let Some(dir) = check_dir else {
        return false;
    };
    const FORBIDDEN_UNIX_PREFIXES: &[&str] = &[
        "/etc",
        "/private/etc",
        "/bin",
        "/sbin",
        "/usr",
        "/lib",
        "/lib64",
        "/boot",
        "/proc",
        "/sys",
        "/dev",
        "/System",
        "/Library/LaunchDaemons",
    ];
    if FORBIDDEN_UNIX_PREFIXES
        .iter()
        .any(|prefix| dir.starts_with(prefix))
    {
        return false;
    }
    if let Some(system_root) = std::env::var_os("SystemRoot")
        && !system_root.is_empty()
        && dir.starts_with(Path::new(&system_root))
    {
        return false;
    }
    true
}

pub(super) fn install(target: &Target, args: &InstallArgs) -> Result<u8, String> {
    use octocode_runtime_base::config::{
        config_revision, read_private_config, replace_private_config,
    };
    let (client, config_path, keys) = (target.client, target.path.as_path(), &target.keys);
    let original = read_private_config(config_path)
        .map_err(|error| format!("Cannot safely read agent configuration: {error}"))?;
    let root = mcp_manage::parse_document(client.format, original.as_deref().unwrap_or(""))?;
    if args.check {
        return report_check(target, &root, args, std::env::var_os("PATH").as_deref());
    }
    if args.remove {
        return remove(target, original.as_deref(), &root, args);
    }
    let spec = server_spec(args);
    let current = mcp_manage::entry_at(client, &root, keys);
    let server = with_kept_env(
        client.shape,
        mcp_manage::server_entry(client.shape, &spec),
        current,
    );
    // Whether the written entry itself, kept variables included, turns the
    // local tools on; without it the server lists them only when the user's
    // settings do.
    let entry_env = |key: &str| {
        server
            .get(client.shape.env_key())
            .and_then(|env| env.get(key))
            .and_then(Value::as_str)
    };
    let local_tools = entry_lists_local_tools(entry_env);
    let preset = entry_preset(entry_env);
    let github_token = args.github_token || entry_has_token(client.shape, &server);
    let existing = Existing::of(current, &server);
    if existing != Existing::Absent && !args.force && !args.dry_run {
        return already_installed(config_path, args, existing);
    }
    let rendered = mcp_manage::render_document(
        client,
        original.as_deref().unwrap_or(""),
        keys,
        Some(&server),
    )?;
    if args.dry_run {
        if args.json {
            return Ok(super::super::write_json(&dry_run_report(
                target, &server, existing, args.force,
            )));
        }
        println!(
            "{}",
            dry_run_text(client, config_path, &server, existing, args.force)
        );
        return Ok(0);
    }
    // An existing agent file keeps its previous content in the rolling backup.
    let (_, backed_up) = replace_private_config(
        config_path,
        &config_revision(original.as_deref()),
        &rendered,
        original.is_some(),
    )
    .map_err(|error| error.to_string())?;
    if args.json {
        return Ok(super::super::write_json(
            &json!({"success":true,"ide":client.id,"scope":target.scope,"configPath":config_path,"backupPath":backed_up,"localTools":local_tools,"githubToken":github_token}),
        ));
    }
    println!(
        "Installed octocode MCP for {} at {}",
        client.id,
        config_path.display()
    );
    for line in next_steps(client.id, local_tools, preset, github_token) {
        println!("{line}");
    }
    Ok(0)
}

/// `server` with each env variable of the entry it replaces that it does not
/// set itself: a token or allowed path the user added survives a reinstall,
/// `--force` included, while what this install sets wins.
fn with_kept_env(shape: EntryShape, mut server: Value, current: Option<&Value>) -> Value {
    let key = shape.env_key();
    let kept = current
        .and_then(|entry| entry.get(key))
        .and_then(Value::as_object)
        .filter(|kept| !kept.is_empty());
    if let (Some(kept), Some(entry)) = (kept, server.as_object_mut()) {
        let env = entry.entry(key).or_insert_with(|| json!({}));
        if let Some(env) = env.as_object_mut() {
            for (name, value) in kept {
                env.entry(name.clone()).or_insert_with(|| value.clone());
            }
        }
    }
    server
}

/// Whether `entry` carries a GitHub token in its env, as the server it
/// starts would read one.
pub(super) fn entry_has_token(shape: EntryShape, entry: &Value) -> bool {
    octocode_runtime_base::config::ENV_TOKEN_VARS
        .iter()
        .any(|name| {
            entry
                .get(shape.env_key())
                .and_then(|env| env.get(*name))
                .and_then(Value::as_str)
                .is_some_and(|token| !token.trim().is_empty())
        })
}

/// What a written entry for `client` leaves to do: turn on the local tools
/// if the entry does not (through its preset when it names one, which
/// overrides `local.enabled`), then restart the client, first adding a
/// GitHub token when none is found.
pub(super) fn next_steps(
    client: &str,
    local_tools: bool,
    preset: Option<ToolPreset>,
    github_token: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    match (local_tools, preset) {
        (true, _) => {}
        (false, Some(preset)) => lines.push(format!(
            "This entry's tool preset ({preset}) lists no local tools. To search and read code on this machine, run `octocode-mcp install --ide {client} --preset full --force`, or `--preset local` for the local tools alone."
        )),
        (false, None) => lines.push(format!(
            "This entry lists the GitHub and package tools. To also search and read code on this machine, run `octocode-mcp install --ide {client} --enable-local true --force` (or `--preset full` for every tool), or `octocode-mcp config set local.enabled true` for every client."
        )),
    }
    if github_token {
        lines.push(format!(
            "Next: restart {client} so it loads the server; check GitHub access with `octocode-mcp auth status`."
        ));
    } else {
        lines.extend(crate::cli::token_notice::install_notice(client));
    }
    lines
}

/// `install --remove`: delete the Octocode entry, keeping the previous file
/// in the rolling backup. No entry is a successful no-op; an entry install
/// did not write needs `--force`, as overwriting one does.
pub(super) fn remove(
    target: &Target,
    original: Option<&str>,
    root: &Value,
    args: &InstallArgs,
) -> Result<u8, String> {
    use octocode_runtime_base::config::{config_revision, replace_private_config};
    let (client, config_path) = (target.client, target.path.as_path());
    let report = |value: Value| super::super::write_json(&value);
    let Some(entry) = mcp_manage::entry_at(client, root, &target.keys) else {
        if args.json {
            return Ok(report(
                json!({"success":true,"removed":false,"ide":client.id,"scope":target.scope,"configPath":config_path}),
            ));
        }
        eprintln!(
            "No octocode entry for {} at {}; nothing to remove",
            client.id,
            config_path.display()
        );
        return Ok(0);
    };
    if !args.force && !valid_server(client, root, &target.keys) {
        if args.json {
            let written = report(
                json!({"success":false,"removed":false,"custom":true,"ide":client.id,"scope":target.scope,"configPath":config_path}),
            );
            return Ok(if written == 0 { 1 } else { written });
        }
        eprintln!(
            "The octocode entry in {} was not written by install; pass --force to remove it",
            config_path.display()
        );
        return Ok(1);
    }
    if args.dry_run {
        if args.json {
            return Ok(report(
                json!({"success":true,"dryRun":true,"remove":true,"ide":client.id,"scope":target.scope,"configPath":config_path,"entry":mcp_manage::projection(client,Some(entry))}),
            ));
        }
        println!(
            "Dry run for {}: nothing written.\n  config   {}\n  action   remove the octocode entry\nRun without --dry-run to remove it.",
            client.id,
            config_path.display()
        );
        return Ok(0);
    }
    let rendered = mcp_manage::render_document(client, original.unwrap_or(""), &target.keys, None)?;
    let (_, backed_up) =
        replace_private_config(config_path, &config_revision(original), &rendered, true)
            .map_err(|error| error.to_string())?;
    if args.json {
        return Ok(report(
            json!({"success":true,"removed":true,"ide":client.id,"scope":target.scope,"configPath":config_path,"backupPath":backed_up}),
        ));
    }
    println!(
        "Removed octocode MCP for {} from {}",
        client.id,
        config_path.display()
    );
    if let Some(backup) = backed_up {
        println!("Undo: octocode-mcp install --rollback {}", backup.display());
    }
    println!("Next: restart {} so it unloads the server.", client.id);
    Ok(0)
}

pub(in super::super) fn valid_server(client: &ClientSpec, root: &Value, keys: &[String]) -> bool {
    let Some(server) = mcp_manage::entry_at(client, root, keys) else {
        return false;
    };
    if mcp_manage::entry_enabled(client, root, server) == Some(false) {
        return false;
    }
    if match client.shape {
        EntryShape::Opencode => server.get("type").and_then(Value::as_str) != Some("local"),
        EntryShape::Stdio | EntryShape::Untyped => false,
    } {
        return false;
    }
    let Some((command, args)) = command_line(client.shape, server) else {
        return false;
    };
    if is_native(command, args) {
        return true;
    }
    let Some(method) = Method::of_command(command) else {
        return false;
    };
    args.iter().all(Value::is_string)
        && args.iter().any(|arg| {
            arg.as_str()
                .is_some_and(|value| value == "octocode-mcp" || value.starts_with("octocode-mcp@"))
        })
        && (method != Method::Pnpm || args.first().and_then(Value::as_str) == Some("dlx"))
}

/// The native entry the MCP guide documents and the launcher warning
/// suggests: the `octocode-mcp` binary (by name or path), bare (the entry
/// rule serves MCP to a client) or with `mcp` first.
fn is_native(command: &str, args: &[Value]) -> bool {
    Path::new(command).file_stem().and_then(OsStr::to_str) == Some(ToolPackage::Research.cli())
        && (args.is_empty() || args.first().and_then(Value::as_str) == Some("mcp"))
        && args.iter().all(Value::is_string)
}

/// The `--check` warning for a native entry whose `octocode-mcp` binary is
/// not on `PATH`: how to install it, or the npx entry that needs only Node.js.
fn missing_native(client: &ClientSpec, command: &str) -> String {
    format!(
        "Warning: this entry starts the server with `{command}`, which is not on this shell's PATH, so {id} cannot start it. Install it with `npm install -g {package}`, or run `{launch} install --ide {id} --force` for an entry that needs only Node.js 22 or later.",
        id = client.id,
        package = ToolPackage::Research.cli(),
        launch = ToolPackage::Research.launch(),
    )
}

/// Each name a launcher can have in a `PATH` directory: on Windows a bare
/// `npx` also starts its `npx.cmd` shim, as [`Method::of_command`] reads it.
const LAUNCHER_SUFFIXES: &[&str] = if cfg!(windows) {
    &["", ".cmd", ".exe"]
} else {
    &[""]
};

/// Whether the launcher an entry names (`npx`, `npx.cmd`, a path to one) is
/// there to start: a path as itself, a bare name in an absolute directory of
/// `path`, a `PATH` value the client is taken to share.
fn launcher_found(command: &str, path: Option<&OsStr>) -> bool {
    let named = Path::new(command);
    if named.components().count() > 1 {
        return named.is_file();
    }
    path.is_some_and(|path| {
        LAUNCHER_SUFFIXES
            .iter()
            .any(|suffix| on_path(&format!("{command}{suffix}"), path).is_some())
    })
}

/// The `--check` warning for an entry whose launcher `command` is not on
/// `PATH`: the client cannot start the server, so it says what provides the
/// launcher, or the bare native entry that needs none (the entry rule serves
/// MCP to a client), in the client's format.
fn missing_launcher(client: &ClientSpec, command: &str, method: Method) -> String {
    let provider = match method {
        Method::Npx => "Node.js 24.15 or later (it provides npx)",
        Method::Bunx => "Bun (it provides bunx)",
        Method::Pnpm => "pnpm on Node.js 24.15 or later",
    };
    let cli = ToolPackage::Research.cli();
    let native = match (client.format, client.shape) {
        (ConfigFormat::Toml, _) => format!(r#"command = "{cli}" and remove args"#),
        (ConfigFormat::Json, EntryShape::Opencode) => format!(r#""command": ["{cli}"]"#),
        (ConfigFormat::Json, EntryShape::Stdio | EntryShape::Untyped) => {
            format!(r#""command": "{cli}" and remove "args""#)
        }
    };
    format!(
        "Warning: this entry starts the server with `{command}`, which is not on this shell's PATH, so {} cannot start it. Install {provider}, or use the native binary with `{cli}` on PATH: set {native}.",
        client.id
    )
}

/// What `install --check` found: the report `--json` prints and, for an
/// entry install wrote whose launcher `path` cannot start, the warning. The
/// entry stays valid either way: the check reads the config, not the client.
pub(super) fn check_report(
    target: &Target,
    root: &Value,
    path: Option<&OsStr>,
) -> (Value, Option<String>) {
    let client = target.client;
    let valid = valid_server(client, root, &target.keys);
    let launcher = mcp_manage::entry_at(client, root, &target.keys)
        .filter(|_| valid)
        .and_then(|server| command_line(client.shape, server))
        .map(|(command, _)| command);
    let on_path = launcher.map(|command| launcher_found(command, path));
    let warning =
        launcher.filter(|_| on_path == Some(false)).map(|command| {
            match Method::of_command(command) {
                Some(method) => missing_launcher(client, command, method),
                None => missing_native(client, command),
            }
        });
    let mut report = json!({"success": valid, "check": true, "ide": client.id, "scope": target.scope, "configPath": target.path, "installed": valid, "launcher": launcher, "launcherOnPath": on_path});
    if let Some(warning) = &warning {
        report["warnings"] = json!([warning]);
    }
    (report, warning)
}

/// `install --check`: exit 0 for an entry install wrote, 1 otherwise; a
/// launcher `path` lacks only adds the warning.
pub(super) fn report_check(
    target: &Target,
    root: &Value,
    args: &InstallArgs,
    path: Option<&OsStr>,
) -> Result<u8, String> {
    let (report, warning) = check_report(target, root, path);
    let valid = report["installed"] == true;
    let exit = if valid { 0 } else { 1 };
    if args.json {
        let written = super::super::write_json(&report);
        return Ok(if written == 0 { exit } else { written });
    }
    let (ide, config_path) = (target.client.id, target.path.display());
    if valid {
        println!("Octocode MCP is configured for {ide} at {config_path}");
    } else {
        eprintln!("No valid Octocode MCP entry for {ide} at {config_path}");
    }
    if let Some(warning) = warning {
        eprintln!("{warning}");
    }
    Ok(exit)
}
