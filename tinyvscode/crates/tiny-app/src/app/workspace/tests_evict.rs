//! Audit `L3`: warm workspace eviction persists terminal `FolderTerminals` and scrollback
//! snapshots off the UI thread so cold reopening restores the evicted workspace's scrollback.

#[cfg(unix)]
mod unix_tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use tiny_core::config::{Store, WorkspaceSpec};

    use crate::app::App;
    use crate::app::workspace::MAX_WARM_WORKSPACES;

    const MARKER: &str = "EVICT_SCROLLBACK_MARKER_L3";

    fn wait_for_scrollback_marker(app: &mut App, marker: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.pump_terminals();
            if app.terminals[0]
                .terminal
                .export_scrollback_text(400)
                .contains(marker)
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "Workspace 0 terminal did not produce scrollback marker"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_for_eviction_persist(
        store: &Store,
        root: &Path,
        spec: &WorkspaceSpec,
        term_id: u64,
    ) -> Vec<u8> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snap = store.terminal_snapshot(term_id).unwrap();
            let has_ft = store
                .folder_terminals(root)
                .unwrap()
                .is_some_and(|ft| ft.tabs.iter().any(|tab| tab.id == term_id));
            let has_session = store.workspace_session(spec).unwrap().is_some();
            if let Some(bytes) = snap
                && has_ft
                && has_session
            {
                return bytes;
            }
            assert!(
                Instant::now() < deadline,
                "off-thread eviction persistence did not commit scrollback and FolderTerminals"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn evicting_warm_workspace_persists_terminal_scrollback_off_thread_for_cold_restore() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = tmp.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();

        let workspaces: Vec<_> = (0..(MAX_WARM_WORKSPACES + 2))
            .map(|idx| {
                let dir = tmp.path().join(format!("ws_{idx}"));
                std::fs::create_dir_all(&dir).unwrap();
                dir.canonicalize().unwrap()
            })
            .collect();

        let mut app = App::for_test(home, workspaces[0].clone(), true);
        app.config.shell = Some("/bin/sh".into());
        let store = app.store.clone().expect("test app opens redb store");
        let ws0_root = app.root.clone();
        let spec_0 = app.workspace_spec.clone();
        store.trust(&ws0_root).unwrap();

        // Open a shell in Workspace 0 and wait for command output to land in scrollback.
        app.new_terminal(
            Some("evict-scrollback".into()),
            Some("printf '%s%s\\n' EVICT_SCROLLBACK_ MARKER_L3".into()),
        );
        assert_eq!(app.terminals.len(), 1);
        wait_for_scrollback_marker(&mut app, MARKER);
        let term_id = app.terminals[0]
            .terminal
            .daemon_id()
            .unwrap_or(app.terminals[0].id);
        assert!(
            store.terminal_snapshot(term_id).unwrap().is_none(),
            "snapshot must not exist before warm eviction"
        );

        // Fill the warm pool to capacity (`MAX_WARM_WORKSPACES`): Workspace 0 stays warm.
        for dir in &workspaces[1..=MAX_WARM_WORKSPACES] {
            app.switch_workspace(WorkspaceSpec::SingleFolder(dir.clone()));
        }
        assert_eq!(app.parked_count(), MAX_WARM_WORKSPACES);
        assert!(app.parked_summary_for(&spec_0.storage_key()).is_some());
        assert!(store.terminal_snapshot(term_id).unwrap().is_none());

        // Overflowing `MAX_WARM_WORKSPACES` evicts Workspace 0 and persists off the UI thread.
        app.switch_workspace(WorkspaceSpec::SingleFolder(
            workspaces[MAX_WARM_WORKSPACES + 1].clone(),
        ));
        assert_eq!(app.parked_count(), MAX_WARM_WORKSPACES);
        assert!(
            app.parked_summary_for(&spec_0.storage_key()).is_none(),
            "Workspace 0 must be evicted once warm pool overflows"
        );

        let raw_snapshot = wait_for_eviction_persist(&store, &ws0_root, &spec_0, term_id);
        let decoded = crate::terminal::daemon::decode_cold_snapshot(&raw_snapshot)
            .expect("evicted terminal snapshot must decode");
        assert!(
            decoded.contains(MARKER),
            "persisted cold snapshot missing scrollback marker: {decoded:?}"
        );
        let saved_ft = store
            .folder_terminals(&ws0_root)
            .unwrap()
            .expect("evicted FolderTerminals must be stored");
        assert_eq!(saved_ft.tabs.len(), 1);
        assert_eq!(saved_ft.tabs[0].id, term_id);

        // Reopening cold Workspace 0 restores the terminal and injects its persisted scrollback.
        app.switch_workspace(spec_0);
        assert_eq!(app.terminals.len(), 1);
        let restored = app.terminals[0].terminal.export_scrollback_text(400);
        assert!(
            restored.contains(MARKER),
            "reopened cold Workspace 0 must restore saved scrollback, got: {restored:?}"
        );
        app.force_close_terminal(0);
    }
}
