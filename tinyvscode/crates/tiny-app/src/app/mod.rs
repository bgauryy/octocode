//! The window's state, its background work and what each user action does. Drawing is in
//! [`crate::shell::panels`] and [`crate::scm::panel`].

mod actions;
mod autosave;
#[cfg(test)]
mod behavior;
pub(crate) mod blame;
mod debugger;
mod dispatch;
mod drafts;
mod editing;
pub(crate) mod excerpts;
mod file_ops;
mod frame;
mod frame_stats;
mod git;
mod menus;
mod msg;
mod notify;
mod opened;
mod plugins;
pub(crate) mod process_explorer;
mod receive;
#[cfg(any(test, feature = "scripted"))]
mod scripted;
#[cfg(not(any(test, feature = "scripted")))]
#[path = "scripted_off.rs"]
mod scripted;
mod server_events;
mod server_msgs;
mod server_navigation;
mod server_worker;
pub(crate) mod servers;
mod session;
mod settings;
mod shortcuts;
mod start;
pub(crate) use tiny_core::symbols;
mod tabs;
pub(crate) mod tasks_runner;
mod terminal_menu;
mod terminals;
pub(crate) mod themes;
pub(crate) mod ui_state;
mod undo_files;
pub(crate) mod workspace;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use anyhow::Result;
use eframe::egui;
use eframe::egui::Context;
use frame_stats::FrameStats;
use tiny_core::config::{Config, ConfigFile, FolderTerminals, Session, SessionTab, Store};
use tiny_core::git::{Change, Commit, DiffKind, Repo, Status};
use tiny_core::notify::Notification;

use tiny_ui::theme::Theme;

use crate::agent::Agent;
use crate::app::themes::Themes;
use crate::editor::files::Node;
use crate::editor::highlight::Registry;
use crate::lsp::offer::LspOffers;
use crate::scm::diff::{DiffAction, DiffState};
use crate::scm::panel::ScmRow;
use crate::shell::menu;
use crate::shell::notify_view::{NeverChoices, Notifications};
use crate::shell::overlay::Overlay;
use crate::shell::search_view::SearchState;
use crate::shell::smoke::Smoke;
use crate::shell::watch::Poke;

pub use actions::{Action, BottomView, FoldOp, OnActive};
pub(crate) use editing::{last_text_focus, text_field_clipboard};
pub(crate) use file_ops::{DeleteAsk, Unsaved};
pub use msg::{Clip, Msg};
pub use plugins::LoadedPlugin;
pub use tabs::{SideView, Tab};
pub(crate) use tabs::{editor_index, editor_mut, editor_ref};
pub(crate) use terminals::TermTab;
pub use terminals::TerminalDo;

/// How long an informational notice stays in the status bar.
pub(crate) const NOTICE_FOR: Duration = Duration::from_secs(6);

/// How often open files and the settings file are compared with the disk, at most.
const DISK_CHECK_EVERY: Duration = Duration::from_secs(1);

/// How many recent commits the Source Control view lists.
const COMMITS_SHOWN: usize = 30;

/// How often the session is compared with the saved one, at most.
const SESSION_CHECK_EVERY: Duration = Duration::from_secs(2);

/// The name under which the store keeps the theme picked in the app.
const THEME_CHOICE: &str = "theme";

/// The name under which it keeps the code text size picked with the zoom commands.
const SIZE_CHOICE: &str = "font_size";

/// The change whose diff is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    pub change: Change,
    pub kind: DiffKind,
}

/// The key of a highlighting offer is this prefix and the file key.
const HIGHLIGHT_OFFER: &str = "hl.offer.";

/// The button of a highlighting offer that writes the plugin.
const ADD_HIGHLIGHTING: &str = "hl.add";

