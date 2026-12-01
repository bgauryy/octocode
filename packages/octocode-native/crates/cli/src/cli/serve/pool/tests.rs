use super::*;
use octocode_native::runtime::HostOptions;
use octocode_runtime_base::config::RuntimeSurface;
use std::time::Duration;

#[test]
fn bind_workspace_root_env_strips_parent_octocode_and_workspace_root_overrides() {
    let mut env = BTreeMap::from([
        ("OCTOCODE_WORKSPACE_ROOT".to_owned(), "/stale-a".to_owned()),
        ("workspace_root".to_owned(), "/stale-b".to_owned()),
        ("PATH".to_owned(), "/usr/bin".to_owned()),
    ]);
    bind_workspace_root_env(&mut env, Path::new("/fresh-repo"));
    assert_eq!(
        env.get("WORKSPACE_ROOT").map(String::as_str),
        Some("/fresh-repo")
    );
    assert!(!env.contains_key("OCTOCODE_WORKSPACE_ROOT"));
    assert!(!env.contains_key("workspace_root"));
    assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"));
}

#[test]
fn recent_pool_scales_with_memory_and_evicts_expired_or_oldest() {
    assert_eq!(runtime_pool_capacity(64 * 1024 * 1024), 16);
    assert_eq!(runtime_pool_capacity(512 * 1024 * 1024), 32);
    assert_eq!(runtime_pool_capacity(2 * 1024 * 1024 * 1024), 128);

    let mut recent = Recent::with_ttl(2, Duration::from_secs(60));
    assert!(recent.insert_all("a", 1).is_empty());
    assert!(recent.insert_all("b", 2).is_empty());
    // Promote "a" so "b" becomes least recently used.
    assert_eq!(recent.get(&"a"), Some(&1));
    assert_eq!(recent.insert_all("c", 3), vec![2]);
}

#[tokio::test]
async fn evicted_managed_runtime_waits_for_in_flight_lease_before_closing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let runtime = ToolRuntime::from_host(HostOptions {
        cwd: Some(dir.path().to_path_buf()),
        surface: RuntimeSurface::Cli,
        ..HostOptions::default()
    })
    .expect("runtime");
    let managed = ManagedRuntime::new(runtime);
    let lease = managed.try_lease().expect("active lease");
    assert_eq!(managed.active_calls(), 1);

    let draining = Arc::clone(&managed);
    let drain_task = tokio::spawn(async move {
        draining.drain_and_close().await;
    });
    tokio::task::yield_now().await;
    // Once closing begins, new leases are declined while existing lease still runs.
    assert!(managed.try_lease().is_none());
    assert!(!drain_task.is_finished());

    drop(lease);
    drain_task.await.expect("drained cleanly");
    assert_eq!(managed.active_calls(), 0);
    assert!(
        managed.drain_polls() <= 2,
        "drain_and_close should poll Notify at most twice (initial Pending + wake Ready), got {}",
        managed.drain_polls()
    );
}

#[test]
fn max_connections_matches_runtime_pending_admission_limit() {
    assert_eq!(
        MAX_CONNECTIONS,
        octocode_runtime_base::execution::RequestLimits::default().pending
    );
}
