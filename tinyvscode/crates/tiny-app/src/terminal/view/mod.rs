//! Draws a [`Terminal`](crate::terminal::session::Terminal) and feeds it keyboard, IME, mouse and clipboard input.
//!
//! Modules: `show` (one frame: layout, focus, Find matches), `paint` and `chrome` (what is
//! drawn),
//! `find_bar` (the floating Find bar), `keyboard` and `mouse` (input), `keys` (the bytes a key
//! or mouse event sends).

#![forbid(unsafe_code)]

mod chrome;
mod find_bar;
mod keyboard;
mod keys;
mod mouse;
mod paint;
mod show;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::terminal::session::Rgb;
use eframe::egui::{
    self, Color32, ColorImage, Modifiers, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};

use crate::terminal::session::{GridSize, SearchMatch, Snapshot, Terminal};
use tiny_ui::fonts::ColorEmojiFont;
use tiny_ui::theme::Palette;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SnapshotKey {
    pub(super) epochs: (u64, u64, u64),
    pub(super) size: GridSize,
    pub(super) palette: Palette,
}

const LEFT_GUTTER: f32 = 14.0;
const RIGHT_GUTTER: f32 = 10.0;
const MAX_RUN_GALLEYS: usize = 512;

type RunGalleyKey = (u64, u32, Color32, bool);

/// The OS color-emoji font, opened once.
static SYSTEM_EMOJI: OnceLock<Option<ColorEmojiFont>> = OnceLock::new();

/// Per-terminal view state.
#[derive(Default)]
pub struct TermView {
    /// Sub-line scrollback remainder in `[0.0, 1.0)` lines (`0.0` at exact row boundaries).
    scroll_rest: f32,
    /// Fractional wheel distance for mouse-tracking / alternate-screen arrow reporting.
    mouse_wheel_rest: f32,
    /// The cell the pointer was last reported at, to a program that tracks the mouse.
    reported_cell: Option<(u16, u16)>,
    /// Active IME composition preedit text (CJK, dead keys, system emoji picker).
    ime_preedit: String,
    /// Previous frame's focus state, used to emit `CSI I` / `CSI O` when `?1004` is enabled.
    had_focus: bool,
    /// Hyperlink clicked via `Cmd+Click` / `Ctrl+Click` during the frame, for `App` to open.
    clicked_link: Option<String>,
    /// Bounded cache of rasterized color-emoji GPU textures (`<= 256` glyphs).
    emoji_textures: HashMap<char, Option<TextureHandle>>,
    /// Uploaded inline terminal image GPU textures keyed by `image_id`, tagged with
    /// `Arc::as_ptr(&decoded.rgba).addr()` so recycled IDs upload fresh textures.
    textures: HashMap<u32, (usize, TextureHandle)>,
    /// Bounded cache of shaped terminal text runs (`<= 512` entries) avoiding per-frame `String` clones.
    run_galleys: HashMap<RunGalleyKey, Arc<egui::Galley>>,
    run_atlas_fill: f32,
    /// Epoch-cached screen snapshot reused across idle hover/cursor/panel frames.
    cached_snapshot: Option<(SnapshotKey, Arc<Snapshot>)>,
    /// Floating in-terminal Find bar (`Cmd+F` / menu `Find…`).
    find_open: bool,
    find_focus_input: bool,
    find_query: String,
    find_last_query: String,
    find_cached_epoch: Option<u64>,
    find_last_scan: Option<std::time::Instant>,
    find_hits: Arc<[SearchMatch]>,
    find_active: usize,
}

#[expect(
    clippy::disallowed_methods,
    reason = "24-bit SGR RGB cell color from terminal emulator"
)]
fn color(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.r, rgb.g, rgb.b)
}

fn is_mac_cmd(modifiers: Modifiers) -> bool {
    modifiers.mac_cmd || (cfg!(target_os = "macos") && modifiers.command && !modifiers.ctrl)
}

impl TermView {
    /// Active downward pixel shift for sub-line scrollback painting (`[0.0, cell_height)`).
    pub(super) fn sub_line_offset_px(&self, snapshot: &Snapshot, cell_height: f32) -> f32 {
        if snapshot.top_overhang_row.is_none() || self.scroll_rest <= 0.0 || cell_height <= 0.0 {
            return 0.0;
        }
        self.scroll_rest.min(1.0 - f32::EPSILON) * cell_height
    }

    pub fn take_clicked_link(&mut self) -> Option<String> {
        self.clicked_link.take()
    }

    /// Opens the floating in-terminal Find bar and moves keyboard focus into its query box.
    pub fn open_find(&mut self) {
        self.find_open = true;
        self.find_focus_input = true;
    }

    /// Releases the cached viewport snapshot, shaped run cache, and inline image GPU textures
    /// while this terminal's workspace is parked.
    pub fn park(&mut self) {
        self.cached_snapshot = None;
        self.run_galleys.clear();
        self.run_galleys.shrink_to_fit();
        self.textures.clear();
        self.textures.shrink_to_fit();
    }

