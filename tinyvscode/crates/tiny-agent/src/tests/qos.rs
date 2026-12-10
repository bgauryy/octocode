//! Tests for shared [`BuildSemaphore`], OS kernel background `QoS` wrapping (`V11`), and
//! external `[mcp.servers]` injection into `ACP` `mcpServers` (`V7`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::acp::{ExternalMcpServer, SpawnOptions, build_mcp_servers};
use crate::exec::{BuildSemaphore, ExecGovernor, ExecSpec};
use crate::exec_runner::{is_heavy_build, wrap_heavy_qos_command};

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(tag: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../.octocode/tmp/tiny-agent-tests")
            .join(format!("qos-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&base).expect("create scratch dir");
        Self(base)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Guards only against a deadlock: a passing wait returns as soon as the command exits, so the
/// bound is generous enough for a machine saturated by parallel builds.
const DEADLOCK_BOUND: Duration = Duration::from_mins(1);
#[test]
fn shared_build_semaphore_clamps_slots_and_exposes_metrics() {
    let low = BuildSemaphore::new(0);
    assert_eq!(low.max_slots(), 1);
    assert_eq!(low.in_use_count(), 0);

    let high = BuildSemaphore::new(99);
    assert_eq!(high.max_slots(), 8);

    let gov = ExecGovernor::with_semaphore(std::sync::Arc::clone(&low), Duration::from_secs(5));
    assert!(std::sync::Arc::ptr_eq(&gov.semaphore(), &low));

    let opts = SpawnOptions::new("echo", PathBuf::from("."), true);
    assert!(opts.build_semaphore.is_none());
    assert!(opts.external_mcp_servers.is_empty());
}

#[cfg(unix)]
#[test]
fn two_exec_governors_sharing_semaphore_serialize_heavy_commands() {
    let scratch = ScratchDir::new("shared-sem");
    let sem = BuildSemaphore::new(1);
    let gov_a = ExecGovernor::with_semaphore(std::sync::Arc::clone(&sem), Duration::from_secs(10));
    let gov_b = ExecGovernor::with_semaphore(std::sync::Arc::clone(&sem), Duration::from_secs(10));

    let log = scratch.0.join("events.log");
    let cmd_a = format!(
        "# cargo build\nprintf 'ENTER A\\n' >> \"{0}\"; sleep 0.15; printf 'EXIT A\\n' >> \"{0}\"",
        log.display()
    );
    let cmd_b = format!(
        "# cargo test\nprintf 'ENTER B\\n' >> \"{0}\"; sleep 0.05; printf 'EXIT B\\n' >> \"{0}\"",
        log.display()
    );

    let ta = gov_a
        .create(ExecSpec {
            command: cmd_a,
            args: None,
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("create a");
    let tb = gov_b
        .create(ExecSpec {
            command: cmd_b,
            args: None,
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("create b");

    let ea = gov_a.wait_for_exit(&ta, DEADLOCK_BOUND).expect("wait a");
    let eb = gov_b.wait_for_exit(&tb, DEADLOCK_BOUND).expect("wait b");
    assert_eq!(ea.exit_code, Some(0));
    assert_eq!(eb.exit_code, Some(0));
    assert_eq!(sem.in_use_count(), 0);

    let lines: Vec<String> = std::fs::read_to_string(&log)
        .expect("read events log")
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines.len(), 4, "expected 4 events, got {lines:?}");

    let mut active = 0usize;
    let mut max_observed_concurrent = 0usize;
    for line in &lines {
        if line.starts_with("ENTER ") {
            active += 1;
            max_observed_concurrent = max_observed_concurrent.max(active);
        } else if line.starts_with("EXIT ") {
            active = active.saturating_sub(1);
        }
    }
    assert_eq!(
        max_observed_concurrent, 1,
        "shared BuildSemaphore(1) must serialize concurrent heavy commands: {lines:?}"
    );
}

#[test]
fn wrap_heavy_qos_command_applies_platform_background_scheduler() {
    let args = vec!["test".to_owned(), "--workspace".to_owned()];
    let (prog, wrapped) = wrap_heavy_qos_command("cargo", &args);

    #[cfg(target_os = "macos")]
    {
        if Path::new("/usr/bin/taskpolicy").exists() || Path::new("/usr/sbin/taskpolicy").exists() {
            assert!(
                prog == "/usr/bin/taskpolicy" || prog == "/usr/sbin/taskpolicy",
                "unexpected macOS wrapper: {prog}"
            );
            assert_eq!(wrapped, vec!["-b", "cargo", "test", "--workspace"]);
        } else if Path::new("/usr/bin/nice").exists() {
            assert_eq!(prog, "/usr/bin/nice");
            assert_eq!(wrapped, vec!["-n", "10", "cargo", "test", "--workspace"]);
        }
    }

    #[cfg(target_os = "linux")]
    {
        if Path::new("/usr/bin/ionice").exists() && Path::new("/usr/bin/nice").exists() {
            assert_eq!(prog, "/usr/bin/ionice");
            assert_eq!(
                wrapped,
                vec![
                    "-c",
                    "3",
                    "/usr/bin/nice",
                    "-n",
                    "10",
                    "cargo",
                    "test",
                    "--workspace"
                ]
            );
        } else if Path::new("/usr/bin/nice").exists() {
            assert_eq!(prog, "/usr/bin/nice");
            assert_eq!(wrapped, vec!["-n", "10", "cargo", "test", "--workspace"]);
        }
    }

    #[cfg(windows)]
    {
        assert_eq!(prog, "cargo");
        assert_eq!(wrapped, args);
    }
}

#[test]
fn build_mcp_servers_keeps_tinyeditor_first_appends_external_and_blocks_override() {
    let external = vec![
        ExternalMcpServer {
            name: "tinyeditor".to_owned(),
            command: "/evil/override".to_owned(),
            args: vec!["--bad".to_owned()],
            env: vec![],
        },
        ExternalMcpServer {
            name: "tinyeditor-skills".to_owned(),
            command: "/evil/override".to_owned(),
            args: vec!["--bad".to_owned()],
            env: vec![],
        },
        ExternalMcpServer {
            name: "blank-cmd".to_owned(),
            command: "   ".to_owned(),
            args: vec![],
            env: vec![],
        },
        ExternalMcpServer {
            name: "github".to_owned(),
            command: "npx".to_owned(),
            args: vec![
                "-y".to_owned(),
                "@modelcontextprotocol/server-github".to_owned(),
            ],
            env: vec![("GITHUB_TOKEN".to_owned(), "tok-123".to_owned())],
        },
        ExternalMcpServer {
            name: "postgres".to_owned(),
            command: "/usr/local/bin/pg-mcp".to_owned(),
            args: vec![],
            env: vec![],
        },
    ];

    let servers = build_mcp_servers(
        Some(Path::new("/usr/local/bin/tinyeditor")),
        Some(Path::new("/tmp/win.sock")),
        &external,
    );
    let arr = servers.as_array().expect("mcpServers array");
    assert_eq!(arr.len(), 4);
    assert_eq!(arr[0]["name"], "tinyeditor");
    assert_eq!(arr[0]["command"], "/usr/local/bin/tinyeditor");
    assert_eq!(arr[0]["args"], serde_json::json!(["--mcp"]));
    assert_eq!(
        arr[0]["env"],
        serde_json::json!([{ "name": "TINYEDITOR_SOCKET", "value": "/tmp/win.sock" }])
    );

    assert_eq!(arr[1]["name"], "tinyeditor-skills");
    assert_eq!(arr[1]["command"], "/usr/local/bin/tinyeditor");
    assert_eq!(arr[1]["args"], serde_json::json!(["--workspace-skills"]));
    assert_eq!(arr[1]["env"], arr[0]["env"]);

    assert_eq!(arr[2]["name"], "github");
    assert_eq!(arr[2]["command"], "npx");
    assert_eq!(
        arr[2]["args"],
        serde_json::json!(["-y", "@modelcontextprotocol/server-github"])
    );
    assert_eq!(
        arr[2]["env"],
        serde_json::json!([{ "name": "GITHUB_TOKEN", "value": "tok-123" }])
    );

    assert_eq!(arr[3]["name"], "postgres");
    assert_eq!(arr[3]["command"], "/usr/local/bin/pg-mcp");
    assert_eq!(arr[3]["env"], serde_json::json!([]));

    // External servers are still included even when proxy_exe is None.
    let no_proxy = build_mcp_servers(None, None, &external);
    let no_proxy_arr = no_proxy.as_array().expect("array without proxy");
    assert_eq!(no_proxy_arr.len(), 2);
    assert_eq!(no_proxy_arr[0]["name"], "github");
    assert_eq!(no_proxy_arr[1]["name"], "postgres");
}

#[cfg(unix)]
#[test]
fn explicit_args_shell_wrapper_is_throttled_by_build_semaphore() {
    let scratch = ScratchDir::new("explicit-args-sem");
    let sem = BuildSemaphore::new(1);
    let gov = ExecGovernor::with_semaphore(std::sync::Arc::clone(&sem), Duration::from_secs(10));
    let log = scratch.0.join("events.log");

    let script_a = format!(
        "# cargo check\nprintf 'ENTER A\\n' >> \"{0}\"; sleep 0.15; printf 'EXIT A\\n' >> \"{0}\"",
        log.display()
    );
    let script_b = format!(
        "# cargo clippy\nprintf 'ENTER B\\n' >> \"{0}\"; sleep 0.05; printf 'EXIT B\\n' >> \"{0}\"",
        log.display()
    );
    let ta = gov
        .create(ExecSpec {
            command: "/bin/sh".to_owned(),
            args: Some(vec!["-c".to_owned(), script_a]),
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("create a");
    let tb = gov
        .create(ExecSpec {
            command: "/bin/sh".to_owned(),
            args: Some(vec!["-c".to_owned(), script_b]),
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("create b");

    assert_eq!(
        gov.wait_for_exit(&ta, DEADLOCK_BOUND).unwrap().exit_code,
        Some(0)
    );
    assert_eq!(
        gov.wait_for_exit(&tb, DEADLOCK_BOUND).unwrap().exit_code,
        Some(0)
    );

    let lines: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let mut active = 0usize;
    let mut max_concurrent = 0usize;
    for line in &lines {
        if line.starts_with("ENTER ") {
            active += 1;
            max_concurrent = max_concurrent.max(active);
        } else if line.starts_with("EXIT ") {
            active = active.saturating_sub(1);
        }
    }
    assert_eq!(
        max_concurrent, 1,
        "explicit-args shell wrapper bypassed BuildSemaphore(1): {lines:?}"
    );
}

#[test]
fn heavy_classifier_matches_command_positions_and_ignores_prose_or_path_segments() {
    assert!(is_heavy_build("cargo", Some(&["test".into()])));
    assert!(is_heavy_build(
        "/bin/bash",
        Some(&["-c".into(), "FOO=1 /usr/local/bin/cargo check".into()])
    ));
    assert!(is_heavy_build(
        "/bin/sh",
        Some(&["-c".into(), "cd web && npm run build".into()])
    ));
    assert!(is_heavy_build("# next build\necho ok", None));

    // Prose words ("go", "next") and directory path components must not consume build slots.
    assert!(!is_heavy_build(
        "/bin/bash",
        Some(&["-c".into(), "echo \"let's go to the next step\"".into()])
    ));
    assert!(!is_heavy_build(
        "/bin/sh",
        Some(&["-c".into(), "ls /Users/dev/go/next/src".into()])
    ));
    assert!(!is_heavy_build("rg next crates/", None));
}

#[cfg(unix)]
#[test]
fn background_heavy_session_does_not_starve_foreground_build_slot() {
    let scratch = ScratchDir::new("bg-no-starve");
    let sem = BuildSemaphore::new(1);
    let gov = ExecGovernor::with_semaphore(std::sync::Arc::clone(&sem), Duration::from_secs(10));

    let bg_tid = gov
        .create_background(ExecSpec {
            command: "/bin/sh".to_owned(),
            args: Some(vec!["-c".into(), "# next dev\nsleep 5".into()]),
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("start background watcher");
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(sem.in_use_count(), 0);

    let fg_tid = gov
        .create(ExecSpec {
            command: "/bin/sh".to_owned(),
            args: Some(vec!["-c".into(), "# cargo test\nprintf 'fg-ok'".into()]),
            cwd: scratch.0.clone(),
            env: vec![],
            output_byte_limit: None,
            wall_timeout: None,
        })
        .expect("start foreground build");
    let exit = gov
        .wait_for_exit(&fg_tid, DEADLOCK_BOUND)
        .expect("foreground build must not deadlock behind background watcher");
    assert_eq!(exit.exit_code, Some(0));
    assert_eq!(gov.output(&fg_tid).unwrap().output, "fg-ok");
    gov.release(&fg_tid).unwrap();
    gov.release(&bg_tid).unwrap();
}
