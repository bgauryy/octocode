//! Plugin lifecycle checks against the real example plugins: a scratch home, a scratch folder,
//! and the window's messages applied one at a time so a test can hold or reorder them.

mod activation;
mod audit_flows;
mod first_use;
mod updates;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tempfile::TempDir;

use super::super::App;
use super::super::msg::Msg;
use super::LoadedPlugin;
use crate::host::triggers::{PluginRuntimeState, build_grant};

/// An upper bound for background work; a passing test never waits this long.
const LONG: Duration = Duration::from_secs(30);

pub(super) fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

/// Copies what an installed plugin folder holds (manifest, module, signature, pages).
fn install_copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for name in ["plugin.toml", "plugin.wasm", "plugin.sig"] {
        if from.join(name).is_file() {
            std::fs::copy(from.join(name), to.join(name)).unwrap();
        }
    }
    for sub in ["pages", "skills"] {
        let src_sub = from.join(sub);
        if src_sub.is_dir() {
            std::fs::create_dir_all(to.join(sub)).unwrap();
            for entry in std::fs::read_dir(&src_sub).unwrap() {
                let entry = entry.unwrap();
                std::fs::copy(entry.path(), to.join(sub).join(entry.file_name())).unwrap();
            }
        }
    }
}

pub(super) struct Rig {
    _dir: TempDir,
    pub(super) home: PathBuf,
    pub(super) app: App,
    /// Every `PluginActivated` seen: the number of guest instances prepared.
    pub(super) activations: usize,
}

/// A window on a scratch folder with the named examples installed (folder = plugin id) and the
/// first discovery applied.
pub(super) fn rig(examples: &[(&str, &str)]) -> Rig {
    let dir = TempDir::new().unwrap();
    let home = dir.path().join("home");
    let folder = dir.path().join("work");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("notes.md"), "TODO: one\n").unwrap();
    for (example_name, id) in examples {
        install_copy(&example(example_name), &home.join("plugins").join(id));
    }
    let app = App::for_test(home.clone(), folder, true);
    let mut rig = Rig {
        _dir: dir,
        home,
        app,
        activations: 0,
    };
    rig.apply_discovery();
    rig
}

impl Rig {
    /// Receives the window's messages, applying each, until `want` matches one; that one is
    /// returned unapplied.
    pub(super) fn wait_for(&mut self, mut want: impl FnMut(&Msg) -> bool) -> Msg {
        let deadline = Instant::now() + LONG;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let msg = self.app.rx.recv_timeout(left).expect("the awaited message");
            if matches!(msg, Msg::PluginActivated { .. }) {
                self.activations += 1;
            }
            if want(&msg) {
                return msg;
            }
            self.apply(msg);
        }
    }

    /// Applies the plugin messages the way the window does; others are not needed here.
    pub(super) fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::Plugins(found, errors) => self.app.on_plugins(found, &errors),
            Msg::PluginActivated {
                id,
                generation,
                result,
            } => self.app.on_plugin_activated(&id, generation, *result),
            Msg::PluginWork {
                plugin,
                generation,
                reply,
            } => self.app.on_plugin_work(&plugin, generation, reply),
            Msg::PluginUpdated(updated) => self.app.on_plugin_updated(*updated),
            Msg::PluginHost {
                plugin,
                generation,
                msg,
            } => {
                if self.app.is_current_plugin(&plugin, generation)
                    && let Msg::HostUi(request) = *msg
                {
                    crate::host::ops_ui::handle_host_ui(&mut self.app, request);
                }
            }
            Msg::BranchSwitched {
                branch,
                notice,
                result,
            } => self.app.on_branch_switched(&branch, notice, result),
            _ => {}
        }
    }

    /// Waits for a discovery and applies it.
    pub(super) fn apply_discovery(&mut self) {
        let found = self.wait_for(|msg| matches!(msg, Msg::Plugins(..)));
        self.apply(found);
    }

    /// Applies the window's messages until `answer` (a plugin tool's reply) arrives.
    pub(super) fn answer_of(
        &mut self,
        answer: &std::sync::mpsc::Receiver<anyhow::Result<String>>,
    ) -> anyhow::Result<String> {
        let deadline = Instant::now() + LONG;
        loop {
            match answer.try_recv() {
                Ok(result) => return result,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => panic!("the call was dropped"),
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            assert!(Instant::now() < deadline, "the tool answered in time");
            if let Ok(msg) = self.app.rx.recv_timeout(Duration::from_millis(5)) {
                if matches!(msg, Msg::PluginActivated { .. }) {
                    self.activations += 1;
                }
                self.apply(msg);
            }
        }
    }

    /// Applies messages that arrive within `quiet` of each other.
    pub(super) fn settle(&mut self, quiet: Duration) {
        while let Ok(msg) = self.app.rx.recv_timeout(quiet) {
            if matches!(msg, Msg::PluginActivated { .. }) {
                self.activations += 1;
            }
            self.apply(msg);
        }
    }

    pub(super) fn index(&self, id: &str) -> usize {
        self.app
            .plugins
            .iter()
            .position(|p| p.id == id)
            .unwrap_or_else(|| panic!("plugin {id} is loaded"))
    }

    pub(super) fn plugin(&self, id: &str) -> &LoadedPlugin {
        &self.app.plugins[self.index(id)]
    }

    /// Approves `id` in the store without starting it, as an earlier session would have, and
    /// rediscovers: the plugin is enabled and waits for its first use.
    pub(super) fn grant_without_starting(&mut self, id: &str) {
        let plugin = self.plugin(id);
        let grant = build_grant(
            &plugin.manifest,
            &plugin.trust,
            &plugin.manifest_sha256,
            true,
        );
        let store = self.app.store.clone().expect("a store");
        store.set_plugin_grant(id, &grant).unwrap();
        self.app.load_plugins();
        self.apply_discovery();
        assert_eq!(self.plugin(id).state, PluginRuntimeState::PendingTrigger);
        assert!(self.plugin(id).worker.is_none() && !self.plugin(id).activating);
    }

    /// Whether a notice whose title contains `text` was posted.
    pub(super) fn noticed(&self, text: &str) -> bool {
        let center = &self.app.notifications.center;
        center.visible().any(|n| n.title.contains(text))
            || center
                .history()
                .any(|record| record.notification.title.contains(text))
    }
}

/// Whether the agent tool index on disk lists a tool of `plugin_id`.
pub(super) fn tool_listed(home: &Path, plugin_id: &str) -> bool {
    tiny_core::agent::plugin_tools::load_index(home)
        .iter()
        .any(|spec| spec.plugin_id == plugin_id)
}
