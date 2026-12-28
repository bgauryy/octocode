mod cancellation;
mod eviction;
mod family;
mod keys;
mod prewarm;
mod reuse;
mod starts;
mod supervisor;

use super::pool_client::{ClientFuture, PoolClient};
use super::start_guards::StartCancellationGuard;
use super::state::*;
use super::*;
use crate::test_support::clock::{TestClock, paused};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use tokio::sync::Mutex;
use tokio::sync::oneshot;
use tokio::time::Duration;

#[derive(Clone)]
struct FakeClient {
    id: usize,
    alive: Arc<AtomicBool>,
    health_gate: Arc<Mutex<Option<oneshot::Receiver<()>>>>,
    health_checks: Arc<AtomicUsize>,
    stops: Arc<AtomicUsize>,
    busy: Arc<AtomicBool>,
    active_leases: Arc<AtomicUsize>,
    resident: Arc<AtomicU64>,
    config_changed: Arc<AtomicBool>,
}

struct FakeLease(Arc<AtomicUsize>);

impl Drop for FakeLease {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl FakeClient {
    fn new(id: usize) -> Self {
        Self {
            id,
            alive: Arc::new(AtomicBool::new(true)),
            health_gate: Arc::new(Mutex::new(None)),
            health_checks: Arc::new(AtomicUsize::new(0)),
            stops: Arc::new(AtomicUsize::new(0)),
            busy: Arc::new(AtomicBool::new(false)),
            active_leases: Arc::new(AtomicUsize::new(0)),
            resident: Arc::new(AtomicU64::new(0)),
            config_changed: Arc::new(AtomicBool::new(false)),
        }
    }

    fn resident(self, bytes: u64) -> Self {
        self.resident.store(bytes, Ordering::SeqCst);
        self
    }
}

impl std::fmt::Debug for FakeClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FakeClient")
            .field("id", &self.id)
            .finish()
    }
}

impl PoolClient for FakeClient {
    type Lease = FakeLease;

    fn alive(&self) -> ClientFuture<bool> {
        let alive = Arc::clone(&self.alive);
        let gate = Arc::clone(&self.health_gate);
        let checks = Arc::clone(&self.health_checks);
        Box::pin(async move {
            checks.fetch_add(1, Ordering::SeqCst);
            if let Some(receiver) = gate.lock().await.take() {
                let _ = receiver.await;
            }
            alive.load(Ordering::SeqCst)
        })
    }

    fn busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst) || self.active_leases.load(Ordering::SeqCst) > 0
    }

    fn lease_guard(&self) -> Self::Lease {
        self.active_leases.fetch_add(1, Ordering::SeqCst);
        FakeLease(Arc::clone(&self.active_leases))
    }

    fn resident_bytes(&self) -> u64 {
        self.resident.load(Ordering::SeqCst)
    }

    fn stop(&self) -> ClientFuture<()> {
        let alive = Arc::clone(&self.alive);
        let stops = Arc::clone(&self.stops);
        Box::pin(async move {
            alive.store(false, Ordering::SeqCst);
            stops.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.alive, &other.alive)
    }

    fn project_config_changed(&self) -> ClientFuture<bool> {
        let changed = self.config_changed.load(Ordering::SeqCst);
        Box::pin(async move { changed })
    }
}

fn pool(max_entries: usize, idle_timeout_ms: u64) -> GenericPool<FakeClient> {
    GenericPool::new(pool_options(max_entries, idle_timeout_ms))
}

/// [`pool`] on the test clock.
fn pool_on(clock: &TestClock, max_entries: usize, idle_timeout_ms: u64) -> GenericPool<FakeClient> {
    GenericPool::with_clock(pool_options(max_entries, idle_timeout_ms), clock.lsp())
}

fn pool_options(max_entries: usize, idle_timeout_ms: u64) -> LspPoolOptions {
    LspPoolOptions {
        max_entries,
        idle_timeout_ms,
        max_resident_bytes: 0,
        ..LspPoolOptions::default()
    }
}

