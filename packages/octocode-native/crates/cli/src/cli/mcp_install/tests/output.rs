use super::super::{InstallArgs, Scope, client_status, install, list_clients, run};
use super::*;
use octocode_test_support::json_fixture;

/// `path` inside a fresh canonical directory, kept alive by the guard.
fn config_in(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().canonicalize().expect("canonical").join(name);
    (dir, path)
}

fn args(json: bool) -> InstallArgs {
    InstallArgs {
        json,
        ..default_args()
    }
}

/// Every install outcome has an exit and leaves the file as it says, in
/// text as in JSON: a write, an identical reinstall, a differing entry
/// that needs --force, and a dry run that writes nothing.
#[test]
fn install_outcomes_exit_the_same_in_text_and_json() {
    for json in [false, true] {
        let (_dir, path) = config_in("mcp.json");
        let target = home(spec("cursor"), &path);
        let dry = InstallArgs {
            dry_run: true,
            ..args(json)
        };
        assert_eq!(install(&target, &dry).expect("dry run"), 0);
        assert!(!path.exists(), "a dry run writes nothing");
        assert_eq!(install(&target, &args(json)).expect("install"), 0);
        let written = std::fs::read_to_string(&path).expect("written");
        assert_eq!(install(&target, &args(json)).expect("same"), 0);
        assert_eq!(install(&target, &dry).expect("dry run of same"), 0);
        std::fs::write(&path, written.replace("npx", "node")).expect("edit");
        assert_eq!(
            install(&target, &args(json)).expect("different"),
            1,
            "an edited entry needs --force"
        );
        assert_eq!(install(&target, &dry).expect("dry run of different"), 0);
        let force = InstallArgs {
            force: true,
            ..args(json)
        };
        assert_eq!(install(&target, &force).expect("force"), 0);
        assert_eq!(std::fs::read_to_string(&path).expect("restored"), written);
    }
}

/// `--check` passes only on an entry install wrote; `--remove` refuses a
/// custom entry without --force, previews with --dry-run and otherwise
/// deletes, in either output.
#[test]
fn check_and_remove_exit_by_what_the_entry_is() {
    for json in [false, true] {
        let (_dir, path) = config_in("mcp.json");
        let target = home(spec("cursor"), &path);
        let check = InstallArgs {
            check: true,
            ..args(json)
        };
        let remove = InstallArgs {
            remove: true,
            ..args(json)
        };
        assert_eq!(install(&target, &check).expect("absent"), 1);
        assert_eq!(install(&target, &remove).expect("nothing to remove"), 0);
        assert_eq!(install(&target, &args(json)).expect("install"), 0);
        assert_eq!(install(&target, &check).expect("valid"), 0);
        let written = std::fs::read_to_string(&path).expect("written");
        let dry = InstallArgs {
            dry_run: true,
            ..remove
        };
        assert_eq!(install(&target, &dry).expect("dry removal"), 0);
        assert_eq!(std::fs::read_to_string(&path).expect("kept"), written);
        assert_eq!(
            install(
                &target,
                &InstallArgs {
                    remove: true,
                    ..args(json)
                }
            )
            .expect("removal"),
            0
        );
        assert_eq!(install(&target, &check).expect("removed"), 1);

        std::fs::write(
            &path,
            r#"{"mcpServers":{"octocode":{"command":"node","args":["server.js"]}}}"#,
        )
        .expect("custom entry");
        assert_eq!(install(&target, &check).expect("custom"), 1);
        assert_eq!(
            install(
                &target,
                &InstallArgs {
                    remove: true,
                    ..args(json)
                }
            )
            .expect("custom removal"),
            1,
            "an entry install did not write needs --force"
        );
        assert!(
            std::fs::read_to_string(&path)
                .expect("kept")
                .contains("server.js")
        );
        assert_eq!(
            install(
                &target,
                &InstallArgs {
                    remove: true,
                    force: true,
                    ..args(json)
                }
            )
            .expect("forced removal"),
            0
        );
        assert!(
            !std::fs::read_to_string(&path)
                .expect("rewritten")
                .contains("server.js")
        );
    }
}

