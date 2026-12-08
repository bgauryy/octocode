//! Structured [`ViewNode`] widget renderer for `manifest_version = 1` plugin panels.

use eframe::egui::{self, Color32, CornerRadius, Frame, Key, Margin, RichText, Stroke, Ui};
use serde_json::json;
use tiny_plugin::{BadgeTone, RowAction, ViewItem, ViewNode};

use super::{heading, note};
use crate::app::Action;
use crate::look::design;
use crate::look::theme::mix;
use crate::shell::menu;

fn paint_row(
    ui: &Ui,
    rect: egui::Rect,
    label: &str,
    detail: &str,
    (text, weak): (Color32, Color32),
) {
    let job = design::row_text(ui, &[(label, text), (detail, weak)]);
    // On the line the headings, texts and controls of the view start at.
    let left = rect.left() + f32::from(design::PAD);
    let galley = design::one_line(ui, job, rect.right() - left);
    design::paint_left(ui, rect, left, galley);
}

/// Renders legacy `ViewItem` rows (`api = 2..4`).
pub(super) fn render_legacy_items(
    ui: &mut Ui,
    items: &[ViewItem],
    (plugin_idx, view_idx): (usize, usize),
    colors: (Color32, Color32),
    run_cmd: &dyn Fn(&str) -> Action,
    actions: &mut Vec<Action>,
) {
    for (row_idx, item) in items.iter().enumerate() {
        match item {
            ViewItem::Text(line) => {
                design::padded(ui, |ui| {
                    ui.add(egui::Label::new(line.as_str()).wrap());
                });
            }
            ViewItem::Row {
                label,
                detail,
                action,
            } => {
                draw_action_row(
                    ui,
                    (plugin_idx, view_idx, row_idx),
                    label,
                    detail,
                    None,
                    action.as_ref(),
                    colors,
                    run_cmd,
                    actions,
                );
            }
        }
    }
}

pub(super) struct ViewCtx<'a> {
    pub plugin_id: &'a str,
    pub view_id: &'a str,
    pub plugin_idx: usize,
    pub view_idx: usize,
}

/// Renders structured `ViewNode` controls (`manifest_version = 1`).
#[expect(
    clippy::too_many_lines,
    reason = "single exhaustive match over the 9 declarative ViewNode widget kinds"
)]
pub(super) fn render_view_nodes(
    ui: &mut Ui,
    vctx: &ViewCtx<'_>,
    nodes: &[ViewNode],
    theme: &crate::look::theme::Theme,
    run_cmd: &dyn Fn(&str) -> Action,
    actions: &mut Vec<Action>,
) {
    let ViewCtx {
        plugin_id,
        view_id,
        plugin_idx,
        view_idx,
    } = *vctx;
    let colors = (theme.text, theme.weak_text);
    // The room between two parts is set here, by what they are, not by the layout.
    ui.spacing_mut().item_spacing.y = 0.0;
    for (node_idx, node) in nodes.iter().enumerate() {
        ui.add_space(gap(node_idx.checked_sub(1).map(|at| &nodes[at]), node));
        match node {
            ViewNode::Heading { text } => {
                design::padded(ui, |ui| heading(ui, text));
            }
            ViewNode::Markdown { text } => {
                if text.trim().is_empty() {
                    ui.add_space(design::UNIT * 0.5);
                } else {
                    design::padded(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(text.as_str())
                                    .color(theme.text)
                                    .line_height(Some(TEXT_LINE)),
                            )
                            .wrap(),
                        );
                    });
                }
            }
            ViewNode::Badge { label, tone } => {
                design::padded(ui, |ui| draw_badge_pill(ui, label, *tone, theme));
            }
            ViewNode::Code { text, .. } => {
                design::padded(ui, |ui| {
                    Frame::NONE
                        .fill(mix(theme.panel, theme.text, 0.08))
                        .stroke(Stroke::new(1.0, design::line_color(ui)))
                        .corner_radius(CornerRadius::same(design::RADIUS))
                        .inner_margin(Margin::same(design::PAD))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text.as_str())
                                        .size(design::SMALL)
                                        .monospace()
                                        .color(theme.text),
                                )
                                .wrap()
                                .selectable(true),
                            );
                        });
                });
            }
            ViewNode::Row {
                label,
                detail,
                badge,
                action,
            } => {
                let mapped = action
                    .clone()
                    .map(tiny_plugin::NodeRowAction::into_row_action);
                draw_action_row(
                    ui,
                    (plugin_idx, view_idx, node_idx),
                    label,
                    detail,
                    badge.as_deref(),
                    mapped.as_ref(),
                    colors,
                    run_cmd,
                    actions,
                );
            }
            ViewNode::Button { id, label, primary } => {
                design::padded(ui, |ui| {
                    let resp = if *primary {
                        design::primary_button(ui, label, theme.on_accent(), 0.0)
                    } else {
                        design::button(ui, label)
                    };
                    if resp.clicked() {
                        actions.push(Action::PluginUiEvent {
                            plugin_id: plugin_id.to_owned(),
                            event: "ui:view-action".to_owned(),
                            payload: json!({ "view": view_id, "id": id, "kind": "button" }),
                        });
                    }
                });
            }
            ViewNode::Toggle { id, label, value } => {
                design::padded(ui, |ui| {
                    let mut checked = *value;
                    if ui.checkbox(&mut checked, label.as_str()).changed() {
                        actions.push(Action::PluginUiEvent {
                            plugin_id: plugin_id.to_owned(),
                            event: "ui:view-action".to_owned(),
                            payload: json!({
                                "view": view_id,
                                "id": id,
                                "kind": "toggle",
                                "value": checked,
                            }),
                        });
                    }
                });
            }
            ViewNode::Input {
                id,
                placeholder,
                value,
            } => {
                design::padded(ui, |ui| {
                    let state_id =
                        egui::Id::unique(("plugin-input", plugin_id, view_id, id.as_str()));
                    let mut buf = ui
                        .data_mut(|d| d.get_temp::<String>(state_id))
                        .unwrap_or_else(|| value.clone());
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut buf)
                            .hint_text(placeholder.as_str())
                            .desired_width(f32::INFINITY),
                    );
                    let submitted = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.data_mut(|d| d.insert_temp(state_id, buf.clone()));
                    if submitted {
                        actions.push(Action::PluginUiEvent {
                            plugin_id: plugin_id.to_owned(),
                            event: "ui:view-action".to_owned(),
                            payload: json!({
                                "view": view_id,
                                "id": id,
                                "kind": "input",
                                "value": buf,
                            }),
                        });
                    }
                });
            }
            ViewNode::Select { id, options, value } => {
                design::padded(ui, |ui| {
                    let mut current = value.clone();
                    egui::ComboBox::from_id_salt((
                        "plugin-select",
                        plugin_id,
                        view_id,
                        id.as_str(),
                    ))
                    .selected_text(current.as_str())
                    .show_ui(ui, |ui| {
                        for opt in options {
                            if ui
                                .selectable_value(&mut current, opt.clone(), opt.as_str())
                                .changed()
                            {
                                actions.push(Action::PluginUiEvent {
                                    plugin_id: plugin_id.to_owned(),
                                    event: "ui:view-action".to_owned(),
                                    payload: json!({
                                        "view": view_id,
                                        "id": id,
                                        "kind": "select",
                                        "value": current,
                                    }),
                                });
                            }
                        }
                    });
                });
            }
        }
    }
    if nodes.is_empty() {
        ui.add_space(2.0 * design::UNIT);
        design::padded(ui, |ui| note(ui, "Nothing to show."));
    }
    ui.add_space(2.0 * design::UNIT);
}