fn pool_with_memory_budget(max_resident_bytes: u64) -> GenericPool<FakeClient> {
    GenericPool::new(LspPoolOptions {
        max_entries: 8,
        idle_timeout_ms: 60_000,
        max_resident_bytes,
        ..LspPoolOptions::default()
    })
}

fn isolated_lsp_config(
    workspace_root: &Path,
    bin_dir: &Path,
    command: &str,
) -> LspLanguageServerConfig {
    LspLanguageServerConfig {
        command: command.to_owned(),
        args: Some(vec!["--stdio".to_owned()]),
        workspace_root: workspace_root.to_string_lossy().into_owned(),
        language_id: Some("plaintext".to_owned()),
        document_language_ids: Default::default(),
        initialization_options: Some(serde_json::json!({"trace": "off"})),
        env: Some(HashMap::from([(
            "PATH".to_owned(),
            bin_dir.to_string_lossy().into_owned(),
        )])),
        max_memory_mb: None,
        source: Default::default(),
        light_load: false,
    }
}

#[tokio::test]
async fn warm_keys_of_hits_memo_with_zero_spawn_blocking_dispatches() {
    let root = crate::test_support::TmpDir::new();
    let workspace = root.join("workspace");
    let bin = root.join("bin");
    std::fs::create_dir_all(&workspace).expect("create workspace");
    std::fs::create_dir_all(&bin).expect("create bin");
    octocode_engine::stamp::settle_written_so_far();

    let pool = LspClientPool::default();
    let config = isolated_lsp_config(&workspace, &bin, "demo-lsp");
    assert_eq!(pool.blocking_key_lookups(), 0);

    let cold = pool.keys_of(&config).await.expect("cold keys_of");
    assert_eq!(
        pool.blocking_key_lookups(),
        1,
        "cold miss must compute keys on spawn_blocking once"
    );

    for _ in 0..20 {
        let warm = pool.keys_of(&config).await.expect("warm keys_of");
        assert_eq!(warm, cold);
        assert!(pool.started(&config).await.expect("started").is_none());
    }
    assert_eq!(
        pool.blocking_key_lookups(),
        1,
        "warm keys_of hits must return synchronously from Memo with 0 spawn_blocking dispatches"
    );
    assert_eq!(
        cold,
        (
            canonical_lsp_key(&config).expect("key"),
            canonical_lsp_family(&config).expect("family"),
        )
    );
}

