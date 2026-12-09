//! End-to-end window tests for live CLI-to-MCP reconciliation, Extension Bisect mid-trial
//! window close & restart recovery, and post-success-only `git:branch-switched` events.

use std::sync::mpsc::channel;
use std::time::Duration;

use eframe::App as _;
use serde_json::Value;

use super::{App, example, rig, tool_listed};
use crate::agent::{Call, Request, Ticket, handle};
use crate::app::actions::Action;
use crate::host::worker::{JobTicket, ToolCall};

#[test]
fn cli_install_while_window_open_is_immediately_callable_over_mcp_without_restart() {
    let mut rig = rig(&[]);
    assert!(rig.app.plugins.is_empty());

    // Run the real `tinyeditor --plugin install --yes <radar>` CLI against the live open window's `home`!
    let radar_src = example("plugin-radar").to_str().unwrap().to_owned();
    crate::host::cli::run_plugin_cli(
        &rig.home,
        ["install", "--yes", &radar_src]
            .into_iter()
            .map(std::ffi::OsString::from),
    )
    .unwrap();

    // Immediately dispatch an MCP `PluginTool` call to the already-open window BEFORE any focus/disk tick!
    let (reply_tx, reply_rx) = channel();
    let (accepted_tx, accepted_rx) = channel();
    handle(
        &mut rig.app,
        Request {
            ticket: Ticket::default(),
            call: Call::PluginTool(ToolCall {
                plugin_id: "radar".to_owned(),
                tool_name: "scan_markers".to_owned(),
                arguments: serde_json::json!({}),
                ticket: JobTicket::default(),
                reply: reply_tx,
                accepted: accepted_tx,
            }),
        },
    );
    // The call waits for the rediscovery the install set off, never for a restart.
    rig.apply_discovery();
    accepted_rx
        .recv()
        .unwrap()
        .expect("reconciled plugin tool must be accepted once the window rediscovered it");

    let mcp_out = rig
        .answer_of(&reply_rx)
        .expect("MCP call must succeed without window restart");
    let parsed: Value = serde_json::from_str(&mcp_out).unwrap();
    assert!(parsed.get("count").is_some(), "{mcp_out}");
    assert!(tool_listed(&rig.home, "radar"));

    // Run the real `tinyeditor --plugin uninstall --purge-data radar` CLI while the window stays open!
    crate::host::cli::run_plugin_cli(
        &rig.home,
        ["uninstall", "--purge-data", "radar"]
            .into_iter()
            .map(std::ffi::OsString::from),
    )
    .unwrap();

    // `Context` waits for the rediscovery that retires the removed plugin.
    let (ctx_tx, ctx_rx) = channel();
    handle(
        &mut rig.app,
        Request {
            ticket: Ticket::default(),
            call: Call::Context { reply: ctx_tx },
        },
    );
    rig.apply_discovery();
    let ctx_val = ctx_rx.recv().unwrap();
    assert_eq!(ctx_val["plugins"].as_array().map(Vec::len), Some(0));
    assert!(!tool_listed(&rig.home, "radar"));
}

#[test]
fn closing_window_mid_extension_bisect_keeps_all_originally_enabled_plugins_on_restart() {
    let mut rig = rig(&[
        ("plugin-radar", "radar"),
        ("plugin-polyglot", "polyglot"),
        ("plugin-workbench", "workbench"),
    ]);
    rig.grant_without_starting("radar");
    rig.grant_without_starting("workbench");
    // `polyglot` has `permissions = []`, so it is already `Active` without needing a grant!
    assert_eq!(
        rig.app.plugins.iter().filter(|p| p.is_enabled()).count(),
        3,
        "all 3 plugins start enabled"
    );

    // Start Extension Bisect: Step 1 disables 2 of the 3 plugins in-memory for the trial.
    rig.app.start_plugin_bisect();
    assert!(rig.app.bisect.is_some());
    let enabled_mid_bisect = rig.app.plugins.iter().filter(|p| p.is_enabled()).count();
    assert_eq!(enabled_mid_bisect, 1);

    // Close the window mid-trial (`on_exit`), then open a brand-new window on the same `home`.
    let folder = rig.app.root.clone();
    let home = rig.home.clone();
    rig.app.on_exit(None);
    drop(rig.app);

    // Tool index must already list both agent plugins again right after exit!
    assert!(tool_listed(&home, "radar"));
    assert!(tool_listed(&home, "workbench"));

    let mut reopened = App::for_test(home, folder, true);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let msg = reopened
            .rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("plugins discovery on restart");
        if let crate::app::msg::Msg::Plugins(found, errors) = msg {
            reopened.on_plugins(found, &errors);
            break;
        }
    }
    assert_eq!(
        reopened.plugins.iter().filter(|p| p.is_enabled()).count(),
        3,
        "all 3 originally enabled plugins must remain enabled after mid-bisect close"
    );
}

