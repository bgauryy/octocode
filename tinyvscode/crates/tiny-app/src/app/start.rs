//! Opening a window: settings, the state store, the workspace or Welcome home screen,
//! the repository watcher, then the saved session and the plugins.

mod prepare;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use tiny_core::config::{Config, ConfigFile, FolderTerminals, Session, Store, WorkspaceSpec};
use tiny_core::git::Status;

use tiny_ui::theme::Theme;

use crate::agent::Agent;
use crate::app::themes::Themes;
use crate::editor::files::Node;
use crate::editor::highlight::Registry;
use crate::lsp::offer::LspOffers;
use crate::shell::notify_view::Notifications;
use crate::shell::search_view::SearchState;
use crate::shell::smoke::Smoke;
use crate::shell::watch::watch_repo;

use super::actions::BottomView;
use super::frame_stats::FrameStats;
#[cfg(test)]
use super::settings::{open_store, read_config_from};
use super::tabs::{SideView, Tab};
use super::workspace::JumpHistory;
use super::{App, Timing};

/// What [`App::creator`] reads before the window's state is made.
struct Start {
    base_home: PathBuf,
    active_profile: String,
    home: PathBuf,
    workspace: prepare::Workspace,
    initial_file: Option<PathBuf>,
    trust: bool,
    started: Instant,
    config: Config,
    config_file: ConfigFile,
    store: Option<Arc<Store>>,
    /// Problems to show once the window is up.
    problems: Vec<String>,
}

impl App {
    /// Read the profile and open the database while the native window and GL context initialize.
    pub fn creator(
        spec: WorkspaceSpec,
        initial_file: Option<PathBuf>,
        trust: bool,
        started: Instant,
        drafts: Arc<tiny_core::crash::Drafts>,
    ) -> eframe::AppCreator<'static> {
        let prepared =
            std::thread::spawn(move || Start::prepare(spec, initial_file, trust, started));
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            tiny_ui::typeface::install(&ctx);
            let quit = crate::shell::quit::install(&ctx);
            let mut start = prepared
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            if let Err(err) = quit {
                start
                    .problems
                    .push(format!("Cmd+Q will not ask about unsaved edits: {err}"));
            }
            let mut app = Self::open(ctx, start);
            app.drafts = drafts;
            Ok(Box::new(app))
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(home: PathBuf, folder: PathBuf, trust: bool) -> Self {
        let _ = tiny_core::config::ensure_home(&home);
        let mut problems = Vec::new();
        // A test stands for a machine without Pi: the developer's models.json stays out.
        let file = ConfigFile::with_pi_folders(&home, tiny_core::config::PiFolders::none());
        let (config, config_file) = read_config_from(file, &mut problems);
        let store = open_store(&home, &mut problems);
        // Test fixtures inside a checkout must never expand to the enclosing repository.
        // Keep a fixture's own repository, but do not read or mutate the developer's tree.
        let folder = folder.canonicalize().unwrap_or(folder);
        let mut workspace = prepare::Workspace::load(
            WorkspaceSpec::SingleFolder(folder.clone()),
            trust,
            store.as_deref(),
        );
        let source_checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../..")
            .canonicalize()
            .expect("source checkout exists");
        if workspace.root == source_checkout {
            workspace.root = folder.clone();
            workspace.spec = WorkspaceSpec::SingleFolder(folder);
            workspace.repo = None;
            workspace.session = None;
        }
        Self::open(
            tiny_ui::typeface::test_context(),
            Start {
                base_home: home.clone(),
                active_profile: "default".to_owned(),
                home,
                workspace,
                initial_file: None,
                trust,
                started: Instant::now(),
                config,
                config_file,
                store,
                problems,
            },
        )
    }