/// The line height of a view's running text.
const TEXT_LINE: f32 = 18.0;

/// The room above `node`, which follows `before`: rows of a list meet, a heading sits close
/// to what it names and apart from what came before it, and everything else is a step apart.
fn gap(before: Option<&ViewNode>, node: &ViewNode) -> f32 {
    match (before, node) {
        (Some(ViewNode::Row { .. }), ViewNode::Row { .. }) => 0.0,
        (Some(ViewNode::Heading { .. }), _) => design::UNIT,
        (Some(_), ViewNode::Heading { .. }) => 4.0 * design::UNIT,
        _ => 2.0 * design::UNIT,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "draws one list row with its menu coordinates, badge, action, and theme colors"
)]
fn draw_action_row(
    ui: &mut Ui,
    (plugin_idx, view_idx, row_idx): (usize, usize, usize),
    label: &str,
    detail: &str,
    badge: Option<&str>,
    action: Option<&RowAction>,
    colors: (Color32, Color32),
    run_cmd: &dyn Fn(&str) -> Action,
    actions: &mut Vec<Action>,
) {
    let (rect, response) = design::list_row(ui, false);
    let key = menu::key::plugin_row(plugin_idx, view_idx, row_idx);
    let label_owned = label.to_owned();
    let action_cloned = action.cloned();
    menu::attach_row(ui, &response, key, move || {
        let (path, line) = match &action_cloned {
            Some(RowAction::Open { path, line }) => (Some(path.clone()), *line),
            _ => (None, None),
        };
        menu::Target::PluginRow {
            label: label_owned,
            path,
            line,
        }
    });
    let shown_detail = match (badge, detail.is_empty()) {
        (Some(b), true) => format!("[{b}]"),
        (Some(b), false) => format!("[{b}] {detail}"),
        (None, _) => detail.to_owned(),
    };
    paint_row(ui, rect, label, &shown_detail, colors);
    if response.clicked() {
        match action {
            Some(RowAction::Open { path, line }) => {
                actions.push(match line {
                    Some(line) => Action::OpenFileAt(path.into(), *line),
                    None => Action::OpenFile(path.into()),
                });
            }
            Some(RowAction::Command(id)) => actions.push(run_cmd(id)),
            None => {}
        }
    }
}

pub(super) fn draw_badge_pill(
    ui: &mut Ui,
    label: &str,
    tone: BadgeTone,
    theme: &crate::look::theme::Theme,
) {
    let tone_color = match tone {
        BadgeTone::Neutral => theme.weak_text,
        BadgeTone::Info => theme.link,
        BadgeTone::Ok => theme.added,
        BadgeTone::Warn => ui.visuals().warn_fg_color,
        BadgeTone::Error => ui.visuals().error_fg_color,
    };
    // A tinted fill with text that stays readable on it; no outline.
    let fill = mix(theme.panel, tone_color, 0.14);
    Frame::NONE
        .fill(fill)
        .corner_radius(CornerRadius::same(design::PILL))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .size(design::SMALL)
                    .color(theme.text_on(tone_color, fill)),
            );
        });
}