/// Startup timings printed when `TINYEDITOR_TIMING` is set.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each startup milestone fires at most once independently"
)]
struct Timing {
    started: Instant,
    first_frame: bool,
    first_ui_pass: bool,
    first_presentation: bool,
    /// The first git status was printed. Results are also taken in `logic`, before the
    /// first frame, so this does not end the timings.
    first_status: bool,
    first_explorer: bool,
    workspace_ready: bool,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "the window's on/off states are independent; grouping them would only rename the fields"
)]
pub struct App {
    pub(crate) workspace_spec: tiny_core::config::WorkspaceSpec,
    pub(crate) root: PathBuf,
    pub(crate) extra_roots: Vec<workspace::FolderRoot>,
    parked_workspaces: Vec<workspace::ParkedWorkspace>,
    pub(crate) jump_history: workspace::JumpHistory,
    #[expect(
        dead_code,
        reason = "held for the lifetime of the window so Drop unlinks `<home>/run/window-<pid>.ctl`"
    )]
    pub(super) handoff_listener: Option<workspace::handoff::HandoffListener>,
    pub(crate) base_home: PathBuf,
    pub(crate) active_profile: String,
    pub(crate) home: PathBuf,
    pub(crate) repo: Option<Repo>,
    /// The folder is not trusted: git and the shell run nothing it configures.
    pub(crate) restricted: bool,
    /// The user opened a shell in a restricted folder anyway.
    pub(crate) shell_allowed: bool,
    pub(crate) status: Status,
    status_seen: bool,
    /// The next status follows something the user did here, so its changes are not news.
    own_action: bool,
    /// Paths that changed without the user doing it here (in a terminal, by another
    /// program), until their diff is opened.
    pub(crate) changed_marks: HashSet<PathBuf>,
    /// The rows of the Source Control list, rebuilt when what they show changes.
    pub(crate) scm_rows: Vec<ScmRow>,
    /// Which sections of that list are folded, by `Group::index`.
    pub(crate) collapsed: [bool; 3],
    pub(crate) commits: Vec<Commit>,
    pub(crate) search: SearchState,
    /// The thread that watches the working tree; `None` outside a repository.
    poller: Option<Sender<Poke>>,
    /// Whether the window has focus, shared with that thread: it rests while it has not.
    focused: Arc<AtomicBool>,
    was_focused: bool,
    refresh_min_secs: Arc<AtomicU64>,
    pub(crate) tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub(super) sched_cursor: usize,
    pub(super) pending_logic_elapsed: Duration,
    pub(crate) ctx: Context,

    pub(crate) config: Config,
    pub(crate) shared_config: Arc<std::sync::RwLock<Config>>,
    config_file: ConfigFile,
    pub(crate) store: Option<Arc<Store>>,
    themes: Themes,
    /// The theme on show this frame.
    pub(crate) theme: Theme,
    saved_session: Session,
    saved_folder_terminals: FolderTerminals,
    /// The terminals of the session this window started from. A restricted window starts
    /// no shells, and saving that would lose them.
    session_terminals: (Vec<String>, bool),
    session_checked: Instant,
    /// Unsaved text a crash can still write out ([`App::keep_drafts`]).
    pub(crate) drafts: Arc<tiny_core::crash::Drafts>,
    /// What the saved session had open that needs the first status to restore.
    restore_diff: Option<(PathBuf, bool)>,
    restore_active: Option<SessionTab>,
    pub(crate) side_width: Option<f32>,
    pub(crate) terminal_height: Option<f32>,

    pub(crate) commit_message: String,
    pub(crate) amend: bool,
    pub(crate) selected: Option<Selected>,
    pub(crate) diff: Option<DiffState>,
    pub(crate) split: bool,

    pub(crate) tree: Node,
    /// Files changed since the tree was last read.
    tree_stale: bool,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active_tab: usize,
    pub(crate) files: Arc<[String]>,
    pub(crate) branches: Vec<String>,
    /// The themes the picker offers, listed when it opens.
    pub(crate) theme_list: Vec<String>,
    /// The themes behind that list, read once when the picker opens.
    picker_themes: Vec<Theme>,
    pub(crate) plugins: Vec<LoadedPlugin>,
    disk_checked: Instant,
    /// Files being read from disk for a tab.
    opening: usize,
    /// Latest requested line and activation for each in-flight open.
    opening_paths: BTreeMap<PathBuf, (Option<u32>, bool)>,
    /// The files of the restored session in their saved order, to put their tabs back in it.
    restore_order: Vec<Option<PathBuf>>,
    restore_editors: BTreeMap<PathBuf, tiny_core::config::EditorCheckpoint>,
    /// The language servers: by identity (one process per command), with the server each
    /// open document was sent to.
    lsp: servers::Servers,
    /// The problems language servers and plugins report, merged per file.
    pub(crate) diagnostics: BTreeMap<PathBuf, Arc<Vec<tiny_core::lsp::Diagnostic>>>,
    pub(crate) lsp_diagnostics: BTreeMap<PathBuf, Vec<tiny_core::lsp::Diagnostic>>,
    pub(crate) plugin_diagnostics: BTreeMap<(String, PathBuf), Vec<tiny_core::lsp::Diagnostic>>,
    /// Where the web view of the tab on show goes this frame.
    pub(crate) web_rect: Option<egui::Rect>,

    pub(crate) terminals: Vec<TermTab>,
    pub(crate) active_terminal: usize,
    /// The number the next terminal gets in its fallback id.
    next_terminal: u32,
    /// Next unique split-group identifier for standalone terminals.
    next_terminal_group: u64,
    /// The terminal tab being renamed and the text typed so far.
    pub(crate) renaming: Option<(usize, String)>,
    pub(crate) show_terminal: bool,
    pub(crate) bottom_view: BottomView,
    pub(crate) terminal_maximized: bool,
    pub(crate) show_terminal_list: bool,
    pub(crate) terminal_list_width: Option<f32>,
    pub(crate) focus_terminal: bool,
    pub(crate) terminal_focused: bool,
    pub(crate) show_sidebar: bool,
    pub(crate) side_view: SideView,

    overlay: Option<Overlay>,
    /// The right-click menu that is open.
    menu: Option<menu::Open>,
    /// How many menus were opened: each is a new pop-up to egui.
    menu_serial: u64,
    pub(crate) confirm_discard: Option<Vec<Change>>,
    /// An agent changeset waiting for the user to confirm its Revert: the agent and its files.
    pub(crate) confirm_revert: Option<(String, usize)>,
    pub(crate) confirm_delete: Option<DeleteAsk>,
    /// Discarding a hunk or lines from a menu, waiting for the user's answer.
    pub(crate) confirm_patch: Option<DiffAction>,
    pub(crate) unsaved: Option<Unsaved>,
    /// Tabs with unsaved edits still to ask about, after "Close Others" and the like.
    pub(crate) close_queue: Vec<PathBuf>,
    /// Commit was asked with nothing staged: offer to stage everything.
    pub(crate) ask_stage_all: bool,
    /// A plugin's request to run a command line, waiting for the user's answer.
    pub(crate) ask_terminal: Option<(String, String)>,
    /// Closing a terminal tab that is actively running a foreground job: `(tab_id, proc_name)`.
    pub(crate) confirm_close_terminal: Option<(u64, String)>,
    /// The user chose to close the window; unsaved files were dealt with.
    pub(crate) quitting: bool,
    /// The editor on show last frame, and whether its text had the keyboard: it is saved
    /// when it stops being either.
    last_editor: Option<(u64, bool)>,
    /// The undo histories of files whose tabs closed, newest last, for when they open again.
    closed_histories: Vec<(PathBuf, crate::editor::history::History)>,
    /// The file operations done in this window, newest last, for Undo.
    file_journal: VecDeque<crate::editor::undo::Op>,
    /// The items of this folder in the trash as last listed, for "File: Restore Deleted…",
    /// and their rows in its list.
    pub(crate) trash_items: Vec<crate::editor::undo::Trashed>,
    pub(crate) trash_labels: Vec<String>,
    /// Toasts, the bell's history and their rules; `notifications.center` is the
    /// `tiny_core::notify::Center`.
    pub(crate) notifications: Notifications,
    /// The MCP server of this window; empty while `[agent] mcp` is off or it could not start.
    pub(crate) agent: Agent,
    /// Shared heavy-build semaphore across the active workspace and all warm parked workspaces.
    pub(crate) build_semaphore: Arc<tiny_core::agent::exec::BuildSemaphore>,
    /// Language-server offers on show, installs running, and the catalog with plugin servers.
    lsp_offers: LspOffers,
    /// The grouped language-server offer was planned for this window.
    lsp_planned: bool,
    /// The languages the loaded plugins add, checked before the built-in ones. Rebuilt when
    /// the plugins load; editors and viewers keep the language they were given from it.
    pub(crate) languages: Arc<Registry>,
    post_first_frame_done: bool,
    persist_trust_on_start: bool,
    /// The plugins have loaded once: only then is a highlighting offer made, since a
    /// plugin may already add the language.
    plugins_loaded: bool,
    /// The file keys a highlighting offer was made for in this window.
    highlight_offered: HashSet<String>,
    /// Whether the right and bottom panels of plugin views are on show (when there are any).
    pub(crate) show_plugin_right: bool,
    pub(crate) show_plugin_bottom: bool,
    /// Whether the right-hand Agent & Activity panel is on show.
    pub(crate) show_agent_panel: bool,
    pub(crate) selected_right_view: Option<(String, String)>,
    pub(crate) selected_bottom_view: Option<(String, String)>,
    pub(crate) active_rail_plugin: Option<(String, String)>,
    pub(crate) plugin_install_input: String,
    pub(crate) plugin_install_dev: bool,
    pub(crate) plugin_installing: bool,
    pub(crate) pending_plugin_install: Option<tiny_core::plugin::package::StagedInstall>,
    /// Plugin installs and uninstalls in flight, one per plugin, and those waiting.
    pub(crate) plugin_updates: plugins::Updates,
    pub(crate) bisect: Option<plugins::PluginBisect>,
    pub(crate) symbol_index: symbols::SymbolIndex,
    pub(crate) ui_state: ui_state::UiState,
    pub(super) last_plugin_active: Option<(PathBuf, Option<usize>)>,
    pub(crate) actions: Vec<Action>,
    smoke: Option<Smoke>,
    /// Process start, kept until the startup timings have been printed.
    timing: Option<Timing>,
    /// Frames drawn since the count was last printed, when `TINYEDITOR_TIMING` is set. An
    /// idle window should draw none.
    frames: Option<FrameStats>,
    /// Lines to select once the scripted run's diff has loaded.
    smoke_lines: Vec<(usize, usize)>,
}

