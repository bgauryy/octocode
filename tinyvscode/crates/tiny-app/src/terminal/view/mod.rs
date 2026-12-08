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

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use alacritty_terminal::vte::ansi::Rgb;
use eframe::egui::{
    self, Color32, ColorImage, Modifiers, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};

use crate::look::fonts::ColorEmojiFont;
use crate::terminal::session::{GridSize, Palette, SearchMatch, Snapshot};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SnapshotKey {
    pub(super) epochs: (u64, u64, u64),
    pub(super) size: GridSize,
    pub(super) palette: Palette,
}

const LEFT_GUTTER: f32 = 14.0;
const RIGHT_GUTTER: f32 = 10.0;

/// The OS color-emoji font, opened once.
static SYSTEM_EMOJI: OnceLock<Option<ColorEmojiFont>> = OnceLock::new();

/// Per-terminal view state.
#[derive(Default)]
pub struct TermView {
    /// Scroll distance not yet turned into whole lines.
    scroll_rest: f32,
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

fn color(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.r, rgb.g, rgb.b)
}

fn is_mac_cmd(modifiers: Modifiers) -> bool {
    modifiers.mac_cmd || (cfg!(target_os = "macos") && modifiers.command && !modifiers.ctrl)
}

impl TermView {
    pub fn take_clicked_link(&mut self) -> Option<String> {
        self.clicked_link.take()
    }

    /// Opens the floating in-terminal Find bar and moves keyboard focus into its query box.
    pub fn open_find(&mut self) {
        self.find_open = true;
        self.find_focus_input = true;
    }

    fn emoji_texture(&mut self, ctx: &egui::Context, ch: char) -> Option<TextureHandle> {
        if let Some(cached) = self.emoji_textures.get(&ch) {
            return cached.clone();
        }
        let handle = SYSTEM_EMOJI
            .get_or_init(ColorEmojiFont::open_system)
            .as_ref()
            .and_then(|font| font.rasterize_char(ch))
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