/// An opencode entry counts as installed only as a local server, and an
/// entry without a launch command never does.
#[test]
fn an_entry_without_its_launch_shape_is_not_valid() {
    let opencode = spec("opencode");
    let keys = opencode.server_keys();
    let (_dir, path) = config_in("opencode.json");
    assert_eq!(
        install(&home(opencode, &path), &args(true)).expect("install"),
        0
    );
    let mut root: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("json");
    assert!(super::super::valid_server(opencode, &root, &keys));
    let entry = keys
        .iter()
        .try_fold(&mut root, |value, key| value.get_mut(key))
        .expect("entry");
    entry["type"] = json!("remote");
    assert!(!super::super::valid_server(opencode, &root, &keys));
    let cursor = spec("cursor");
    assert!(!super::super::valid_server(
        cursor,
        &json_fixture(
            r#"{
                "mcpServers": {"octocode": {"args": ["@octocodeai/octocode-mcp@latest"]}}
            }"#
        ),
        &cursor.server_keys()
    ));
}

/// `--list` names each client's state at a scope: a client without that
/// scope is unsupported, a missing file absent, an unreadable one invalid,
/// an entry install wrote installed and any other `octocode` entry custom.
#[test]
fn list_reports_each_clients_entry_state_at_the_scope() {
    let dir = tempfile::tempdir().expect("cwd");
    let cwd = dir.path().canonicalize().expect("canonical");
    let state = |id: &str| {
        let client = mcp_clients::client(id).expect("client");
        client_status(client, Scope::Workspace, &cwd).status
    };
    assert_eq!(state("cursor"), "absent");
    assert_eq!(state("claude-desktop"), "unsupported");

    std::fs::create_dir_all(cwd.join(".cursor")).expect("cursor dir");
    std::fs::write(cwd.join(".cursor/mcp.json"), "{not json").expect("broken");
    assert_eq!(state("cursor"), "invalid");
    let workspace = Target {
        client: spec("cursor"),
        scope: "workspace".into(),
        path: cwd.join(".cursor/mcp.json"),
        keys: spec("cursor").server_keys(),
    };
    std::fs::remove_file(&workspace.path).expect("remove broken");
    assert_eq!(install(&workspace, &args(true)).expect("install"), 0);
    assert_eq!(state("cursor"), "installed");
    std::fs::write(
        &workspace.path,
        r#"{"mcpServers":{"octocode":{"command":"node","args":["server.js"]}}}"#,
    )
    .expect("custom");
    assert_eq!(state("cursor"), "custom");

    let statuses = mcp_clients::CLIENTS
        .iter()
        .map(|client| client_status(client, Scope::Workspace, &cwd))
        .collect::<Vec<_>>();
    assert!(statuses.iter().any(|row| row.status == "unsupported"));
    for json in [false, true] {
        assert_eq!(list_clients(Scope::Workspace, &statuses, json), 0);
    }
}

/// `--rollback` takes only an existing `.bak` file, previews in text, and
/// reports a restore it cannot make.
#[test]
fn rollback_refuses_what_is_not_a_backup_and_restores_one() {
    let (_dir, path) = config_in("mcp.json");
    let rollback = |backup: &std::path::Path, dry_run: bool, json: bool| {
        run(InstallArgs {
            rollback: Some(backup.to_string_lossy().into_owned()),
            dry_run,
            json,
            ..default_args()
        })
    };
    let backup = path.with_file_name("mcp.json.bak");
    assert_eq!(rollback(&backup, false, false), 2, "a missing backup");
    let other = path.with_file_name("mcp.json.old");
    std::fs::write(&other, "{}").expect("not a backup");
    assert_eq!(rollback(&other, false, false), 2, "not a .bak file");

    std::fs::write(&path, "current").expect("current");
    std::fs::write(&backup, "previous").expect("backup");
    assert_eq!(rollback(&backup, true, false), 0);
    assert_eq!(std::fs::read_to_string(&path).expect("kept"), "current");
    assert_eq!(rollback(&backup, false, true), 0);
    assert_eq!(
        std::fs::read_to_string(&path).expect("restored"),
        "previous"
    );

    let unreadable = path.with_file_name("dir.json.bak");
    std::fs::create_dir(&unreadable).expect("a directory named like a backup");
    assert_eq!(rollback(&unreadable, false, false), 5);
}

