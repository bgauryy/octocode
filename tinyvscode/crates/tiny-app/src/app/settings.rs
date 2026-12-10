//! The settings file, themes, text size and trust.

mod editor;
pub use editor::SettingsEditor;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use tiny_core::config::{Config, ConfigFile, Store};
use tiny_core::notify::Source;

use crate::app::themes::{FOLLOW_SETTINGS, Themes};
use crate::shell::notify_view::NeverChoices;

use super::msg::Msg;
use super::tabs::Tab;
use super::{App, SIZE_CHOICE, THEME_CHOICE};

/// What a new `config.toml` contains: every setting, commented out, at its default.
pub(super) const CONFIG_TEMPLATE: &str = "\
# tinyeditor settings. Saving this file applies it; no restart is needed.

# theme = \"Dark\"          # Dark, Light, or a theme in the themes folder. Unset: follow the system.
# font_size = 13          # Terminal, diff and editor text, in points.
# shell = \"/bin/zsh\"      # Unset: your login shell.
# scrollback = 10000      # Lines each terminal keeps.
# refresh_min_secs = 2    # Shortest pause between two reads of the working tree.
# autosave_ms = 1000      # Save edits this long after the last keystroke; 0: save only with Cmd/Ctrl+S.
# menu_bar = \"auto\"       # auto | top | compact | off
# startup_welcome = true  # Show the Welcome screen when opening an empty window.
# workspace_warm_lsp = 2  # Warm background workspaces keeping live language servers.
# workspace_lsp_idle_secs = 600 # Idle seconds before a parked workspace retires its LSP.
# lsp_max_rss_mb = 4096   # Warn when a language-server process tree exceeds this RSS ceiling.
# bracket_colorization = true   # Native rainbow bracket depth colorization.
# bracket_guides = true         # Active enclosing bracket highlight and vertical guide.
# linked_editing = true         # Auto-close `>` and linked HTML/JSX tag renames.
# sticky_scroll = true          # Pin enclosing fn/struct/class/def/# headers at top of viewport.
# error_lens = true             # Inline diagnostic summary after each line's end.
# error_lens_max_problems = 25  # Cap inline diagnostics per file to prevent UI lag.
# update_imports_on_rename = true # Rewrite relative JS/TS/CSS/Markdown imports on file rename.

# [tasks]                 # Command lines offered in the command palette.
# test = \"cargo test\"

# [agent]                 # Coding agents.
# mcp = true              # Let agents reach this window through `tinyeditor --mcp`; false: no socket.
# command = \"claude\"      # The agent that Agent: Open starts.
# protocol = \"terminal\"   # terminal: it runs in a terminal tab; acp: it talks to a panel (ACP).
# max_concurrent_builds = 2    # Max simultaneous heavy builds (`cargo`, `tsc`, `pytest`) in ACP.
# exec_idle_timeout_secs = 120 # Kill silent ACP `terminal/*` subprocesses after this many seconds.

# [plugins]               # Plugin registry & extra publisher Ed25519 keys.
# registry_url = \"https://raw.githubusercontent.com/bgauryy/tiny-editor/main/plugins/index.toml\"
# trusted_keys = []

# [keys]                  # Plugin shortcut overrides (`\"<id>.<cmd>\" = \"Alt+R\"` or `\"none\"`) and scoped secrets.
";

impl App {
    pub(super) fn connect_saved_profile(&mut self, id: String, revision: &str, login: bool) {
        if self.restricted || self.workspace_spec.is_empty() {
            return self.notify("Open and trust a workspace to run this CLI", true);
        }
        self.check_config();
        let Some(profile) = self.config.agent.profiles.get(&id) else {
            return self.notify("Personal profile no longer exists", true);
        };
        if crate::agent::connections::revision(profile) != revision {
            return self.notify(
                "The profile changed. Reload Settings before connecting.",
                true,
            );
        }
        if login {
            if tiny_core::agent::login::arguments(profile).is_none() {
                return self.notify("No vendor login for this profile", true);
            }
            let program = match std::env::current_exe() {
                Ok(path) => path,
                Err(err) => return self.fail(err.into()),
            };
            self.spawn_agent_terminal(
                program.to_string_lossy().into_owned(),
                vec![
                    "--agent-login".into(),
                    id,
                    revision.into(),
                    self.home.to_string_lossy().into_owned(),
                ],
            );
        } else {
            self.select_agent_profile(id);
            self.open_agent();
        }
    }

    pub(super) fn open_settings_toml(&mut self) {
        let path = self.config_file.path().to_owned();
        if !path.exists()
            && let Err(err) = std::fs::write(&path, CONFIG_TEMPLATE)
        {
            return self.notify(format!("could not create {}: {err}", path.display()), true);
        }
        self.open_file_at(&path, None, true);
    }

