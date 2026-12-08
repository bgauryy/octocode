//! Per-frame editor feature toggles published from `Config` to `egui::Context`.

use eframe::egui::{Context, Id, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "five independent user settings from config.toml mirrored for editor rendering"
)]
pub struct EditorPrefs {
    pub bracket_colorization: bool,
    pub bracket_guides: bool,
    pub linked_editing: bool,
    pub sticky_scroll: bool,
    pub error_lens: bool,
    pub word_wrap: bool,
    pub error_lens_max_problems: usize,
}

impl Default for EditorPrefs {
    fn default() -> Self {
        Self {
            bracket_colorization: true,
            bracket_guides: true,
            linked_editing: true,
            sticky_scroll: true,
            error_lens: true,
            word_wrap: false,
            error_lens_max_problems: 25,
        }
    }
}

impl EditorPrefs {
    pub fn from_config(cfg: &tiny_config::Config) -> Self {
        Self {
            bracket_colorization: cfg.bracket_colorization,
            bracket_guides: cfg.bracket_guides,
            linked_editing: cfg.linked_editing,
            sticky_scroll: cfg.sticky_scroll,
            error_lens: cfg.error_lens,
            word_wrap: false,
            error_lens_max_problems: cfg.error_lens_max_problems,
        }
    }

    pub fn publish(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(Id::unique("editor-prefs"), self));
    }

    pub fn current(ui: &Ui) -> Self {
        ui.data(|data| data.get_temp(Id::unique("editor-prefs")))
            .unwrap_or_default()
    }
}
