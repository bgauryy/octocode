//! The draft's field: its box, its padding and the text edit inside it.
use eframe::egui::{self, Stroke, TextEdit, Ui};
use tiny_ui::{design, theme};

use super::{INNER_Y, LINE, height, keys};
use crate::shell::smoke::publish_button;

pub(super) fn draft_input(
    ui: &mut Ui,
    draft: &mut String,
    input_id: egui::Id,
    focus: bool,
    chat: egui::Id,
) -> egui::Response {
    let hint = if ui.available_width() < 4.0 * design::TAB_MIN {
        "Message…"
    } else {
        "Message · / commands · @ files"
    };
    let empty = draft.is_empty();
    let edit = TextEdit::multiline(draft)
        .id(input_id)
        .margin(egui::Margin::ZERO)
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        .frame(egui::Frame::NONE)
        .return_key(keys::NEW_LINE)
        .hint_text(hint);
    let input_height = (ui.available_height() - design::BUTTON - design::UNIT).max(0.0);
    let input = tiny_ui::scroll::vertical()
        .id_salt(input_id.with("draft-scroll"))
        .min_scrolled_height(0.0)
        .scroll_bar_visibility(if empty {
            egui::scroll_area::ScrollBarVisibility::AlwaysHidden
        } else {
            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
        })
        .max_height(input_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // A steady caret keeps a focused, completed chat asleep until the next input.
            ui.visuals_mut().text_cursor.blink = false;
            ui.add(edit)
        })
        .inner;
    ui.ctx().accesskit_node_builder(input.id, |node| {
        node.set_label("Message the agent");
    });
    clipboard_menu(&input);
    let measured = input.rect.height();
    let changed = ui.data_mut(|d| {
        let key = chat.with("draft-height");
        if d.get_temp::<f32>(key) == Some(measured) {
            return false;
        }
        d.insert_temp(key, measured);
        true
    });
    if changed && !draft.is_empty() {
        ui.ctx().request_repaint();
    }
    publish_button(ui.ctx(), "acp-input", input.rect.intersect(ui.clip_rect()));
    if focus {
        input.request_focus();
    }
    input
}

/// The draft's box: a neutral hairline at rest and the accent ring only while it has the
/// focus. In a light theme its fill steps a little further from the panel.
pub(super) fn field_frame(
    ui: &Ui,
    colors: &theme::Theme,
    focused: bool,
    chat: egui::Id,
) -> egui::Frame {
    let stroke = if focused {
        Stroke::new(1.5 * LINE, colors.accent)
    } else {
        design::line(ui)
    };
    design::card(ui)
        .fill(colors.background)
        .stroke(stroke)
        .inner_margin(composer_margin(ui, chat))
}

fn composer_margin(ui: &Ui, chat: egui::Id) -> egui::Margin {
    let inset = if ui.available_width() < 2.0 * design::TAB_MIN {
        design::PAD / 2
    } else if ui.available_width() < design::TAB_MAX {
        design::PAD
    } else {
        design::PAD + design::PAD / 2
    };
    // The same room above and below the draft in every state; only a footer too short
    // for even one line (a squeezed dock) gives it up.
    let margin_y = if ui.available_height() + 1.0 < height(ui, false, chat) {
        0
    } else {
        INNER_Y
    };
    egui::Margin::symmetric(inset, margin_y)
}

/// Cut, Copy, Paste and Select All on a right click, through the same path as the Edit menu.
pub(in crate::agent) fn clipboard_menu(input: &egui::Response) {
    use crate::app::{Clip, text_field_clipboard};
    input.context_menu(|ui| {
        for (label, clip) in [
            ("Cut", Clip::Cut),
            ("Copy", Clip::Copy),
            ("Paste", Clip::Paste),
            ("Select All", Clip::SelectAll),
        ] {
            let entry = ui.button(label);
            publish_button(ui.ctx(), &format!("clip:{label}"), entry.rect);
            if entry.clicked() {
                text_field_clipboard(ui.ctx(), input.id, clip);
                ui.close();
            }
        }
    });
}