    /// Drops cached GPU textures for inline images that were deleted or evicted from `terminal`.
    pub(super) fn prune_stale_textures(&mut self, terminal: &Terminal) {
        if !self.textures.is_empty() {
            terminal.retain_live_image_ids(&mut self.textures);
        }
    }

    /// Resolves or lazily uploads the GPU texture for inline terminal image `image_id`.
    pub(super) fn terminal_image_texture(
        &mut self,
        ctx: &egui::Context,
        terminal: &Terminal,
        image_id: u32,
    ) -> Option<TextureHandle> {
        let decoded = terminal.image_decoded(image_id)?;
        let ptr = Arc::as_ptr(&decoded.rgba).addr();
        if let Some((cached_ptr, handle)) = self.textures.get(&image_id)
            && *cached_ptr == ptr
        {
            return Some(handle.clone());
        }
        let color_image = ColorImage::from_rgba_unmultiplied(
            [decoded.width as usize, decoded.height as usize],
            decoded.rgba.as_slice(),
        );
        let handle = ctx.load_texture(
            format!("term-img-{image_id}"),
            color_image,
            TextureOptions::LINEAR,
        );
        self.textures.insert(image_id, (ptr, handle.clone()));
        Some(handle)
    }

    pub(super) fn sync_atlas_generation(&mut self, ctx: &egui::Context) {
        #[expect(
            clippy::redundant_closure_for_method_calls,
            reason = "FontsView method requires closure lifetime"
        )]
        let fill = ctx.fonts(|f| f.font_atlas_fill_ratio());
        if fill < self.run_atlas_fill {
            self.run_galleys.clear();
        }
        self.run_atlas_fill = fill;
    }

    pub(crate) fn cached_run_galley(
        &mut self,
        ui: &egui::Ui,
        text: &str,
        font: &egui::FontId,
        fg: Color32,
    ) -> Arc<egui::Galley> {
        let key: RunGalleyKey = (egui::epaint::util::hash(text), font.size.to_bits(), fg);
        if let Some(existing) = self.run_galleys.get(&key)
            && existing.text() == text
        {
            return Arc::clone(existing);
        }
        let shaped = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font.clone(), fg));
        if self.run_galleys.len() >= MAX_RUN_GALLEYS {
            self.run_galleys.clear();
        }
        self.run_galleys.insert(key, Arc::clone(&shaped));
        shaped
    }

    #[cfg(test)]
    pub(super) fn cached_run_count(&self) -> usize {
        self.run_galleys.len()
    }

    fn emoji_texture(&mut self, ctx: &egui::Context, ch: char) -> Option<TextureHandle> {
        if let Some(cached) = self.emoji_textures.get(&ch) {
            return cached.clone();
        }
        let handle = SYSTEM_EMOJI
            .get_or_init(ColorEmojiFont::open_system)
            .as_ref()
            .and_then(|font| font.glyph_png(ch))
            .and_then(|png| crate::terminal::image::decode_png_or_pnm(&png))
            .map(|decoded| {
                let img = ColorImage::from_rgba_unmultiplied(
                    [decoded.width as usize, decoded.height as usize],
                    decoded.rgba.as_slice(),
                );
                ctx.load_texture(
                    format!("emoji-{:x}", u32::from(ch)),
                    img,
                    TextureOptions::LINEAR,
                )
            });
        if self.emoji_textures.len() >= 256 {
            self.emoji_textures.clear();
        }
        self.emoji_textures.insert(ch, handle.clone());
        handle
    }
}

fn find_bar_rect(outer: Rect) -> Rect {
    let width = 286.0f32.min((outer.width() - 16.0).max(140.0));
    let height = 28.0;
    let right = (outer.right() - 10.0).max(outer.left() + width);
    Rect::from_min_size(
        Pos2::new(right - width, outer.top() + 5.0),
        Vec2::new(width, height),
    )
}

fn jump_bottom_rect(outer: Rect) -> Rect {
    let size = Vec2::new(96.0, 22.0);
    let right = (outer.right() - 12.0).max(outer.left() + size.x);
    let bottom = (outer.bottom() - 8.0).max(outer.top() + size.y);
    Rect::from_min_size(Pos2::new(right - size.x, bottom - size.y), size)
}

// Float and integer conversions of pixel geometry. A float-to-int `as` saturates at the
// target's bounds and maps NaN to 0, which is what a cell count from a pane size needs.

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "saturating float-to-int is the intent: cell counts from pixel sizes"
)]
fn sat_u16(value: f32) -> u16 {
    value as u16
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "saturating float-to-int is the intent: whole wheel steps"
)]
fn sat_usize(value: f32) -> usize {
    value as usize
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "saturating float-to-int is the intent: whole scrolled lines"
)]
fn sat_i32(value: f32) -> i32 {
    value as i32
}

#[expect(
    clippy::cast_precision_loss,
    reason = "screen rows are far below f32's 2^24 exact integers"
)]
fn rows_f32(rows: i32) -> f32 {
    rows as f32
}
