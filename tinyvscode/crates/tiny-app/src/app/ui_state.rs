//! Per-window runtime UI state for instant non-blocking settings mirrors, motion springs,
//! 2-pane editor splits, preview/MRU tabs, soft wrap, and keyboard list navigation.

/// Three-state mirror of a `Store` choice (`Unloaded` reads once from `Store`; `Inherited` and
/// `Picked(T)` reflect live UI choices immediately while `Store::set_choice` runs off-thread).
#[derive(Debug, Clone, Default)]
pub(crate) enum PickedChoice<T> {
    #[default]
    Unloaded,
    Inherited,
    Picked(T),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum RightPanelFocus {
    #[default]
    Plugin,
    Agent,
}

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent window interaction flags, not states of one workflow"
)]
pub(crate) struct UiState {
    pub(crate) replacement: Option<super::dispatch::replace::Run>,
    pub(crate) exit_question: bool,
    pub(crate) restore_split: Option<tiny_core::config::SessionTab>,
    pub(crate) exit_checkpoint: Option<super::session::ExitCheckpoint>,
    pub(crate) workspace_close: Option<String>,
    pub(crate) workspace_closing: Option<super::workspace::CloseJob>,
    pub(crate) debugger: super::debugger::Debugger,
    pub(crate) excerpts: Option<super::excerpts::Excerpts>,
    pub(crate) picked_code_size: PickedChoice<f32>,
    pub(crate) picked_theme: PickedChoice<String>,
    pub(crate) sidebar_spring: tiny_ui::design::Spring,
    pub(crate) terminal_spring: tiny_ui::design::Spring,
    pub(crate) right_panel_width: f32,
    pub(crate) preferred_right_panel_width: Option<f32>,
    pub(crate) preferred_plugin_panel_height: Option<f32>,
    pub(crate) right_panel_focus: RightPanelFocus,
    pub(crate) split_tab: Option<usize>,
    pub(crate) split_ratio: f32,
    pub(crate) focused_pane: u8,
    pub(crate) preview_tab: Option<usize>,
    pub(crate) pending_split_path: Option<std::path::PathBuf>,
    pub(crate) tab_mru: Vec<usize>,
    pub(crate) word_wrap: bool,
    pub(crate) scm_cursor: usize,
    /// The keyboard moved the Source Control cursor (`Some(true)` on the frame it moved), so
    /// its row is outlined; a click hides it again.
    pub(crate) scm_keyboard: Option<bool>,
    pub(crate) problems_cursor: usize,
    pub(crate) focus_problems: bool,
    pub(crate) activity_cursor: usize,
    pub(crate) blame: super::blame::BlameState,
    /// A worker is looking at the open files on disk.
    pub(crate) disk_looking: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            excerpts: None,
            replacement: None,
            exit_question: false,
            restore_split: None,
            exit_checkpoint: None,
            workspace_close: None,
            workspace_closing: None,
            debugger: super::debugger::Debugger::default(),
            picked_code_size: PickedChoice::Unloaded,
            picked_theme: PickedChoice::Unloaded,
            sidebar_spring: tiny_ui::design::Spring::default(),
            terminal_spring: tiny_ui::design::Spring::default(),
            right_panel_width: 0.0,
            preferred_right_panel_width: None,
            preferred_plugin_panel_height: None,
            right_panel_focus: RightPanelFocus::Plugin,
            split_tab: None,
            split_ratio: 0.5,
            focused_pane: 0,
            preview_tab: None,
            pending_split_path: None,
            tab_mru: Vec::new(),
            word_wrap: false,
            scm_cursor: 0,
            scm_keyboard: None,
            problems_cursor: 0,
            focus_problems: false,
            activity_cursor: 0,
            blame: super::blame::BlameState::default(),
            disk_looking: false,
        }
    }
}

impl UiState {
    pub(crate) fn record_active(&mut self, index: usize, tab_len: usize) {
        self.tab_mru.retain(|&i| i < tab_len && i != index);
        self.tab_mru.push(index);
    }

    pub(crate) fn pin_if_preview(&mut self, index: usize) {
        if self.preview_tab == Some(index) {
            self.preview_tab = None;
        }
    }

    pub(crate) fn on_tab_closed(&mut self, removed: usize) -> Option<usize> {
        let remap = |slot: &mut Option<usize>| {
            if let Some(cur) = *slot {
                if cur == removed {
                    *slot = None;
                } else if cur > removed {
                    *slot = Some(cur - 1);
                }
            }
        };
        remap(&mut self.split_tab);
        remap(&mut self.preview_tab);
        if self.split_tab.is_none() {
            self.focused_pane = 0;
        }
        self.tab_mru.retain(|&i| i != removed);
        for item in &mut self.tab_mru {
            if *item > removed {
                *item -= 1;
            }
        }
        self.tab_mru.last().copied()
    }

    pub(crate) fn remap_index_after_move(idx: usize, from: usize, to: usize) -> usize {
        if idx == from {
            to
        } else if from < to && idx > from && idx <= to {
            idx - 1
        } else if to < from && idx >= to && idx < from {
            idx + 1
        } else {
            idx
        }
    }

    pub(crate) fn on_tab_reordered(&mut self, active_tab: &mut usize, from: usize, to: usize) {
        *active_tab = Self::remap_index_after_move(*active_tab, from, to);
        if let Some(s) = &mut self.split_tab {
            *s = Self::remap_index_after_move(*s, from, to);
        }
        if let Some(p) = &mut self.preview_tab {
            *p = Self::remap_index_after_move(*p, from, to);
        }
        for mru in &mut self.tab_mru {
            *mru = Self::remap_index_after_move(*mru, from, to);
        }
    }
}
