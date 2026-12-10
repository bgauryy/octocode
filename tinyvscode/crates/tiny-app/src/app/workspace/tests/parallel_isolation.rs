//! Multi-workspace parallel isolation tests: shared global `BuildSemaphore` across warm
//! workspaces, WASM plugin `AppHost` rebinding across workspace switches, and live parked SCM
//! `Msg::Status` updates.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::json;
use tiny_core::agent::exec::{ExecGovernor, ExecSpec};
use tiny_core::config::WorkspaceSpec;

use crate::app::{App, Msg};
use crate::host::triggers::PluginRuntimeState;
use crate::host::worker::JobTicket;

fn init_git_repo(dir: &Path) {
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir)
        .status()
        .unwrap();
    Command::new("git")
        .args(["config", "user.email", "test@example.com"])
        .current_dir(dir)
        .status()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(dir)
        .status()
        .unwrap();
    std::fs::write(dir.join("README.md"), "init\n").unwrap();
    Command::new("git")
        .args(["add", "README.md"])
        .current_dir(dir)
        .status()
        .unwrap();
    Command::new("git")
        .args(["commit", "-q", "-m", "init"])
        .current_dir(dir)
        .status()
        .unwrap();
}

#[cfg(unix)]
#[test]
fn active_and_parked_workspaces_share_one_build_semaphore_across_parallel_repos() {
    let tmp = tempfile::TempDir::new().unwrap();
    let home = tmp.path().join("home");
    let ws_a = tmp.path().join("repo-a");
    let ws_b = tmp.path().join("repo-b");
    let ws_c = tmp.path().join("repo-c");
    for ws in [&ws_a, &ws_b, &ws_c] {
        std::fs::create_dir_all(ws).unwrap();
    }

    let mut app = App::for_test(home, ws_a.clone(), true);
    app.config.agent.max_concurrent_builds = 1;
    app.apply_agent();
    let sem_root = Arc::clone(&app.build_semaphore);
    assert_eq!(sem_root.max_slots(), 1);

    app.switch_workspace(WorkspaceSpec::SingleFolder(ws_b.clone()));
    app.switch_workspace(WorkspaceSpec::SingleFolder(ws_c.clone()));
    assert_eq!(app.parked_count(), 2);

    let sem_active = app.agent.shared_build_semaphore(1);
    assert!(Arc::ptr_eq(&sem_root, &sem_active));
    for parked in &mut app.parked_workspaces {
        let sem_parked = parked.agent.shared_build_semaphore(1);
        assert!(
            Arc::ptr_eq(&sem_root, &sem_parked),
            "parked workspace {} created an independent BuildSemaphore",
            parked.spec.display_name()
        );
    }

    // Prove two parallel governors across Repo A (parked) and Repo C (active) serialize heavy builds.
    let gov_a = ExecGovernor::with_semaphore(Arc::clone(&sem_root), Duration::from_secs(10));
    let gov_c = ExecGovernor::with_semaphore(sem_active, Duration::from_secs(10));
    let log = tmp.path().join("cross-ws-sem.log");
    let cmd_a = format!(
        "# cargo check\nprintf 'ENTER A\\n' >> \"{0}\"; sleep 0.12; printf 'EXIT A\\n' >> \"{0}\"",
        log.display()
    );
    let cmd_c = format!(
        "# cargo test\nprintf 'ENTER C\\n' >> \"{0}\"; sleep 0.05; printf 'EXIT C\\n' >> \"{0}\"",
        log.display()
    );
    let ta = gov_a
        .create(ExecSpec {
            command: cmd_a,
            args: None,
            cwd: ws_a,
            env: Vec::new(),
            output_byte_limit: None,
            wall_timeout: None,
        })
        .unwrap();
    let tc = gov_c
        .create(ExecSpec {
            command: cmd_c,
            args: None,
            cwd: ws_c,
            env: Vec::new(),
            output_byte_limit: None,
            wall_timeout: None,
        })
        .unwrap();
    assert_eq!(
        gov_a
            .wait_for_exit(&ta, Duration::from_secs(5))
            .unwrap()
            .exit_code,
        Some(0)
    );
    assert_eq!(
        gov_c
            .wait_for_exit(&tc, Duration::from_secs(5))
            .unwrap()
            .exit_code,
        Some(0)
    );
    let events: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let (mut active, mut peak) = (0usize, 0usize);
    for line in &events {
        if line.starts_with("ENTER ") {
            active += 1;
            peak = peak.max(active);
        } else if line.starts_with("EXIT ") {
            active = active.saturating_sub(1);
        }
    }
    assert_eq!(
        peak, 1,
        "cross-workspace heavy builds ran concurrently ({peak}): {events:?}"
    );
}