    /// Puts the settings into effect. Returns what could not be applied.
    pub(super) fn apply_config(&mut self) -> Option<String> {
        if let Ok(mut shared) = self.shared_config.write() {
            *shared = self.config.clone();
        }
        tiny_ui::design::apply(&self.ctx, self.code_size());
        self.refresh_min_secs
            .store(self.config.refresh_min_secs, Ordering::Relaxed);
        // The environment wins, then the theme picked in the app, then the settings file.
        let picked = match &self.ui_state.picked_theme {
            super::ui_state::PickedChoice::Picked(theme) => Some(theme.clone()),
            super::ui_state::PickedChoice::Inherited => None,
            super::ui_state::PickedChoice::Unloaded => self
                .store
                .as_ref()
                .and_then(|store| store.choice(THEME_CHOICE).ok().flatten()),
        };
        let wanted = tiny_core::app_env("THEME")
            .map(|name| name.to_string_lossy().into_owned())
            .or(picked)
            .or_else(|| self.config.theme.clone());
        let (themes, notice) = Themes::load(&self.home.join("themes"), wanted.as_deref());
        themes.apply(&self.ctx);
        self.themes = themes;
        self.apply_agent();
        // A changed `[lsp]` command replaces the server its open files use.
        crate::editor::prefs::EditorPrefs::from_config(&self.config).publish(&self.ctx);
        let (keymap, key_problems) = crate::shell::commands::Keymap::build(&self.config.keys);
        keymap.publish(&self.ctx);
        self.reconcile_lsp();
        let problems: Vec<String> = notice.into_iter().chain(key_problems).collect();
        (!problems.is_empty()).then(|| problems.join("\n"))
    }

    pub(crate) fn build_workspace_roots(&self) -> crate::agent::roots::WorkspaceRoots {
        let entries = self
            .all_workspace_roots()
            .into_iter()
            .filter_map(|(path, name, restricted)| {
                crate::agent::roots::RootEntry::new(path, name, restricted).ok()
            })
            .collect();
        crate::agent::roots::WorkspaceRoots {
            entries,
            exclude_globs: self.config.exclude_globs.clone(),
        }
    }

    /// Serves the MCP socket while `[agent] mcp` is on, and closes it when it is turned off.
    /// A socket that cannot start goes to the bell's history, never to a toast: the user did not
    /// ask for it at that moment.
    pub(super) fn apply_agent(&mut self) {
        let wanted_slots = self.config.agent.max_concurrent_builds.clamp(1, 8);
        if self.build_semaphore.max_slots() != wanted_slots {
            self.build_semaphore = tiny_core::agent::exec::BuildSemaphore::new(wanted_slots);
        }
        self.agent.build_semaphore = Some(Arc::clone(&self.build_semaphore));
        self.sync_agent_profile();
        for workspace in &mut self.parked_workspaces {
            workspace.agent.build_semaphore = Some(Arc::clone(&self.build_semaphore));
            workspace.agent.sync_profile(&self.config);
        }
        if self.workspace_spec.is_empty() {
            self.agent.stop_socket();
            return;
        }
        let roots = self.build_workspace_roots();
        if self.config.agent.mcp && self.agent.socket().is_some() {
            self.agent.update_roots(roots);
            return;
        }
        if !self.config.agent.mcp {
            self.agent.stop_socket();
            self.agent.update_roots(roots);
            return;
        }
        self.agent.stop_socket();
        if let Err(err) =
            self.agent
                .start_socket(&self.home, roots, self.tx.clone(), self.ctx.clone(), true)
        {
            let why = tiny_core::notify::Notification::new(
                "agent.socket",
                "Coding agents cannot reach this window",
                tiny_core::notify::Level::Warning,
                Source::App,
            )
            .body(format!("{err:#}"));
            let never = NeverChoices(self.store.as_deref());
            self.notifications.center.record(why, &never);
        }
    }

    /// The size of the code text: the size picked with the zoom commands, else the
    /// settings' size.
    pub(super) fn code_size(&self) -> f32 {
        match self.ui_state.picked_code_size {
            super::ui_state::PickedChoice::Picked(size) => size,
            super::ui_state::PickedChoice::Inherited => self.config.font_size,
            super::ui_state::PickedChoice::Unloaded => self
                .store
                .as_ref()
                .and_then(|store| store.choice(SIZE_CHOICE).ok().flatten())
                .and_then(|size| size.parse().ok())
                .unwrap_or(self.config.font_size),
        }
    }

    /// Makes the code text larger or smaller by `steps` points and remembers it off-thread;
    /// zero steps forgets the picked size.
    pub(super) fn zoom(&mut self, steps: i8) {
        let range = Config::FONT_SIZES;
        let size = (self.code_size() + f32::from(steps)).clamp(*range.start(), *range.end());
        let picked = if steps != 0 {
            self.ui_state.picked_code_size = super::ui_state::PickedChoice::Picked(size);
            Some(size.to_string())
        } else {
            self.ui_state.picked_code_size = super::ui_state::PickedChoice::Inherited;
            None
        };
        if let Some(store) = self.store.clone() {
            self.spawn(move || Msg::Quiet(store.set_choice(SIZE_CHOICE, picked.as_deref())));
        }
        tiny_ui::design::apply(&self.ctx, self.code_size());
    }

