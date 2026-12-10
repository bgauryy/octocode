//! Terminal tabs: starting shells and daemon-backed task/agent PTYs, splitting, and closing.

mod pump;

use std::path::Path;
use std::sync::Arc;

use tiny_core::config::{FolderTerminals, SavedTerminal, Store, TERMINAL_SNAPSHOT_BYTES};

use crate::terminal::session::{GridSize, Terminal};
use crate::terminal::view::TermView;

use super::App;
use super::actions::BottomView;

/// Maximum scrollback lines persisted per terminal tab in cold snapshots.
const COLD_SCROLLBACK_LINES: usize = 400;

pub(crate) fn build_folder_terminals(tabs: &[TermTab], active: usize) -> FolderTerminals {
    FolderTerminals {
        tabs: tabs
            .iter()
            .map(|tab| SavedTerminal {
                id: tab.terminal.daemon_id().unwrap_or(tab.id),
                group_id: tab.group_id,
                custom_title: tab.custom_title.clone(),
                title: tab.title.clone(),
                cwd: Some(tab.terminal.cwd().to_path_buf()),
            })
            .collect(),
        active: active.min(tabs.len().saturating_sub(1)),
    }
}

#[expect(
    clippy::print_stderr,
    reason = "report shutdown persistence failures when the UI is gone"
)]
pub(crate) fn persist_terminal_snapshots(tabs: &[TermTab], store: &Store) {
    if let Err(error) = save_scrollback_texts(scrollback_texts(tabs), store) {
        eprintln!("terminal snapshot: {error:#}");
    }
}

/// Each terminal's cold scrollback as text, by the id its snapshot is stored under. This is
/// the part that needs the terminals; compressing and committing it does not.
pub(crate) fn scrollback_texts(tabs: &[TermTab]) -> Vec<(u64, String)> {
    tabs.iter()
        .map(|tab| {
            let id = tab.terminal.daemon_id().unwrap_or(tab.id);
            (
                id,
                tab.terminal.export_scrollback_text(COLD_SCROLLBACK_LINES),
            )
        })
        .collect()
}

/// Compresses and commits what [`scrollback_texts`] took: one store write per terminal.
pub(crate) fn save_scrollback_texts(
    texts: Vec<(u64, String)>,
    store: &Store,
) -> anyhow::Result<()> {
    for (id, text) in texts {
        if let Some(bytes) =
            crate::terminal::daemon::encode_cold_snapshot(&text, TERMINAL_SNAPSHOT_BYTES)
        {
            store.save_terminal_snapshot(id, &bytes)?;
        }
    }
    Ok(())
}

/// One shell of the terminal panel.
pub(crate) struct TermTab {
    pub(crate) id: u64,
    /// Split-group identifier; terminals sharing `group_id` render side by side.
    pub(crate) group_id: u64,
    pub(crate) terminal: Terminal,
    pub(crate) view: TermView,
    pub(crate) custom_title: Option<String>,
    pub(crate) fallback_title: String,
    pub(crate) title: String,
}

/// What the terminal's menus do. The numbers are terminal tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalDo {
    Copy,
    Paste,
    SelectAll,
    /// Opens the floating Find bar inside the active terminal.
    Find,
    /// Empties the screen and the scrollback.
    Clear,
    ClearAt(usize),
    Split(usize),
    Rename(usize),
    Close(usize),
    CloseOthers(usize),
}

impl App {
    pub(crate) fn restart_terminal(&mut self, index: usize) {
        if self.restricted {
            return;
        }
        let Some(tab) = self.terminals.get(index) else {
            return;
        };
        if !tab.terminal.disconnected() {
            return;
        }
        let cwd = tab.terminal.cwd().to_owned();
        let title = tab.custom_title.clone();
        let group = tab.group_id;
        let history = tab.terminal.export_scrollback_text(COLD_SCROLLBACK_LINES);
        self.terminals.remove(index);
        self.new_terminal_persistent(
            &cwd,
            title,
            None,
            None,
            Some(group),
            Some(index),
            Some(&history),
        );
    }

    pub(super) fn current_folder_terminals(&self) -> FolderTerminals {
        build_folder_terminals(&self.terminals, self.active_terminal)
    }

    /// Splits the terminal at `index` side by side in the same working directory and group.
    pub(crate) fn split_terminal(&mut self, index: usize) {
        if self.workspace_spec.is_empty() {
            return self.notify("Open a folder first to start a terminal", true);
        }
        if self.restricted && !self.shell_allowed {
            self.show_terminal = true;
            self.bottom_view = BottomView::Terminal;
            return;
        }
        let Some((folder, group_id)) = self
            .terminals
            .get(index)
            .map(|t| (t.terminal.cwd().to_path_buf(), t.group_id))
        else {
            return self.new_terminal(None, None);
        };
        let last_in_group = self
            .terminals
            .iter()
            .rposition(|t| t.group_id == group_id)
            .unwrap_or(index);
        self.bottom_view = BottomView::Terminal;
        self.new_terminal_persistent(
            &folder,
            None,
            None,
            None,
            Some(group_id),
            Some(last_in_group + 1),
            None,
        );
    }

    /// Starts another shell and shows it. With `command`, types that command line into it.
    pub(crate) fn new_terminal(&mut self, title: Option<String>, command: Option<String>) {
        if self.workspace_spec.is_empty() {
            return self.notify("Open a folder first to start a terminal", true);
        }
        let root = self.root.clone();
        self.new_terminal_in(&root, title, command);
    }

