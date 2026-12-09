//! Unified drag-and-drop engine for files, folders, workspace roots, tabs, split panes, and
//! terminal path insertion.

mod ghost;

use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{self, Context, DragAndDrop, Id, Rect, Response};

pub use ghost::paint_drag_ghost;

/// Minimum pointer travel in points from `press_origin` before an internal drag starts,
/// preventing single-clicks (`Open` / `Toggle`) and double-clicks (`Rename`) from misfiring.
pub const MIN_DRAG_DISTANCE: f32 = 6.0;
/// Hover dwell in seconds before a collapsed folder springs open during a drag.
pub const SPRING_EXPAND_SECS: f64 = 0.45;
/// Proximity band at the top and bottom of a scroll viewport that triggers auto-scroll.
const EDGE_SCROLL_PX: f32 = 34.0;

/// Payload carried inside [`egui::DragAndDrop`] during an internal drag.
#[derive(Debug, Clone)]
pub enum UiDrag {
    TreeItem {
        path: PathBuf,
        is_dir: bool,
        name: String,
    },
    WorkspaceRoot {
        path: PathBuf,
        name: String,
        index: usize,
    },
    EditorTab {
        index: usize,
        title: String,
        path: Option<PathBuf>,
    },
}

/// Active drag from either inside `tinyeditor` or the host OS file manager.
#[derive(Debug, Clone)]
pub enum DragSource {
    Internal(UiDrag),
    External(Vec<PathBuf>),
}

/// Live action feedback displayed on the floating drag ghost pill.
#[derive(Debug, Clone)]
pub struct DropBadge {
    pub text: String,
    pub valid: bool,
}

/// Spring-loaded hover progress on a collapsed directory row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpringPhase {
    Charging(f32),
    ExpandNow,
}

#[derive(Debug, Clone, Default)]
pub struct FrameZones {
    pub badge: Option<DropBadge>,
    pub files_rect: Option<Rect>,
    pub editor_rect: Option<Rect>,
    pub terminal_rect: Option<Rect>,
    pub consumed_os_drop: bool,
}

fn zones_id() -> Id {
    Id::unique("tiny-dnd-zones")
}

fn spring_id() -> Id {
    Id::unique("tiny-dnd-spring")
}

/// Resets per-frame drop zones and badge at the beginning of `panels(ui)`.
pub fn begin_frame(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(zones_id(), FrameZones::default()));
    if active_drag(ctx).is_none() {
        clear_spring(ctx);
    }
}

pub fn update_zones(ctx: &Context, f: impl FnOnce(&mut FrameZones)) {
    ctx.data_mut(|d| {
        let mut zones = d.get_temp::<FrameZones>(zones_id()).unwrap_or_default();
        f(&mut zones);
        d.insert_temp(zones_id(), zones);
    });
}

pub fn frame_zones(ctx: &Context) -> FrameZones {
    ctx.data(|d| d.get_temp::<FrameZones>(zones_id()).unwrap_or_default())
}

pub fn set_badge(ctx: &Context, text: impl Into<String>, valid: bool) {
    let badge = DropBadge {
        text: text.into(),
        valid,
    };
    update_zones(ctx, |z| z.badge = Some(badge));
}

/// Returns `true` when the platform copy modifier is held (`Option` on macOS, `Ctrl` elsewhere).
pub fn is_copy_modifier(ctx: &Context) -> bool {
    ctx.input(|i| {
        if cfg!(target_os = "macos") {
            i.modifiers.alt
        } else {
            i.modifiers.ctrl
        }
    })
}

/// Returns the active internal or OS external drag, if any.
pub fn active_drag(ctx: &Context) -> Option<DragSource> {
    if let Some(payload) = DragAndDrop::payload::<UiDrag>(ctx) {
        return Some(DragSource::Internal((*payload).clone()));
    }
    let hovered: Vec<PathBuf> = ctx.input(|i| {
        i.raw
            .hovered_files
            .iter()
            .filter_map(|f| f.path.clone())
            .collect()
    });
    (!hovered.is_empty()).then_some(DragSource::External(hovered))
}

/// Paths dropped from the OS file manager on this frame, if not yet claimed by a child zone.
pub fn pending_os_drops(ctx: &Context) -> Vec<PathBuf> {
    if frame_zones(ctx).consumed_os_drop {
        return Vec::new();
    }
    ctx.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_path_buf())
            .filter(|p| !p.as_os_str().is_empty())
            .collect()
    })
}

pub fn mark_os_drop_consumed(ctx: &Context) {
    update_zones(ctx, |z| z.consumed_os_drop = true);
}

/// Starts an internal [`UiDrag`] once pointer travel from `press_origin` reaches [`MIN_DRAG_DISTANCE`].
pub fn maybe_start_drag(ctx: &Context, response: &Response, build: impl FnOnce() -> UiDrag) {
    if !response.dragged() || DragAndDrop::has_any_payload(ctx) {
        return;
    }
    let far_enough = ctx.input(
        |i| match (i.pointer.press_origin(), i.pointer.interact_pos()) {
            (Some(origin), Some(now)) => origin.distance(now) >= MIN_DRAG_DISTANCE,
            _ => false,
        },
    );
    if far_enough {
        DragAndDrop::set_payload(ctx, build());
    }
}

pub fn clear_spring(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<(PathBuf, f64, bool)>(spring_id()));
}