    /// Shows a theme without choosing it.
    pub(crate) fn preview_theme(&mut self, name: &str) {
        match self.picker_themes.iter().find(|theme| theme.name == name) {
            Some(theme) => {
                self.themes.choose(theme.clone());
                self.themes.apply(&self.ctx);
            }
            // The entry that follows the settings: show what they give.
            None => {
                let _ = self.apply_config();
            }
        }
    }

    /// Remembers the picked theme off-thread, or with `None` goes back to the one in effect.
    pub(super) fn choose_theme(&mut self, name: Option<String>) {
        if let Some(name) = name {
            // "Follow the settings" forgets the pick.
            let pick = (name != FOLLOW_SETTINGS).then_some(name);
            self.ui_state.picked_theme = match &pick {
                Some(chosen) => super::ui_state::PickedChoice::Picked(chosen.clone()),
                None => super::ui_state::PickedChoice::Inherited,
            };
            if let Some(store) = self.store.clone() {
                self.spawn(move || Msg::Quiet(store.set_choice(THEME_CHOICE, pick.as_deref())));
            }
        }
        if let Some(problem) = self.apply_config() {
            self.notify(problem, true);
        }
    }

    /// Re-reads the settings file when it changed on disk.
    pub(super) fn check_config(&mut self) {
        match self.config_file.poll() {
            None => {}
            Some(Ok((config, unknown))) => {
                self.config = config;
                let problem = self
                    .apply_config()
                    .or_else(|| unknown_keys_notice(&unknown));
                match problem {
                    Some(problem) => self.notify(problem, true),
                    None => self.notify("Settings applied", false),
                }
            }
            // The previous settings stay in effect.
            Some(Err(err)) => self.fail(err),
        }
    }

    /// Compares open files and the settings file with the disk. The open files are looked at
    /// on a worker (a `stat` each, and a read of one that changed); one look at a time.
    pub(super) fn check_disk(&mut self) {
        self.disk_checked = Instant::now();
        if !std::mem::replace(&mut self.ui_state.disk_looking, true) {
            let checks: Vec<_> = self
                .tabs
                .iter()
                .filter_map(|tab| match tab {
                    Tab::Editor(editor) => Some(editor.disk_check()),
                    _ => None,
                })
                .collect();
            self.spawn(move || {
                Msg::DiskSeen(
                    checks
                        .into_iter()
                        .filter_map(crate::editor::files::DiskCheck::look)
                        .collect(),
                )
            });
        }
        self.check_config();
        self.reconcile_plugins_if_changed();
    }

    /// Takes what the worker found on disk for the open files.
    pub(super) fn on_disk_seen(&mut self, seen: Vec<crate::editor::files::DiskSeen>) {
        self.ui_state.disk_looking = false;
        for found in seen {
            if let Some(editor) = super::tabs::editor_mut(&mut self.tabs, &found.path.clone()) {
                editor.apply_disk(found);
            }
        }
    }

    pub(super) fn trust(&mut self, folder: &Path) {
        if let Some(store) = &self.store
            && let Err(err) = store.trust(folder)
        {
            // The folder is trusted for this window even when that could not be saved.
            self.fail(err);
        } else {
            self.notify(format!("{} is trusted", folder.display()), false);
        }
        for extra in &mut self.extra_roots {
            if extra.path.starts_with(folder) {
                extra.restricted = false;
                if let Some(repo) = &extra.repo {
                    repo.set_restricted(false);
                }
            }
        }
        if self.root.starts_with(folder) {
            if let Some(repo) = &self.repo {
                repo.set_restricted(false);
            }
            self.restricted = false;
        }
        self.show_terminal = true;
        self.focus_terminal = true;
        self.refresh_status();
        self.plan_lsp_offers();
        // The open files get their language servers now.
        self.reconcile_lsp();
    }
}

pub(super) fn unknown_keys_notice(unknown: &[String]) -> Option<String> {
    (!unknown.is_empty()).then(|| {
        format!(
            "config.toml: unknown setting {} (ignored)",
            unknown.join(", ")
        )
    })
}

pub(super) fn read_config(home: &Path, problems: &mut Vec<String>) -> (Config, ConfigFile) {
    read_config_from(ConfigFile::new(home), problems)
}

/// [`read_config`] from a config file already set up, such as a test's without Pi.
pub(super) fn read_config_from(
    mut config_file: ConfigFile,
    problems: &mut Vec<String>,
) -> (Config, ConfigFile) {
    let config = match config_file.poll() {
        Some(Ok((config, unknown))) => {
            problems.extend(unknown_keys_notice(&unknown));
            config
        }
        Some(Err(err)) => {
            problems.push(format!("{err:#}"));
            Config::default()
        }
        None => Config::default(),
    };
    (config, config_file)
}

pub(super) fn open_store(home: &Path, problems: &mut Vec<String>) -> Option<Arc<Store>> {
    match Store::open(home) {
        Ok((store, notice)) => {
            problems.extend(notice);
            Some(Arc::new(store))
        }
        Err(err) => {
            problems.push(format!("{err:#}"));
            None
        }
    }
}