    fn open(ctx: Context, mut start: Start) -> Self {
        let initial_file = start.initial_file.take();
        let session = start.workspace.session.take();
        let welcome = start.workspace.spec.is_empty();
        let mut problems = std::mem::take(&mut start.problems);
        problems.extend(start.workspace.recovery_error.take());
        let mut app = Self::fresh(ctx, start);
        app.update_viewport_title();
        if welcome {
            app.tabs = vec![Tab::Welcome];
            app.show_sidebar = false;
            app.show_terminal = false;
            problems.extend(app.apply_config());
            if !problems.is_empty() {
                app.notify(problems.join("\n"), true);
            }
            app.load_plugins();
            spawn_trash_clean(app.trash_dir());
            spawn_sandbox_sweep(app.home.clone());
            return app;
        }

        app.rebuild_extra_roots();
        problems.extend(app.apply_config());
        let saved = session.clone();
        if let Some(session) = session {
            app.restore_session(session);
        }
        if let Some(file) = initial_file {
            app.open_file_at(&file, None, true);
        }
        app.saved_session = saved.unwrap_or_else(|| app.session());

        if !problems.is_empty() {
            app.notify(problems.join("\n"), true);
        }
        app.load_plugins();
        spawn_sandbox_sweep(app.home.clone());
        app
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one line per field of `App`; splitting the literal would only scatter them"
    )]
    fn fresh(ctx: Context, start: Start) -> Self {
        let Start {
            base_home,
            active_profile,
            home,
            trust,
            started,
            config,
            config_file,
            store,
            workspace:
                prepare::Workspace {
                    spec: workspace_spec,
                    repo,
                    root,
                    trusted,
                    ..
                },
            ..
        } = start;
        let (tx, rx) = channel();
        let focused = Arc::new(AtomicBool::new(true));
        let refresh_min_secs = Arc::new(AtomicU64::new(config.refresh_min_secs));
        let poller = repo.clone().map(|repo| {
            let (poke, pokes) = channel();
            let (tx, ctx, focused) = (tx.clone(), ctx.clone(), Arc::clone(&focused));
            let pause = Arc::clone(&refresh_min_secs);
            std::thread::spawn(move || watch_repo(&repo, &pokes, &focused, &pause, &tx, &ctx));
            poke
        });
        // A scripted run's pictures must not catch a moving frame, unless motion is what
        // the run checks (`TINYEDITOR_SMOKE_MOTION`).
        tiny_ui::design::motion::set_scripted(
            tiny_core::app_env("SMOKE").is_some() && tiny_core::app_env("SMOKE_MOTION").is_none(),
        );
        let handoff_listener = (tiny_core::app_env("SMOKE").is_none() && !cfg!(test)).then(|| {
            super::workspace::handoff::start_listener(&base_home, tx.clone(), ctx.clone())
        });
        let (home_for_lsp, ctx_for_lsp) = (home.clone(), ctx.clone());
        let build_semaphore =
            tiny_core::agent::exec::BuildSemaphore::new(config.agent.max_concurrent_builds);
        let mut initial_agent = Agent::default();
        initial_agent.build_semaphore = Some(Arc::clone(&build_semaphore));
        let shared_config = Arc::new(std::sync::RwLock::new(config.clone()));
        let tree = if workspace_spec.is_empty() {
            Node::empty()
        } else {
            Node::root_lazy(&root)
        };
        Self {
            workspace_spec,
            root,
            extra_roots: Vec::new(),
            parked_workspaces: Vec::new(),
            jump_history: JumpHistory::default(),
            handoff_listener,
            base_home,
            active_profile,
            home,
            repo,
            restricted: !trusted,
            shell_allowed: false,
            status: Status::default(),
            status_seen: false,
            own_action: false,
            changed_marks: HashSet::new(),
            scm_rows: crate::scm::panel::rows(&Status::default(), [false; 3], 0),
            collapsed: [false; 3],
            commits: Vec::new(),
            search: SearchState::default(),
            poller,
            focused,
            was_focused: true,
            refresh_min_secs,
            tx,
            rx,
            sched_cursor: 0,
            pending_logic_elapsed: Duration::ZERO,
            ctx,
            config,
            shared_config,
            config_file,
            store,
            themes: Themes::load(Path::new(""), None).0,
            theme: Theme::dark(),
            saved_session: Session::default(),
            saved_folder_terminals: FolderTerminals::default(),
            session_terminals: (Vec::new(), true),
            session_checked: Instant::now(),
            drafts: Arc::default(),
            restore_diff: None,
            restore_active: None,
            side_width: None,
            terminal_height: None,
            commit_message: String::new(),
            amend: false,
            selected: None,
            diff: None,
            split: false,
            tree,
            tree_stale: false,
            tabs: Vec::new(),
            active_tab: 0,
            files: Arc::default(),
            branches: Vec::new(),
            theme_list: Vec::new(),
            picker_themes: Vec::new(),
            plugins: Vec::new(),
            disk_checked: Instant::now(),
            opening: 0,
            opening_paths: BTreeMap::new(),
            restore_order: Vec::new(),
            restore_editors: BTreeMap::default(),
            lsp: super::servers::Servers::default(),
            diagnostics: BTreeMap::new(),
            lsp_diagnostics: BTreeMap::new(),
            plugin_diagnostics: BTreeMap::new(),
            web_rect: None,
            terminals: Vec::new(),
            active_terminal: 0,
            next_terminal: 1,
            next_terminal_group: 1,
            renaming: None,
            show_terminal: trusted,
            bottom_view: BottomView::Terminal,
            terminal_maximized: false,
            show_terminal_list: true,
            terminal_list_width: None,
            focus_terminal: trusted,
            terminal_focused: false,
            show_sidebar: true,
            side_view: SideView::SourceControl,
            overlay: None,
            menu: None,
            menu_serial: 0,
            confirm_discard: None,
            confirm_revert: None,
            confirm_delete: None,
            confirm_patch: None,
            unsaved: None,
            close_queue: Vec::new(),
            ask_stage_all: false,
            ask_terminal: None,
            confirm_close_terminal: None,
            quitting: false,
            last_editor: None,
            closed_histories: Vec::new(),
            file_journal: VecDeque::new(),
            trash_items: Vec::new(),
            trash_labels: Vec::new(),
            notifications: Notifications::new(),
            agent: initial_agent,
            build_semaphore,
            lsp_offers: LspOffers::new(&home_for_lsp, {
                let ctx = ctx_for_lsp;
                Arc::new(move || ctx.request_repaint())
            }),
            lsp_planned: false,
            languages: Arc::new(Registry::default()),
            post_first_frame_done: false,
            persist_trust_on_start: trust,
            plugins_loaded: false,
            highlight_offered: HashSet::new(),
            show_plugin_right: true,
            show_plugin_bottom: true,
            show_agent_panel: false,
            selected_right_view: None,
            selected_bottom_view: None,
            active_rail_plugin: None,
            plugin_install_input: String::new(),
            plugin_install_dev: false,
            plugin_installing: false,
            pending_plugin_install: None,
            plugin_updates: super::plugins::Updates::default(),
            bisect: None,
            symbol_index: super::symbols::SymbolIndex::default(),
            ui_state: super::ui_state::UiState::default(),
            last_plugin_active: None,
            actions: Vec::new(),
            smoke: Smoke::from_env(),
            timing: tiny_core::app_env("TIMING").map(|_| Timing {
                started,
                first_frame: false,
                first_ui_pass: false,
                first_presentation: false,
                first_status: false,
                first_explorer: false,
                workspace_ready: false,
            }),
            frames: tiny_core::app_env("TIMING").map(|_| FrameStats::new()),
            smoke_lines: Vec::new(),
        }
    }
}

/// How old an agent's worktree sandbox gets before startup removes it, when it holds no work.
const SANDBOX_MAX_AGE: Duration = Duration::from_hours(7 * 24);

/// Removes agent worktree sandboxes older than [`SANDBOX_MAX_AGE`] that hold no uncommitted or
/// unmerged work, on a worker.
fn spawn_sandbox_sweep(home: PathBuf) {
    std::thread::spawn(move || {
        tiny_core::git::AgentSandbox::sweep_stale(&home, SANDBOX_MAX_AGE);
    });
}

pub(super) fn spawn_trash_clean(trash: PathBuf) {
    std::thread::spawn(move || {
        crate::editor::undo::clean_trash(
            &trash,
            std::time::SystemTime::now(),
            Duration::from_secs(crate::editor::undo::TRASH_DAYS * 24 * 3600),
            crate::editor::undo::TRASH_BYTES,
        );
    });
}