#[test]
fn refused_git_checkout_emits_zero_branch_switched_events_while_valid_checkout_emits_one() {
    let mut rig = rig(&[("plugin-workbench", "workbench")]);
    rig.grant_without_starting("workbench");

    let root = rig.app.root.clone();
    let run_git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .args(args)
            .current_dir(&root)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    };
    run_git(&["init", "-b", "main"]);
    std::fs::write(root.join("conflict.txt"), "base\n").unwrap();
    run_git(&["add", "."]);
    run_git(&["commit", "-m", "init"]);
    run_git(&["checkout", "-b", "feature"]);
    std::fs::write(root.join("conflict.txt"), "feature-version\n").unwrap();
    run_git(&["commit", "-am", "feature change"]);
    run_git(&["checkout", "main"]);
    // Dirty `conflict.txt` on `main` so `git checkout feature` is refused by Git!
    std::fs::write(root.join("conflict.txt"), "dirty-conflicting-main\n").unwrap();

    rig.app.repo = tiny_core::git::Repo::discover_as(&root, false).ok();

    // Attempt refused checkout -> must NOT emit `git:branch-switched`!
    rig.app.actions.push(Action::Checkout("feature".to_owned()));
    rig.app.run_actions();
    let done = rig.wait_for(|m| matches!(m, crate::app::msg::Msg::BranchSwitched { .. }));
    rig.apply(done);
    rig.settle(Duration::from_millis(80));

    let ask_counts = |rig: &mut super::Rig| -> Value {
        let (tx, rx) = channel();
        let (acc_tx, acc_rx) = channel();
        handle(
            &mut rig.app,
            Request {
                ticket: Ticket::default(),
                call: Call::PluginTool(ToolCall {
                    plugin_id: "workbench".to_owned(),
                    tool_name: "inspect_workspace".to_owned(),
                    arguments: serde_json::json!({}),
                    ticket: JobTicket::default(),
                    reply: tx,
                    accepted: acc_tx,
                }),
            },
        );
        acc_rx.recv().unwrap().unwrap();
        serde_json::from_str(&rig.answer_of(&rx).unwrap()).unwrap()
    };

    let after_refused = ask_counts(&mut rig);
    assert_eq!(
        after_refused["event_counts"]["git:branch-switched"],
        Value::Null,
        "refused checkout must emit 0 git:branch-switched events: {after_refused}"
    );

    // Clean the conflict and checkout `feature` -> MUST emit `git:branch-switched` once!
    std::fs::write(root.join("conflict.txt"), "base\n").unwrap();
    rig.app.actions.push(Action::Checkout("feature".to_owned()));
    rig.app.run_actions();
    let ok_switch = rig.wait_for(|m| matches!(m, crate::app::msg::Msg::BranchSwitched { .. }));
    rig.apply(ok_switch);
    rig.settle(Duration::from_millis(80));

    let after_ok = ask_counts(&mut rig);
    assert_eq!(
        after_ok["event_counts"]["git:branch-switched"], 1,
        "successful checkout must emit 1 git:branch-switched event: {after_ok}"
    );
}