#[tokio::test]
async fn keys_of_invalidates_when_manifests_or_path_stamps_change() {
    let root = crate::test_support::TmpDir::new();
    let real_a = root.join("real_a");
    let real_b = root.join("real_b");
    let bin = root.join("bin");
    std::fs::create_dir_all(&real_a).expect("create real_a");
    std::fs::create_dir_all(&real_b).expect("create real_b");
    std::fs::create_dir_all(&bin).expect("create bin");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let server_bin = root.write("bin/demo-lsp", "#!/bin/sh\nexit 0\n");
        std::fs::set_permissions(&server_bin, std::fs::Permissions::from_mode(0o755))
            .expect("chmod demo-lsp");
    }
    octocode_engine::stamp::settle_written_so_far();

    let pool = LspClientPool::default();
    let config = isolated_lsp_config(&real_a, &bin, "demo-lsp");

    let initial = pool.keys_of(&config).await.expect("initial keys_of");
    assert_eq!(pool.blocking_key_lookups(), 1);
    assert_eq!(pool.keys_of(&config).await.expect("warm"), initial);
    assert_eq!(pool.blocking_key_lookups(), 1);

    // Adding a new `Cargo.toml` invalidates the cached entry.
    root.write(
        "real_a/Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    octocode_engine::stamp::settle_written_so_far();
    assert_eq!(
        pool.keys_of(&config).await.expect("after Cargo.toml"),
        initial
    );
    assert_eq!(
        pool.blocking_key_lookups(),
        2,
        "new Cargo.toml must invalidate the cached key"
    );
    let _ = pool.keys_of(&config).await.expect("warm after Cargo.toml");
    assert_eq!(pool.blocking_key_lookups(), 2);

    // Adding and then modifying `package.json` in place each invalidate the cached entry.
    root.write("real_a/package.json", "{\"name\":\"demo\"}\n");
    octocode_engine::stamp::settle_written_so_far();
    let _ = pool.keys_of(&config).await.expect("after package.json");
    assert_eq!(
        pool.blocking_key_lookups(),
        3,
        "new package.json must invalidate the cached key"
    );
    let _ = pool
        .keys_of(&config)
        .await
        .expect("warm after package.json");
    assert_eq!(pool.blocking_key_lookups(), 3);

    root.write(
        "real_a/package.json",
        "{\"name\":\"demo\",\"workspaces\":[\"packages/*\"]}\n",
    );
    octocode_engine::stamp::settle_written_so_far();
    let _ = pool
        .keys_of(&config)
        .await
        .expect("after editing package.json");
    assert_eq!(
        pool.blocking_key_lookups(),
        4,
        "in-place manifest edit must invalidate the cached key"
    );
    let _ = pool
        .keys_of(&config)
        .await
        .expect("warm after editing package.json");
    assert_eq!(pool.blocking_key_lookups(), 4);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Write `.next` before replacing `demo-lsp` so the new file is guaranteed
        // a distinct inode on every POSIX filesystem.
        let next_bin = root.write("bin/demo-lsp.next", "#!/bin/sh\n# v2\nexit 0\n");
        std::fs::set_permissions(&next_bin, std::fs::Permissions::from_mode(0o755))
            .expect("chmod demo-lsp.next");
        std::fs::rename(&next_bin, bin.join("demo-lsp")).expect("replace demo-lsp");
        octocode_engine::stamp::settle_written_so_far();

        let replaced = pool
            .keys_of(&config)
            .await
            .expect("after binary replacement");
        assert_eq!(
            pool.blocking_key_lookups(),
            5,
            "server binary stamp change must invalidate the cached key"
        );
        assert_ne!(
            replaced.0, initial.0,
            "replaced server binary inode must produce an updated pool key"
        );

        // Retargeting a workspace symlink invalidates and returns the new target's key.
        let link = root.join("workspace-link");
        std::os::unix::fs::symlink(&real_a, &link).expect("symlink real_a");
        octocode_engine::stamp::settle_written_so_far();

        let link_config = isolated_lsp_config(&link, &bin, "demo-lsp");
        let via_a = pool.keys_of(&link_config).await.expect("via real_a");
        assert_eq!(via_a, replaced);
        let lookups_before_warm = pool.blocking_key_lookups();
        assert_eq!(pool.keys_of(&link_config).await.expect("warm link"), via_a);
        assert_eq!(pool.blocking_key_lookups(), lookups_before_warm);

        std::fs::remove_file(&link).expect("remove old symlink");
        std::os::unix::fs::symlink(&real_b, &link).expect("retarget symlink to real_b");
        octocode_engine::stamp::settle_written_so_far();

        let via_b = pool
            .keys_of(&link_config)
            .await
            .expect("via retargeted real_b");
        assert_eq!(
            pool.blocking_key_lookups(),
            lookups_before_warm + 1,
            "retargeted workspace symlink must invalidate the cached key"
        );
        assert_ne!(via_b.0, via_a.0);
        assert_ne!(via_b.1, via_a.1);
        let direct_b = pool
            .keys_of(&isolated_lsp_config(&real_b, &bin, "demo-lsp"))
            .await
            .expect("direct real_b");
        assert_eq!(via_b, direct_b);
    }
}