#[test]
fn switching_workspaces_rebinds_wasm_plugin_worker_to_new_workspace_root() {
    let tmp = tempfile::TempDir::new().unwrap();
    let home = tmp.path().join("home");
    let ws_a = tmp.path().join("ws-alpha");
    let ws_b = tmp.path().join("ws-beta");
    std::fs::create_dir_all(&ws_a).unwrap();
    std::fs::create_dir_all(&ws_b).unwrap();
    init_git_repo(&ws_a);
    init_git_repo(&ws_b);
    std::fs::write(ws_a.join("alpha.rs"), "// TODO: alpha_only_marker\n").unwrap();
    std::fs::write(ws_b.join("beta.rs"), "// FIXME: beta_only_marker\n").unwrap();

    // Stage `plugin-radar` into `<home>/plugins/radar`.
    let radar_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-radar");
    let plugins_dir = home.join("plugins");
    let staged = tiny_core::plugin::package::stage_install(
        &plugins_dir,
        &tiny_core::plugin::package::PackageSource::LocalDir {
            path: radar_src,
            dev_link: false,
        },
        None,
        &[],
    )
    .unwrap();
    staged.commit(&plugins_dir).unwrap();

    let mut app = App::for_test(home, ws_a, true);
    // Drain initial background plugin discovery from `App::for_test`, then persist approval grant.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !app.plugins.iter().any(|p| p.id == "radar") {
        assert!(std::time::Instant::now() < deadline, "radar not discovered");
        app.receive();
        std::thread::sleep(Duration::from_millis(5));
    }
    let radar_idx = app.plugins.iter().position(|p| p.id == "radar").unwrap();
    let grant = crate::host::triggers::build_grant(
        &app.plugins[radar_idx].manifest,
        &app.plugins[radar_idx].trust,
        &app.plugins[radar_idx].manifest_sha256,
        true,
    );
    app.store
        .as_ref()
        .unwrap()
        .set_plugin_grant("radar", &grant)
        .unwrap();
    app.plugins[radar_idx].state = PluginRuntimeState::PendingTrigger;

    let await_tool = |app: &mut App, rx: std::sync::mpsc::Receiver<anyhow::Result<String>>| {
        let dl = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            app.receive();
            match rx.try_recv() {
                Ok(res) => return res.unwrap(),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    panic!("plugin tool channel disconnected before answering")
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            assert!(
                std::time::Instant::now() < dl,
                "timed out awaiting plugin tool"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    // 1. Activate and run `scan_markers` in Workspace A (`alpha.rs`).
    let (tx1, rx1) = channel();
    app.queue_agent_tool(
        "radar",
        "scan_markers",
        json!({}),
        JobTicket::default(),
        tx1,
    )
    .unwrap();
    let ans1 = await_tool(&mut app, rx1);
    assert!(ans1.contains("alpha.rs"), "expected alpha.rs in A: {ans1}");
    assert!(!ans1.contains("beta.rs"), "unexpected beta.rs in A: {ans1}");
    let gen_a = app.plugins[radar_idx].generation;

    // 2. Switch to Workspace B (`ws-beta`): worker from A MUST retire and re-bind to `ws-beta`!
    app.switch_workspace(WorkspaceSpec::SingleFolder(ws_b));
    assert_ne!(
        app.plugins[radar_idx].generation, gen_a,
        "plugin worker generation must advance on workspace switch"
    );

    let (tx2, rx2) = channel();
    app.queue_agent_tool(
        "radar",
        "scan_markers",
        json!({}),
        JobTicket::default(),
        tx2,
    )
    .unwrap();
    let ans2 = await_tool(&mut app, rx2);
    assert!(
        ans2.contains("beta.rs"),
        "expected switched plugin host to read Workspace B (`beta.rs`), got: {ans2}"
    );
    assert!(
        !ans2.contains("alpha.rs"),
        "plugin worker leaked stale Workspace A (`alpha.rs`) after switch: {ans2}"
    );
}

#[test]
fn parked_workspace_absorbs_background_git_status_updates_cleanly() {
    let tmp = tempfile::TempDir::new().unwrap();
    let home = tmp.path().join("home");
    let repo_a = tmp.path().join("repo-a");
    let repo_b = tmp.path().join("repo-b");
    std::fs::create_dir_all(&repo_a).unwrap();
    std::fs::create_dir_all(&repo_b).unwrap();
    init_git_repo(&repo_a);
    init_git_repo(&repo_b);

    let mut app = App::for_test(home, repo_a.clone(), true);
    let spec_a = app.workspace_spec.clone();
    app.switch_workspace(WorkspaceSpec::SingleFolder(repo_b));
    assert_eq!(app.parked_count(), 1);

    // Mutate `repo_a` while it is parked in the background and push its fresh git status onto its queue.
    std::fs::write(repo_a.join("new_feature.rs"), "pub fn run() {}\n").unwrap();
    let fresh_status = app.parked_workspaces[0]
        .repo
        .as_ref()
        .unwrap()
        .status()
        .unwrap();
    app.parked_workspaces[0]
        .tx
        .send(Msg::Status(Ok(fresh_status)))
        .unwrap();
    app.poll_parked_workspaces();

    // Switch back to `repo_a`: `app.status` already holds `new_feature.rs` without waiting!
    app.switch_workspace(spec_a);
    assert!(
        app.status
            .changes
            .iter()
            .any(|c| c.path == Path::new("new_feature.rs")),
        "expected parked git status to retain `new_feature.rs`, got: {:?}",
        app.status.changes
    );
}

#[test]
fn parking_and_closing_workspaces_trims_caches_coalesces_acp_chunks_and_frees_egui_state() {
    use eframe::egui::Id;
    use eframe::egui::text_edit::TextEditState;
    use tiny_core::agent::acp::AcpEvent;

    let tmp = tempfile::TempDir::new().unwrap();
    let home = tmp.path().join("home");
    let ws_a = tmp.path().join("ws-a");
    let ws_b = tmp.path().join("ws-b");
    std::fs::create_dir_all(&ws_a).unwrap();
    std::fs::create_dir_all(&ws_b).unwrap();
    let file_a = ws_a.join("main.rs");
    std::fs::write(&file_a, "fn main() {}\n").unwrap();

    let mut app = App::for_test(home, ws_a.clone(), true);
    let spec_a = app.workspace_spec.clone();
    let key_a = spec_a.storage_key();

    // Open an editor tab, record an undo step, render once so egui stores TextEditState, and load files.
    let mut ed = crate::editor::files::Editor::open(&file_a).unwrap();
    let ed_id = ed.id;
    let text_id = Id::unique(("editor-text", ed_id));
    ed.text.push_str("// edit\n");
    ed.changed(std::time::Instant::now());
    ed.save(true).unwrap();
    app.tabs.push(crate::app::Tab::Editor(ed));
    app.files = (0..2_000).map(|i| format!("src/mod_{i}.rs")).collect();

    TextEditState::default().store(&app.ctx, text_id);
    assert!(TextEditState::load(&app.ctx, text_id).is_some());

    // Park ws_a by switching to ws_b: file list and History `seen` buffer must be trimmed!
    app.switch_workspace(WorkspaceSpec::SingleFolder(ws_b.clone()));
    assert!(
        app.parked_workspaces[0].files.is_empty(),
        "parked workspace must drop transient Quick Open file vector"
    );
    if let crate::app::Tab::Editor(parked_ed) = &app.parked_workspaces[0].tabs[0] {
        assert_eq!(
            parked_ed.history.retained_seen_capacity(),
            0,
            "parked editor History must release full-file seen copy"
        );
    }

    // Stream 500 ACP AgentChunk deltas into the parked workspace: must coalesce into 1 entry!
    app.parked_workspaces[0].agent.acp.connection_id = 42;
    for _ in 0..500 {
        app.parked_workspaces[0]
            .tx
            .send(Msg::Acp(
                42,
                AcpEvent::AgentChunk {
                    session_id: "s1".into(),
                    text: "tok ".into(),
                },
            ))
            .unwrap();
    }
    app.poll_parked_workspaces();
    assert_eq!(
        app.parked_workspaces[0].agent.acp.pending_events.len(),
        1,
        "streaming AgentChunk deltas in parked workspace must coalesce in place"
    );

    // Switch back to ws_a: unparked History still undoes the earlier edit cleanly!
    app.switch_workspace(spec_a);
    if let crate::app::Tab::Editor(active_ed) = &mut app.tabs[0] {
        assert!(active_ed.undo(std::time::Instant::now()).is_some());
        assert_eq!(active_ed.text, "fn main() {}\n");
        active_ed.save(true).unwrap();
    }

    // Park ws_a again and close it from the warm pool: egui TextEditState must be freed!
    app.switch_workspace(WorkspaceSpec::SingleFolder(ws_b));
    app.close_parked_workspace(&key_a);
    assert_eq!(
        app.ui_state.workspace_close.as_deref(),
        Some(key_a.as_str())
    );
    app.ui_state.workspace_close = None;
    app.checkpoint_and_close_workspace(&key_a, false);
    crate::app::workspace::persistence::wait(&app.home);
    app.poll_workspace_close();
    assert!(
        TextEditState::load(&app.ctx, text_id).is_none(),
        "closing or evicting a parked workspace must purge egui TextEditState"
    );
}