/// A request run cannot act on exits 2 before any file is touched: no
/// client, an unknown client, or a scope the client does not have.
#[test]
fn run_refuses_requests_it_cannot_act_on() {
    for json in [false, true] {
        let request = |ide: Option<&str>, scope: Scope| {
            run(InstallArgs {
                ide: ide.map(str::to_owned),
                scope,
                json,
                ..InstallArgs::default()
            })
        };
        // Text without a client on a terminal opens the picker; JSON never does.
        if json {
            assert_eq!(request(None, Scope::Home), 2);
        }
        assert_eq!(request(Some(""), Scope::Home), 2);
        assert_eq!(request(Some("no-such-client"), Scope::Home), 2);
        assert_eq!(request(Some("cursor"), Scope::Local), 2);
    }
}

/// Without a GitHub token, the written entry's next steps say how to add
/// one and link the guide; with one, they keep the plain restart line.
#[test]
fn install_without_a_github_token_says_how_to_add_one() {
    use octocode_providers::github::GITHUB_TOKEN_GUIDE;
    let missing = super::super::apply::next_steps("cursor", true, None, false).join("\n");
    assert!(missing.contains("No GitHub token found"), "{missing}");
    assert!(
        missing.contains("Sign in once:    npx -y @octocodeai/octocode-mcp auth login"),
        "{missing}"
    );
    assert!(
        missing.contains("--ide cursor --pass-env --force"),
        "{missing}"
    );
    assert!(missing.contains(GITHUB_TOKEN_GUIDE), "{missing}");
    assert!(missing.contains("restart cursor"), "{missing}");
    let found = super::super::apply::next_steps("cursor", true, None, true).join("\n");
    assert!(!found.contains("No GitHub token"), "{found}");
    assert!(
        found.contains("restart cursor so it loads the server"),
        "{found}"
    );
    let github_only = super::super::apply::next_steps("cursor", false, None, true).join("\n");
    assert!(github_only.contains("--enable-local true"), "{github_only}");
    // A preset overrides local.enabled, so its hint names a preset instead.
    let preset = super::super::apply::next_steps(
        "cursor",
        false,
        Some(octocode_runtime_base::config::ToolPreset::Github),
        true,
    )
    .join("\n");
    assert!(preset.contains("--preset full"), "{preset}");
    assert!(!preset.contains("--enable-local"), "{preset}");
}

/// `--preset` writes its value into the entry; the entry's preset, kept
/// from an earlier entry too, decides whether it lists local tools.
#[test]
fn install_preset_writes_the_entry_and_decides_its_local_tools() {
    use super::super::{entry_lists_local_tools, tools_preset_env};
    let key = tools_preset_env().expect("preset env");
    let written_spec = super::super::server_spec(&InstallArgs {
        preset: Some("local".into()),
        enable_local: Some(false),
        ..args(false)
    });
    assert_eq!(written_spec.env.get(key).map(String::as_str), Some("local"));
    let lookup = |env: &'static [(&'static str, &'static str)]| {
        move |name: &str| env.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
    };
    for (env, expected) in [
        (
            &[
                ("OCTOCODE_TOOLS_PRESET", "local"),
                ("OCTOCODE_ENABLE_LOCAL", "false"),
            ][..],
            true,
        ),
        (&[("OCTOCODE_TOOLS_PRESET", "full")][..], true),
        (
            &[
                ("OCTOCODE_TOOLS_PRESET", "github"),
                ("OCTOCODE_ENABLE_LOCAL", "true"),
            ][..],
            false,
        ),
        (
            &[
                ("OCTOCODE_TOOLS_PRESET", "default"),
                ("OCTOCODE_ENABLE_LOCAL", "true"),
            ][..],
            true,
        ),
        (&[("OCTOCODE_TOOLS_PRESET", "default")][..], false),
        (&[][..], false),
    ] {
        assert_eq!(entry_lists_local_tools(lookup(env)), expected, "{env:?}");
    }
    let (_dir, path) = config_in("mcp.json");
    let target = home(spec("cursor"), &path);
    std::fs::write(
        &path,
        r#"{"mcpServers":{"octocode":{"command":"npx","env":{"OCTOCODE_TOOLS_PRESET":"github"}}}}"#,
    )
    .expect("seed");
    let force = InstallArgs {
        force: true,
        json: true,
        enable_local: Some(true),
        ..args(true)
    };
    assert_eq!(install(&target, &force).expect("force"), 0);
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("written")).expect("json");
    assert_eq!(
        written["mcpServers"]["octocode"]["env"][key], "github",
        "a preset the user set is kept"
    );
}

