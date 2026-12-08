//! The frame loop: what each frame takes in, draws and carries out, in order, and what runs
//! on every frame even while the window is hidden.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui::{Context, Ui};

use crate::shell::smoke::{Smoke, SmokeStep};

use super::file_ops::Unsaved;
use super::msg::Msg;
use super::tabs::Tab;
use super::{App, DISK_CHECK_EVERY, SESSION_CHECK_EVERY};

impl eframe::App for App {
    #[expect(
        clippy::print_stderr,
        reason = "a scripted run reports each step on standard error"
    )]
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.first_frame(&ctx);
        let frame_started = Instant::now();
        let active = self.themes.active(ctx.global_style().visuals.dark_mode);
        if *active != self.theme {
            self.theme = active.clone();
            crate::editor::highlight::CodeColors::of(&self.theme).publish(&ctx);
        }
        self.receive_scheduled(&ctx);
        self.drain_plugin_form_submissions();
        self.poll_editor_plugin_snapshots();
        // Timers and expiry of toasts; asks for a frame when the next one expires.
        self.notifications.tick(&ctx);
        crate::look::design::motion::sync_style(&ctx);
        // An install's events wake a frame (its waker); this takes them.
        if self.lsp_offers.installing() {
            for effect in self.lsp_offers.poll() {
                self.apply_lsp(effect);
            }
        }
        self.follow_focus(&ctx);
        self.autosave(&ctx);
        if self.session_checked.elapsed() >= SESSION_CHECK_EVERY {
            self.save_session(false);
            self.enforce_warm_budgets();
            self.check_lsp_rss_budget();
        }
        self.pump_terminals();
        self.shortcuts(ui);
        match self.smoke.as_mut().map(|smoke| smoke.tick(&ctx)) {
            Some(SmokeStep::Apply) => self.apply_smoke(),
            Some(SmokeStep::Act(action)) => self.smoke_action(&action),
            Some(SmokeStep::Picture) => {
                eprintln!("tinyeditor: smoke: after all: {}", self.smoke_state());
            }
            Some(SmokeStep::Wait) | None => {}
        }

        // Web views are children of the window: they are made here, where the window is at
        // hand, and placed after the frame is laid out.
        let log = self.frames.is_some();
        // Only the tab on show: a restored session does not start a web view per tab.
        if let Some(Tab::Web(web)) = self.tabs.get_mut(self.active_tab) {
            web.ensure(frame, &ctx, log);
        }
        self.web_rect = None;
        self.panels(ui);
        self.context_menu(&ctx);
        self.dialogs(&ctx);
        if let Some(mut overlay) = self.overlay.take() {
            let keep = overlay.show(&ctx, self);
            if keep && self.overlay.is_none() {
                self.overlay = Some(overlay);
            }
        }
        self.notifications
            .toasts(&ctx, &self.theme, self.ui_state.right_panel_width);
        self.answer_notifications();
        self.run_actions();
        self.place_web_views();
        self.tick_scripted_benches(&ctx);
        self.finish_ui_pass_milestones(&ctx);
        let logic_took = std::mem::take(&mut self.pending_logic_elapsed);
        if let Some(stats) = &mut self.frames {
            stats.record(logic_took + frame_started.elapsed());
            if stats.since.elapsed() >= Duration::from_secs(5) {
                stats.print();
            }
        }
    }

    /// Runs on every frame, also on those eframe does not draw because the window is
    /// minimized or covered: a close asked for then must still wait for the unsaved edits.
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Fair budgeted drain across active and warm workspaces; schedules a repaint when capped
        // so background and agent requests complete while hidden without starving UI frames.
        let logic_started = Instant::now();
        self.receive_scheduled(ctx);
        if self.disk_checked.elapsed() >= DISK_CHECK_EVERY {
            self.check_disk();
        }
        self.pump_terminals();
        self.answer_notifications();
        self.pending_logic_elapsed += logic_started.elapsed();
        // A scripted run closes its window once the picture is saved, without asking.
        if self.smoke.as_ref().is_some_and(Smoke::finished) {
            self.quitting = true;
        }
        // Cmd+Q and the like: close the window, which asks about unsaved edits first. It may
        // be minimized or behind others; the question needs it on show.
        if crate::shell::quit::asked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let closing = ctx.input(|input| input.viewport().close_requested()) && !self.quitting;
        // With saving on, closing saves; only edits that could not be saved ask.
        if closing && self.autosave_on() {
            self.save_all();
            for parked in &mut self.parked_workspaces {
                for tab in &mut parked.tabs {
                    if let Tab::Editor(ed) = tab
                        && ed.dirty
                    {
                        let _ = ed.save(false);
                    }
                }
            }
        }
        let parked_dirty = self
            .parked_workspaces
            .iter()
            .find_map(|p| (p.dirty_tab_count() > 0).then(|| p.spec.clone()));
        if closing
            && (self
                .tabs
                .iter()
                .any(|tab| matches!(tab, Tab::Editor(editor) if editor.dirty))
                || parked_dirty.is_some())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if let Some(spec) = parked_dirty {
                self.switch_workspace(spec);
            }
            self.unsaved = Some(Unsaved::Quit);
        }
    }

    fn raw_input_hook(&mut self, ctx: &Context, raw_input: &mut egui::RawInput) {
        if let Some(smoke) = &mut self.smoke {
            smoke.inject(ctx, raw_input);
        }
        Self::inject_scripted_bench_input(ctx, raw_input);
    }

    #[expect(
        clippy::print_stderr,
        reason = "a scripted run reports each step on standard error"
    )]
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.smoke.as_ref().is_some_and(|smoke| !smoke.finished()) {
            eprintln!("tinyeditor: smoke: window closed: {}", self.smoke_state());
        }
        // The last chance for edits made since the last save, however the window closes.
        if self.autosave_on() {
            self.save_all();
            for parked in &mut self.parked_workspaces {
                for tab in &mut parked.tabs {
                    if let Tab::Editor(ed) = tab
                        && ed.dirty
                    {
                        let _ = ed.save(false);
                    }
                }
            }
        }
        self.save_session(true);
        self.persist_parked_workspaces();
        self.restore_abandoned_bisect_on_exit();
        self.agent.stop_socket();
        self.parked_workspaces.clear();
        self.plugins.clear();
        if let Some(store_arc) = &mut self.store
            && let Some(store) = Arc::get_mut(store_arc)
        {
            let _ = store.compact_if_over(&self.home, tiny_config::COMPACT_THRESHOLD_BYTES);
        }
        if let Some(stats) = &mut self.frames {
            stats.print();
        }
    }
}