impl App {
    /// Where deleted items go, so that Undo can bring them back.
    fn trash_dir(&self) -> PathBuf {
        self.home.join("trash")
    }

    /// Runs `work` on a background thread and wakes the UI when its message arrives.
    pub(crate) fn spawn(&self, work: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            // The receiver is gone only when the window has closed.
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    fn with_repo(&self, work: impl FnOnce(&Repo) -> Msg + Send + 'static) {
        if let Some(repo) = self.repo.clone() {
            self.spawn(move || work(&repo));
        }
    }

    /// Runs a git command that changes the repository, then refreshes.
    fn mutate(&self, done: &'static str, work: impl FnOnce(&Repo) -> Result<()> + Send + 'static) {
        self.with_repo(move |repo| Msg::Done(work(repo).map(|()| done.to_owned())));
    }

    /// A one-line notice as a notification: an error stays until dismissed, the rest expire.
    pub(crate) fn notify(&mut self, text: impl Into<String>, error: bool) {
        let text = text.into();
        if !text.is_empty() {
            let never = NeverChoices(self.store.as_deref());
            self.notifications
                .center
                .post(Notification::from_notice(&text, error), &never);
            self.ctx.request_repaint();
        }
    }

    /// Shows an error in the status bar until it is dismissed.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "callers hand over the error they hold; it is reported, not kept"
    )]
    pub(crate) fn fail(&mut self, err: anyhow::Error) {
        self.notify(format!("{err:#}"), true);
    }
}