/// A reinstall over an entry keeps the env variables the user added (a token,
/// allowed paths) unless the new entry sets them: `--force`, which the next
/// steps suggest, must not delete the token the notice told them to add.
#[test]
fn a_forced_reinstall_keeps_the_env_the_user_added() {
    let (_dir, path) = config_in("mcp.json");
    let target = home(spec("cursor"), &path);
    std::fs::write(
        &path,
        r#"{"mcpServers":{"octocode":{"command":"node","args":["old.js"],"env":{"GITHUB_TOKEN":"kept-token","ALLOWED_PATHS":"/work","OCTOCODE_ENABLE_LOCAL":"false"}}}}"#,
    )
    .expect("seed");
    let force = InstallArgs {
        force: true,
        enable_local: Some(true),
        ..args(false)
    };
    assert_eq!(install(&target, &force).expect("force"), 0);
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("written")).expect("json");
    let entry = &written["mcpServers"]["octocode"];
    assert_eq!(
        entry["command"], "npx",
        "the entry itself is replaced: {entry}"
    );
    assert_eq!(entry["env"]["GITHUB_TOKEN"], "kept-token", "{entry}");
    assert_eq!(entry["env"]["ALLOWED_PATHS"], "/work", "{entry}");
    assert_eq!(
        entry["env"]["OCTOCODE_ENABLE_LOCAL"], "true",
        "what the new entry sets wins: {entry}"
    );
    // Installing again changes nothing: the kept variables are part of the entry.
    assert_eq!(install(&target, &args(false)).expect("same"), 0);
    let again = std::fs::read_to_string(&path).expect("again");
    assert!(again.contains("kept-token"), "{again}");
}

/// A token already in the entry is a token: no notice tells the user to add one.
#[test]
fn a_token_in_the_entry_counts_as_a_github_token() {
    let entry = json!({"command": "npx", "env": {"GITHUB_TOKEN": "t"}});
    assert!(super::super::apply::entry_has_token(
        crate::cli::mcp_clients::EntryShape::Stdio,
        &entry
    ));
    let opencode = json!({"type": "local", "environment": {"GH_TOKEN": "t"}});
    assert!(super::super::apply::entry_has_token(
        crate::cli::mcp_clients::EntryShape::Opencode,
        &opencode
    ));
    let blank = json!({"command": "npx", "env": {"GITHUB_TOKEN": " "}});
    assert!(!super::super::apply::entry_has_token(
        crate::cli::mcp_clients::EntryShape::Stdio,
        &blank
    ));
}