/// Tracks hover dwell over a collapsed folder `dir` using `RawInput::time` so both real frames
/// and deterministic unit tests expand folders at [`SPRING_EXPAND_SECS`].
pub fn spring_hover_dir(ctx: &Context, dir: &Path) -> Option<SpringPhase> {
    let now = ctx.input(|i| i.time);
    let prev = ctx.data(|d| d.get_temp::<(PathBuf, f64, bool)>(spring_id()));
    match prev {
        Some((ref tracked, started, fired)) if tracked == dir => {
            if fired {
                return None;
            }
            let elapsed = (now - started).max(0.0);
            if elapsed >= SPRING_EXPAND_SECS {
                ctx.data_mut(|d| d.insert_temp(spring_id(), (dir.to_path_buf(), started, true)));
                Some(SpringPhase::ExpandNow)
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "progress ratio is clamped to 0.0..=1.0"
                )]
                let ratio = (elapsed / SPRING_EXPAND_SECS).clamp(0.0, 1.0) as f32;
                Some(SpringPhase::Charging(ratio))
            }
        }
        _ => {
            ctx.data_mut(|d| d.insert_temp(spring_id(), (dir.to_path_buf(), now, false)));
            ctx.request_repaint_after(Duration::from_millis(16));
            Some(SpringPhase::Charging(0.0))
        }
    }
}

/// Auto-scrolls a vertical `ScrollArea` up or down when dragging near its top or bottom edge.
/// Call inside the `ScrollArea`'s inner `Ui` closure.
pub fn edge_auto_scroll(ui: &egui::Ui) {
    let ctx = ui.ctx();
    if active_drag(ctx).is_none() {
        return;
    }
    let clip = ui.clip_rect();
    let Some(pos) = ctx.input(|i| i.pointer.latest_pos()) else {
        return;
    };
    if !clip.x_range().contains(pos.x) || pos.y < clip.top() - 8.0 || pos.y > clip.bottom() + 8.0 {
        return;
    }
    let velocity = if pos.y < clip.top() + EDGE_SCROLL_PX {
        let t = ((clip.top() + EDGE_SCROLL_PX - pos.y) / EDGE_SCROLL_PX).clamp(0.0, 1.0);
        -(120.0 + 420.0 * t * t)
    } else if pos.y > clip.bottom() - EDGE_SCROLL_PX {
        let t = ((pos.y - (clip.bottom() - EDGE_SCROLL_PX)) / EDGE_SCROLL_PX).clamp(0.0, 1.0);
        120.0 + 420.0 * t * t
    } else {
        return;
    };
    let dt = ctx.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.05);
    let step = velocity * dt;
    // In egui, a negative Y scroll delta scrolls content downward (increasing scroll offset).
    ui.scroll_with_delta_animation(
        egui::Vec2::new(0.0, -step),
        egui::style::ScrollAnimation::none(),
    );
    ctx.request_repaint();
}

/// Formats file/folder paths for safe insertion into a shell prompt.
pub fn shell_escape_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| shell_escape_one(&p.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn shell_escape_one(raw: &str) -> String {
    if !raw.is_empty()
        && raw.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/' | b':' | b'@')
        })
    {
        return raw.to_owned();
    }
    if cfg!(windows) {
        format!("\"{}\"", raw.replace('"', "\\\""))
    } else {
        format!("'{}'", raw.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_escape_quotes_spaces_and_apostrophes() {
        let plain = vec![PathBuf::from("/tmp/hello_world-1.rs")];
        assert_eq!(shell_escape_paths(&plain), "/tmp/hello_world-1.rs");

        let spaced = vec![
            PathBuf::from("/tmp/my folder/a.rs"),
            PathBuf::from("/tmp/it's.txt"),
        ];
        if !cfg!(windows) {
            assert_eq!(
                shell_escape_paths(&spaced),
                "'/tmp/my folder/a.rs' '/tmp/it'\\''s.txt'"
            );
        }
    }

    #[test]
    fn tab_and_workspace_root_reordering_preserve_active_split_and_roots() {
        let mut ui = crate::app::ui_state::UiState {
            split_tab: Some(2),
            preview_tab: Some(1),
            tab_mru: vec![0, 1, 2, 3],
            ..Default::default()
        };
        let mut active = 0usize;
        ui.on_tab_reordered(&mut active, 0, 2);
        assert_eq!(active, 2);
        assert_eq!(ui.preview_tab, Some(0));
        assert_eq!(ui.split_tab, Some(1));
        assert_eq!(ui.tab_mru, vec![2, 0, 1, 3]);

        let spec = tiny_core::config::WorkspaceSpec::MultiRoot {
            file: None,
            folders: vec![
                tiny_core::config::WorkspaceFolderSpec {
                    path: PathBuf::from("/a"),
                    name: Some("a".into()),
                },
                tiny_core::config::WorkspaceFolderSpec {
                    path: PathBuf::from("/b"),
                    name: Some("b".into()),
                },
                tiny_core::config::WorkspaceFolderSpec {
                    path: PathBuf::from("/c"),
                    name: Some("c".into()),
                },
            ],
            name: None,
        };
        let reordered = spec.with_reordered_folder(2, 0);
        let names: Vec<_> = reordered
            .roots()
            .into_iter()
            .map(|f| f.display_name())
            .collect();
        assert_eq!(names, ["c", "a", "b"]);
    }
}