    /// [`App::new_terminal`] with the shell started in `folder`.
    pub(super) fn new_terminal_in(
        &mut self,
        folder: &Path,
        title: Option<String>,
        command: Option<String>,
    ) {
        self.bottom_view = BottomView::Terminal;
        self.new_terminal_persistent(folder, title, command, None, None, None, None);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each is a separate part of a restored or new terminal; callers name them in place"
    )]
    pub(super) fn new_terminal_persistent(
        &mut self,
        folder: &Path,
        custom_title: Option<String>,
        command: Option<String>,
        saved_id: Option<u64>,
        group_id: Option<u64>,
        insert_at: Option<usize>,
        cold_history: Option<&str>,
    ) {
        let ctx = self.ctx.clone();
        let wake = Arc::new(move || ctx.request_repaint());
        let size = GridSize {
            columns: 80,
            lines: 24,
        };
        let program = self.config.shell.clone().map(|shell| (shell, Vec::new()));
        let shell_name = self
            .config
            .shell
            .clone()
            .or_else(|| std::env::var("SHELL").ok());
        let socket = self.agent.socket();
        let use_daemon = (tiny_core::app_env("SMOKE").is_none()
            || tiny_core::app_env("SMOKE_DAEMON").is_some())
            && !self.root.as_os_str().is_empty();
        let spawned = if use_daemon {
            Terminal::spawn_persistent(
                &self.home,
                &self.root,
                folder,
                saved_id.unwrap_or(0),
                cold_history,
                program,
                size,
                wake,
                self.config.scrollback,
                socket,
            )
        } else {
            Terminal::spawn(folder, program, size, wake, self.config.scrollback, socket)
        };
        match spawned {
            Ok(terminal) => {
                if let Some(command) = command {
                    terminal.write(format!("{command}\r").into_bytes());
                }
                let name = shell_name
                    .as_deref()
                    .and_then(|shell| shell.rsplit('/').next())
                    .filter(|name| !name.is_empty())
                    .unwrap_or("shell");
                let tab = self.terminal_tab(terminal, name, custom_title, saved_id, group_id);
                self.insert_terminal(tab, insert_at);
            }
            Err(err) => {
                self.fail(err);
                self.show_terminal = !self.terminals.is_empty();
            }
        }
    }

    fn terminal_tab(
        &mut self,
        terminal: Terminal,
        name: &str,
        custom_title: Option<String>,
        saved_id: Option<u64>,
        group_id: Option<u64>,
    ) -> TermTab {
        let num = self.next_terminal;
        self.next_terminal += 1;
        let assigned_group = group_id.unwrap_or_else(|| {
            let g = self.next_terminal_group;
            self.next_terminal_group += 1;
            g
        });
        let fallback_title = name.to_owned();
        let custom_title = custom_title.filter(|t| !t.trim().is_empty());
        let title = terminal.smart_title(custom_title.as_deref(), &fallback_title);
        let id = terminal
            .daemon_id()
            .or(saved_id)
            .unwrap_or(0x8000_0000_0000_0000 | u64::from(num));
        TermTab {
            id,
            group_id: assigned_group,
            terminal,
            view: TermView::default(),
            custom_title,
            fallback_title,
            title,
        }
    }

    fn insert_terminal(&mut self, tab: TermTab, insert_at: Option<usize>) {
        let target_idx = match insert_at {
            Some(pos) if pos <= self.terminals.len() => {
                if let Some((ren_idx, _)) = &mut self.renaming
                    && *ren_idx >= pos
                {
                    *ren_idx += 1;
                }
                self.terminals.insert(pos, tab);
                pos
            }
            _ => {
                self.terminals.push(tab);
                self.terminals.len() - 1
            }
        };
        self.active_terminal = target_idx;
        self.show_terminal = true;
        self.focus_terminal = true;
    }

    pub(crate) fn run_in_terminal(&mut self, title: String, command: String) {
        if self.restricted {
            return self.notify("Trust this folder to run commands in it", true);
        }
        self.new_terminal(Some(title), Some(command));
    }

    /// Spawns `[agent] command` in a daemon-backed PTY tab with `TINYEDITOR_SOCKET` set.
    pub(crate) fn spawn_agent_terminal(&mut self, prog: String, words: Vec<String>) -> Option<u64> {
        if self.workspace_spec.is_empty() {
            self.notify("Open a folder first to run a coding agent", true);
            return None;
        }
        let label = prog
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("agent")
            .to_owned();
        let ctx = self.ctx.clone();
        let wake = Arc::new(move || ctx.request_repaint());
        let size = GridSize {
            columns: 80,
            lines: 24,
        };
        let socket = self.agent.socket();
        let spawned = if tiny_core::app_env("SMOKE").is_none() && !self.root.as_os_str().is_empty()
        {
            Terminal::spawn_persistent(
                &self.home,
                &self.root,
                &self.root,
                0,
                None,
                Some((prog, words)),
                size,
                wake,
                self.config.scrollback,
                socket,
            )
        } else {
            Terminal::spawn(
                &self.root,
                Some((prog, words)),
                size,
                wake,
                self.config.scrollback,
                socket,
            )
        };
        match spawned {
            Ok(terminal) => {
                let custom = Some(label.clone());
                let tab = self.terminal_tab(terminal, &label, custom, None, None);
                let id = tab.id;
                self.bottom_view = BottomView::Terminal;
                self.insert_terminal(tab, None);
                Some(id)
            }
            Err(err) => {
                self.fail(err);
                None
            }
        }
    }
}
