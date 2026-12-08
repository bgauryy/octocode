//! Floating Drag Ghost Pill rendered on `Order::Tooltip`: shows clean item icon + basename
//! (`folder/` or `file.ext`), `+N` multi-item count chip, and live drop action badge.

use eframe::egui::{
    Align2, Color32, Context, CornerRadius, FontId, Id, LayerId, Order, Pos2, Rect, Stroke,
    StrokeKind, Vec2,
};

use super::{DragSource, UiDrag, active_drag, frame_zones};
use crate::editor::highlight::CodeColors;
use crate::look::design;
use crate::look::icons;
use crate::look::theme::{Theme, mix};

/// Paints the floating Drag Ghost Pill clamped inside the window bounds.
pub fn paint_drag_ghost(ctx: &Context, theme: &Theme, code_colors: &CodeColors) {
    let Some(drag) = active_drag(ctx) else {
        return;
    };
    let Some(cursor_pos) = ctx.input(|i| i.pointer.latest_pos()) else {
        return;
    };
    let (icon, icon_color, label, extra_count) = ghost_subject(&drag, theme, code_colors);
    let badge = frame_zones(ctx).badge;

    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("tiny-dnd-ghost")));
    let name_font = FontId::proportional(design::TEXT);
    let small_font = FontId::proportional(design::SMALL);
    let icon_font = FontId::proportional(design::ICON);

    let name_galley = painter.layout_no_wrap(label, name_font, theme.text);
    let extra_galley = (extra_count > 0).then(|| {
        painter.layout_no_wrap(
            format!("+{extra_count}"),
            small_font.clone(),
            theme.on_accent(),
        )
    });
    let badge_galley = badge.as_ref().map(|b| {
        let c = if b.valid {
            theme.accent
        } else {
            theme.weak_text
        };
        painter.layout_no_wrap(b.text.clone(), small_font, c)
    });

    let pad_x = 2.5 * design::UNIT;
    let icon_col = design::ICON + 1.5 * design::UNIT;
    let extra_w = extra_galley
        .as_ref()
        .map_or(0.0, |g| g.size().x + 3.0 * design::UNIT);
    let badge_w = badge_galley
        .as_ref()
        .map_or(0.0, |g| g.size().x + 2.5 * design::UNIT);
    let pill_w = (pad_x * 2.0 + icon_col + name_galley.size().x + extra_w + badge_w).min(420.0);
    let pill_h = design::ROW + 1.5 * design::UNIT;

    let screen = ctx.content_rect().shrink(6.0);
    let x =
        (cursor_pos.x + 14.0).clamp(screen.left(), (screen.right() - pill_w).max(screen.left()));
    let y = (cursor_pos.y + 12.0).clamp(screen.top(), (screen.bottom() - pill_h).max(screen.top()));
    let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(pill_w, pill_h));

    let border_color = match &badge {
        Some(b) if !b.valid => mix(theme.panel, theme.weak_text, 0.5),
        _ => theme.accent,
    };
    painter.rect(
        rect.translate(Vec2::new(0.0, 2.0)),
        CornerRadius::same(design::RADIUS),
        Color32::from_black_alpha(70),
        Stroke::NONE,
        StrokeKind::Outside,
    );
    painter.rect(
        rect,
        CornerRadius::same(design::RADIUS),
        mix(theme.panel, theme.background, 0.25),
        Stroke::new(1.0, border_color),
        StrokeKind::Inside,
    );

    let cy = rect.center().y;
    let mut cursor_x = rect.left() + pad_x;
    painter.text(
        Pos2::new(cursor_x + design::ICON * 0.5, cy),
        Align2::CENTER_CENTER,
        icon,
        icon_font,
        icon_color,
    );
    cursor_x += icon_col;
    painter.galley(
        Pos2::new(cursor_x, cy - name_galley.size().y * 0.5),
        name_galley.clone(),
        theme.text,
    );
    cursor_x += name_galley.size().x;

    if let Some(extra) = extra_galley {
        cursor_x += 1.5 * design::UNIT;
        let chip_w = extra.size().x + 2.0 * design::UNIT;
        let chip = Rect::from_center_size(
            Pos2::new(cursor_x + chip_w * 0.5, cy),
            Vec2::new(chip_w, design::PILL_HEIGHT),
        );
        painter.rect_filled(chip, CornerRadius::same(design::PILL), theme.accent);
        painter.galley(chip.center() - extra.size() * 0.5, extra, theme.on_accent());
        cursor_x += chip_w;
    }

    if let Some(bg) = badge_galley {
        let bx = (rect.right() - pad_x - bg.size().x).max(cursor_x + 2.0 * design::UNIT);
        painter.galley(Pos2::new(bx, cy - bg.size().y * 0.5), bg, theme.accent);
    }
}

fn ghost_subject(
    drag: &DragSource,
    theme: &Theme,
    colors: &CodeColors,
) -> (&'static str, Color32, String, usize) {
    match drag {
        DragSource::Internal(UiDrag::TreeItem {
            path, is_dir, name, ..
        }) => {
            if *is_dir {
                (icons::FOLDER_OPEN, theme.accent, format!("{name}/"), 0)
            } else {
                let (glyph, tint) = crate::look::file_icons::file_icon(path);
                let c = tint.ansi().map_or(theme.weak_text, |a| colors.ansi[a - 1]);
                (glyph, c, name.clone(), 0)
            }
        }
        DragSource::Internal(UiDrag::WorkspaceRoot { name, .. }) => {
            (icons::WORKSPACE, theme.accent, format!("{name}/"), 0)
        }
        DragSource::Internal(UiDrag::EditorTab { title, path, .. }) => {
            let (glyph, c) = path.as_deref().map_or((icons::FILES, theme.accent), |p| {
                let (g, t) = crate::look::file_icons::file_icon(p);
                (g, t.ansi().map_or(theme.weak_text, |a| colors.ansi[a - 1]))
            });
            (glyph, c, title.clone(), 0)
        }
        DragSource::External(paths) => {
            let first = &paths[0];
            let base = first.file_name().map_or_else(
                || first.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            let (glyph, c, label) = if first.is_dir() {
                (icons::FOLDER_OPEN, theme.accent, format!("{base}/"))
            } else if tiny_config::is_workspace_file(first) {
                (icons::WORKSPACE, theme.accent, base)
            } else {
                let (g, t) = crate::look::file_icons::file_icon(first);
                (
                    g,
                    t.ansi().map_or(theme.weak_text, |a| colors.ansi[a - 1]),
                    base,
                )
            };
            (glyph, c, label, paths.len().saturating_sub(1))
        }
    }
}