/// `--check` keeps passing an entry install wrote when its launcher is not on
/// `PATH`, but warns, naming the launcher and both fixes, and says so in JSON:
/// without it a user with no Node reads "configured" for an entry the client
/// cannot start. Each runner is looked up by the name its entry gives it.
#[test]
fn check_warns_when_the_entry_launcher_is_not_on_path() {
    use clap::ValueEnum;
    let dir = tempfile::tempdir().expect("bin");
    let bin = dir.path().canonicalize().expect("canonical bin");
    let path_var = std::env::join_paths([&bin]).expect("PATH");
    for method in Method::value_variants().iter().copied() {
        let (_dir, path) = config_in("mcp.json");
        let target = home(spec("cursor"), &path);
        let written = InstallArgs {
            method,
            ..args(true)
        };
        assert_eq!(install(&target, &written).expect("install"), 0);
        let root = mcp_manage::parse_document(
            ConfigFormat::Json,
            &std::fs::read_to_string(&path).expect("written"),
        )
        .expect("parse");
        let launcher = method.name();
        let (report, warning) =
            super::super::apply::check_report(&target, &root, Some(path_var.as_os_str()));
        assert_eq!(report["installed"], true, "{report}");
        assert_eq!(report["launcher"], launcher, "{report}");
        assert_eq!(report["launcherOnPath"], false, "{report}");
        let warning = warning.expect("a missing launcher warns");
        assert!(warning.contains(&format!("`{launcher}`")), "{warning}");
        assert!(
            warning.contains(r#"set "command": "octocode-mcp" and remove "args"."#),
            "the bare native entry: {warning}"
        );
        assert!(!warning.contains(r#""mcp""#), "{warning}");
        assert_eq!(report["warnings"], json!([warning]), "{report}");
        for json in [false, true] {
            let check = InstallArgs {
                check: true,
                ..args(json)
            };
            assert_eq!(
                super::super::apply::report_check(
                    &target,
                    &root,
                    &check,
                    Some(path_var.as_os_str())
                )
                .expect("check"),
                0,
                "a valid entry still passes"
            );
        }
        std::fs::write(bin.join(launcher), "").expect("launcher");
        let (report, warning) =
            super::super::apply::check_report(&target, &root, Some(path_var.as_os_str()));
        assert_eq!(report["launcherOnPath"], true, "{report}");
        assert!(warning.is_none(), "{warning:?}");
        assert!(report.get("warnings").is_none(), "{report}");
    }
    // Node's own runner needs Node: the warning says which version.
    let (_dir, path) = config_in("mcp.json");
    let target = home(spec("cursor"), &path);
    let entry = mcp_manage::default_entry(spec("cursor"), Method::Npx);
    let root = json!({"mcpServers": {"octocode": entry}});
    let (_, warning) = super::super::apply::check_report(&target, &root, None);
    let warning = warning.expect("no PATH at all");
    assert!(warning.contains("Node.js 24.15"), "{warning}");
    // The bare native entry is spelled the way the client's own file spells one.
    for (id, native) in [
        ("codex", r#"set command = "octocode-mcp" and remove args."#),
        ("opencode", r#"set "command": ["octocode-mcp"]."#),
    ] {
        let client = spec(id);
        let (rendered, _) = render_fixture(client, None, &default_args()).expect("render");
        let root = mcp_manage::parse_document(client.format, &rendered).expect("parse");
        let (_, warning) = super::super::apply::check_report(&home(client, &path), &root, None);
        let warning = warning.expect("no PATH at all");
        assert!(warning.contains(native), "{id}: {warning}");
        assert!(!warning.contains(r#""mcp""#), "{id}: {warning}");
    }
}

/// A dry run over an entry that differs says the write needs `--force`, as
/// the real run refuses without it, in text and JSON; with `--force` it
/// replaces the entry, and other outcomes need no `--force`.
#[test]
fn a_dry_run_over_a_differing_entry_says_it_needs_force() {
    let (_dir, path) = config_in("mcp.json");
    let target = home(spec("cursor"), &path);
    let server = mcp_manage::default_entry(target.client, Method::Npx);
    let text = |existing, force| {
        super::super::dry_run::dry_run_text(target.client, &path, &server, existing, force)
    };
    let report =
        |existing, force| super::super::dry_run::dry_run_report(&target, &server, existing, force);
    let refused = text(Existing::Different, false);
    assert!(refused.contains("--force"), "{refused}");
    assert!(!refused.contains("replace the existing"), "{refused}");
    assert_eq!(report(Existing::Different, false)["needsForce"], true);
    let forced = text(Existing::Different, true);
    assert!(forced.contains("replace the existing"), "{forced}");
    assert!(!forced.contains("--force"), "{forced}");
    assert_eq!(report(Existing::Different, true)["needsForce"], false);
    for existing in [Existing::Absent, Existing::Same] {
        assert!(!text(existing, false).contains("--force"));
        assert_eq!(report(existing, false)["needsForce"], false);
    }
    assert_eq!(report(Existing::Same, false)["unchanged"], true);
    assert_eq!(report(Existing::Absent, false)["unchanged"], false);
}

/// The bare native entry the launcher warning suggests (`octocode-mcp`,
/// which the entry rule makes the server for a client) and the explicit one
/// (`octocode-mcp mcp`) are valid entries for `--check`, in every client
/// shape; without `octocode-mcp` on PATH they get the same kind of warning.
#[test]
fn check_accepts_the_native_entry_it_suggests() {
    let dir = tempfile::tempdir().expect("bin");
    let bin = dir.path().canonicalize().expect("canonical bin");
    let empty = std::env::join_paths([&bin]).expect("PATH");
    for (client, document) in [
        (
            "cursor",
            r#"{"mcpServers":{"octocode":{"command":"octocode-mcp","args":["mcp"]}}}"#,
        ),
        (
            "cursor",
            r#"{"mcpServers":{"octocode":{"command":"octocode-mcp"}}}"#,
        ),
        (
            "opencode",
            r#"{"mcp":{"octocode":{"type":"local","command":["octocode-mcp","mcp"]}}}"#,
        ),
        (
            "opencode",
            r#"{"mcp":{"octocode":{"type":"local","command":["octocode-mcp"]}}}"#,
        ),
    ] {
        let (_dir, path) = config_in("config.json");
        std::fs::write(&path, document).expect("seed");
        let target = home(spec(client), &path);
        let root = mcp_manage::parse_document(ConfigFormat::Json, document).expect("parse");
        let (report, warning) =
            super::super::apply::check_report(&target, &root, Some(empty.as_os_str()));
        assert_eq!(report["installed"], true, "{document}: {report}");
        assert_eq!(report["launcherOnPath"], false, "{document}: {report}");
        let warning = warning.expect("octocode-mcp is not on this PATH");
        assert!(
            warning.contains("`npm install -g @octocodeai/octocode-mcp`"),
            "{warning}"
        );
        assert!(
            warning.contains("`npx -y @octocodeai/octocode-mcp install --ide "),
            "{warning}"
        );

        std::fs::write(bin.join("octocode-mcp"), "").expect("stub");
        let (report, warning) =
            super::super::apply::check_report(&target, &root, Some(empty.as_os_str()));
        assert_eq!(report["launcherOnPath"], true, "{document}: {report}");
        assert!(warning.is_none(), "{document}: {warning:?}");
        std::fs::remove_file(bin.join("octocode-mcp")).expect("unstub");
    }
}

/// The native entry is the `octocode-mcp` binary, by name or path (`.exe`
/// included), bare or with `mcp` first: both serve MCP to a client. An entry
/// naming any other binary, or another command of this one, is custom, and
/// `--check` does not pass it.
#[test]
fn check_takes_only_the_octocode_mcp_binary_as_the_native_entry() {
    let (_dir, path) = config_in("mcp.json");
    let target = home(spec("cursor"), &path);
    let installed = |server: serde_json::Value| {
        let root = json!({"mcpServers": {"octocode": server}});
        super::super::apply::check_report(&target, &root, None).0["installed"] == true
    };
    for command in [
        "octocode-mcp",
        "/usr/local/bin/octocode-mcp",
        "C:/tools/octocode-mcp.exe",
    ] {
        assert!(
            installed(json!({"command": command, "args": ["mcp"]})),
            "{command}"
        );
        assert!(
            installed(json!({"command": command, "args": []})),
            "{command}"
        );
        assert!(installed(json!({"command": command})), "{command}");
    }
    assert!(!installed(
        json!({"command": "octocode-mcp", "args": ["serve"]})
    ));
    assert!(!installed(
        json!({"command": "octocode-mcp", "args": ["mcp", 1]})
    ));
    assert!(!installed(
        json!({"command": "octocode-mcp", "args": "mcp"})
    ));
    for command in ["octocode", "/usr/local/bin/octocode", "octocode-mcp-dev"] {
        assert!(
            !installed(json!({"command": command, "args": ["mcp"]})),
            "{command}"
        );
        assert!(!installed(json!({"command": command})), "{command}");
    }
}