impl App {
    /// The startup timing of the first frame, and what waits for it: the system's fonts, and
    /// trusting the folder the command line named.
    #[expect(
        clippy::print_stderr,
        reason = "startup and frame timings are printed only when TINYEDITOR_TIMING asks for them"
    )]
    pub(crate) fn first_frame(&mut self, ctx: &Context) {
        if let Some(timing) = &mut self.timing {
            if !std::mem::replace(&mut timing.first_frame, true) {
                eprintln!(
                    "tinyeditor: first frame after {} ms",
                    timing.started.elapsed().as_millis()
                );
            } else if timing.first_ui_pass
                && !std::mem::replace(&mut timing.first_presentation, true)
            {
                eprintln!(
                    "tinyeditor: first presentation after {} ms",
                    timing.started.elapsed().as_millis()
                );
            }
        }
        if !std::mem::replace(&mut self.post_first_frame_done, true) {
            ctx.add_font_provider(Arc::new(crate::look::fonts::OsFontProvider::new()));
            if self.explorer_visible()
                && !self.workspace_spec.is_empty()
                && !self.root.as_os_str().is_empty()
            {
                let root = self.root.clone();
                self.spawn(move || Msg::RootTreeLoaded {
                    tree: crate::editor::files::Node::root(&root),
                    root,
                });
            }
            if !self.workspace_spec.is_empty()
                && let Some(store) = self.store.clone()
            {
                let spec = self.workspace_spec.clone();
                let trust_root = (self.persist_trust_on_start && !self.root.as_os_str().is_empty())
                    .then(|| self.root.clone());
                self.spawn(move || {
                    let _ = store.record_recent(&spec);
                    if let Some(root) = trust_root {
                        Msg::Quiet(store.trust(&root))
                    } else {
                        Msg::Quiet(Ok(()))
                    }
                });
            }
            if !self.workspace_spec.is_empty() {
                super::start::spawn_trash_clean(self.trash_dir());
                crate::terminal::daemon::spawn_session_reconcile(
                    self.home.clone(),
                    self.store.clone(),
                    self.frames.is_some(),
                );
            }
            self.activate_startup_plugins();
        }
    }

    pub(crate) fn explorer_visible(&self) -> bool {
        self.show_sidebar
            && self.active_rail_plugin.is_none()
            && self.side_view == super::tabs::SideView::Files
    }

    #[expect(
        clippy::print_stderr,
        reason = "startup timings are printed only when TINYEDITOR_TIMING asks for them"
    )]
    pub(crate) fn note_explorer_loaded(&mut self) {
        if self.workspace_spec.is_empty() || !self.tree.is_loaded() {
            return;
        }
        if let Some(timing) = &mut self.timing
            && !std::mem::replace(&mut timing.first_explorer, true)
        {
            eprintln!(
                "tinyeditor: first explorer load after {} ms",
                timing.started.elapsed().as_millis()
            );
        }
    }

    #[expect(
        clippy::print_stderr,
        reason = "startup timings are printed only when TINYEDITOR_TIMING asks for them"
    )]
    pub(crate) fn note_workspace_ready_if_due(&mut self) {
        let ready_state = self.workspace_spec.is_empty()
            || (self.opening == 0 && (self.repo.is_none() || self.status_seen));
        if !ready_state {
            return;
        }
        if let Some(timing) = &mut self.timing
            && timing.first_presentation
            && !std::mem::replace(&mut timing.workspace_ready, true)
        {
            eprintln!(
                "tinyeditor: workspace ready after {} ms",
                timing.started.elapsed().as_millis()
            );
        }
    }

    #[expect(
        clippy::print_stderr,
        reason = "startup timings are printed only when TINYEDITOR_TIMING asks for them"
    )]
    fn finish_ui_pass_milestones(&mut self, ctx: &Context) {
        if let Some(timing) = &mut self.timing
            && !std::mem::replace(&mut timing.first_ui_pass, true)
        {
            eprintln!(
                "tinyeditor: first ui pass after {} ms",
                timing.started.elapsed().as_millis()
            );
            // Schedule a single follow-up frame so Frame 2 observes post-presentation completion.
            ctx.request_repaint();
        }
        self.note_explorer_loaded();
        self.note_workspace_ready_if_due();
    }

    /// Back from another program, the files may have changed; off to one, edits are saved
    /// (it may read them). Otherwise the disk is compared at most every [`DISK_CHECK_EVERY`].
    fn follow_focus(&mut self, ctx: &Context) {
        let focused = ctx.input(|input| input.focused);
        self.focused.store(focused, Ordering::Relaxed);
        let was_focused = std::mem::replace(&mut self.was_focused, focused);
        if focused && !was_focused {
            self.refresh_status();
            self.check_disk();
        } else if self.disk_checked.elapsed() >= DISK_CHECK_EVERY {
            self.check_disk();
        }
        if !focused && was_focused && self.autosave_on() {
            self.save_all();
        }
    }

    /// A web view covers what egui draws under it, so it steps aside for anything that
    /// opens over the editor area.
    fn place_web_views(&self) {
        let covered = self.overlay.is_some()
            || self.menu.is_some()
            || self.question_open()
            || self.notifications.covers_rect(self.web_rect);
        for (index, tab) in self.tabs.iter().enumerate() {
            if let Tab::Web(web) = tab {
                let shown = index == self.active_tab && !covered;
                web.place(self.web_rect.filter(|_| shown));
            }
        }
    }
}

/// How many frames were drawn and how long building each took, for `TINYEDITOR_TIMING`.
pub(super) struct FrameStats {
    pub(super) frames: u32,
    pub(super) total: Duration,
    pub(super) longest: Duration,
    pub(super) since: Instant,
}

impl FrameStats {
    pub(super) fn new() -> Self {
        Self {
            frames: 0,
            total: Duration::ZERO,
            longest: Duration::ZERO,
            since: Instant::now(),
        }
    }

    pub(super) fn record(&mut self, frame: Duration) {
        self.frames += 1;
        self.total += frame;
        self.longest = self.longest.max(frame);
    }

    /// Prints the numbers since the last print and starts over.
    #[expect(
        clippy::print_stderr,
        reason = "startup and frame timings are printed only when TINYEDITOR_TIMING asks for them"
    )]
    pub(super) fn print(&mut self) {
        if self.frames > 0 {
            eprintln!(
                "tinyeditor: {} frames in {} ms; building one took {:.2} ms on average, {:.2} ms at most",
                self.frames,
                self.since.elapsed().as_millis(),
                self.total.as_secs_f64() * 1000.0 / f64::from(self.frames),
                self.longest.as_secs_f64() * 1000.0,
            );
        }
        *self = Self::new();
    }
}
