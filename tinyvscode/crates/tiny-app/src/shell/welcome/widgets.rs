//! Reusable row and card widgets for [`super`] (`Tab::Welcome`).

use eframe::egui::{self, CornerRadius, Frame, Margin, RichText, Sense, Stroke, Ui, Vec2};
use tiny_config::{RecentEntry, RecentKind};

use crate::app::{Action, App};
use crate::look::design::{self, IconButton};
use crate::look::icons;
use crate::look::theme::mix;

impl App {
    pub(super) fn draw_welcome_recent_row(&mut self, ui: &mut Ui, width: f32, entry: &RecentEntry) {
        let size = Vec2::new(width, design::ROW + 4.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        crate::shell::smoke::publish_button(
            ui.ctx(),
            &format!("welcome-recent:{}", entry.label),
            rect,
        );
        if response.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(design::RADIUS),
                design::hover_fill(ui),
            );
        }
        crate::shell::menu::attach_row(
            ui,
            &response,
            crate::shell::menu::key::recent(&entry.key),
            || crate::shell::menu::Target::RecentEntry {
                key: entry.key.clone(),
                spec: entry.spec.clone(),
                pinned: entry.pinned,
            },
        );

        let pad = f32::from(design::PAD);
        let (mut right, consumed) =
            self.draw_recent_inline_buttons(ui, rect, response.hovered(), entry);

        if let Some(warm) = self.parked_summary_for(&entry.key) {
            let pill = warm.status_pill();
            let badge = if pill.is_empty() {
                format!("{} warm", icons::ACTIVE_DOT)
            } else {
                format!("{} {pill}", icons::ACTIVE_DOT)
            };
            let gal =
                design::label_galley(ui, &badge, design::SMALL, self.theme.link, width * 0.35);
            right -= gal.size().x;
            design::paint_left(ui, rect, right, gal);
            right -= 2.0 * design::UNIT;
        }

        let icon = match entry.kind {
            RecentKind::Folder => icons::FOLDER,
            RecentKind::WorkspaceFile | RecentKind::MultiRoot => icons::WORKSPACE,
        };
        let mut job = design::row_text(ui, &[(&format!("{icon}  "), self.theme.weak_text)]);
        job.append(
            &entry.label,
            0.0,
            egui::TextFormat::simple(egui::TextStyle::Body.resolve(ui.style()), self.theme.link),
        );
        if !entry.subtitle.is_empty() {
            job.append(
                &format!("  {}", entry.subtitle),
                0.0,
                egui::TextFormat::simple(
                    egui::FontId::proportional(design::SMALL),
                    self.theme.weak_text,
                ),
            );
        }
        let left = rect.left() + pad;
        let gal = design::one_line(ui, job, (right - left).max(40.0));
        design::paint_left(ui, rect, left, gal);

        if !consumed && response.clicked() {
            if ui.input(|i| i.modifiers.command) {
                self.actions
                    .push(Action::OpenWorkspaceNewWindow(entry.spec.clone()));
            } else {
                self.actions
                    .push(Action::SwitchWorkspace(entry.spec.clone()));
            }
        }
    }

    fn draw_recent_inline_buttons(
        &mut self,
        ui: &mut Ui,
        rect: egui::Rect,
        hovered: bool,
        entry: &RecentEntry,
    ) -> (f32, bool) {
        let mut right = rect.right() - f32::from(design::PAD);
        let mut consumed = false;
        let rm_rect = egui::Rect::from_min_size(
            egui::pos2(
                right - design::ICON_BUTTON,
                rect.center().y - design::ICON_BUTTON * 0.5,
            ),
            Vec2::splat(design::ICON_BUTTON),
        );
        if (hovered || entry.pinned)
            && ui
                .put(rm_rect, IconButton::new(icons::CLOSE, "Remove from Recent"))
                .clicked()
        {
            self.actions.push(Action::RemoveRecent(entry.key.clone()));
            consumed = true;
        }
        right -= design::ICON_BUTTON + 2.0;

        let pin_glyph = if entry.pinned {
            icons::PIN
        } else {
            icons::PIN_OFF
        };
        let pin_rect = egui::Rect::from_min_size(
            egui::pos2(
                right - design::ICON_BUTTON,
                rect.center().y - design::ICON_BUTTON * 0.5,
            ),
            Vec2::splat(design::ICON_BUTTON),
        );
        if (hovered || entry.pinned)
            && ui
                .put(
                    pin_rect,
                    IconButton::new(pin_glyph, if entry.pinned { "Unpin" } else { "Pin" }),
                )
                .clicked()
        {
            self.actions.push(Action::SetRecentPinned {
                key: entry.key.clone(),
                pinned: !entry.pinned,
            });
            consumed = true;
        }
        right -= design::ICON_BUTTON + design::UNIT;
        (right, consumed)
    }

    pub(super) fn draw_welcome_background_card(&mut self, ui: &mut Ui, width: f32) {
        let parked = self.parked_summaries();
        if parked.is_empty() {
            return;
        }
        crate::shell::panels::heading(ui, "Active in Background");
        ui.add_space(design::UNIT);
        for item in parked {
            Frame::NONE
                .fill(self.theme.panel)
                .stroke(Stroke::new(1.0, design::line_color(ui)))
                .corner_radius(CornerRadius::same(design::RADIUS))
                .inner_margin(Margin::same(design::PAD))
                .show(ui, |ui| {
                    ui.set_width((width - 2.0 * (f32::from(design::PAD) + 1.0)).max(0.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{} {}", icons::ACTIVE_DOT, item.name))
                                .color(self.theme.text)
                                .strong(),
                        );
                        let pill = item.status_pill();
                        if !pill.is_empty() {
                            ui.label(
                                RichText::new(pill)
                                    .size(design::SMALL)
                                    .color(self.theme.weak_text),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(IconButton::new(icons::CLOSE, "Stop background workspace"))
                                .clicked()
                            {
                                self.actions
                                    .push(Action::CloseParkedWorkspace(item.key.clone()));
                            }
                            if design::button(ui, "Switch").clicked() {
                                self.actions.push(Action::SwitchWorkspace(item.spec));
                            }
                        });
                    });
                });
            ui.add_space(design::UNIT);
        }
        ui.add_space(3.0 * design::UNIT);
    }
}

pub(super) fn welcome_link_row(
    ui: &mut Ui,
    width: f32,
    icon: &str,
    label: &str,
    cmd_title: &str,
    accent: egui::Color32,
) -> bool {
    // As high as a row of the empty editor's command list, with the same keycaps.
    let size = Vec2::new(width, design::ROW + design::UNIT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    crate::shell::smoke::publish_button(ui.ctx(), &format!("welcome:{label}"), rect);
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(design::RADIUS),
            design::hover_fill(ui),
        );
    }
    let pad = f32::from(design::PAD);
    let keys = crate::shell::commands::find(cmd_title)
        .map(|command| crate::shell::commands::Keymap::label_in(ui.ctx(), command))
        .unwrap_or_default();
    let keys_left = design::keycaps(
        ui,
        rect.right() - pad,
        rect.center().y,
        rect.width() * 0.4,
        &keys,
    );
    let left_gal = design::label_galley(
        ui,
        &format!("{icon}  {label}"),
        design::TEXT,
        accent,
        keys_left - rect.left() - 2.0 * pad,
    );
    let elided = left_gal.elided;
    design::paint_left(ui, rect, rect.left() + pad, left_gal);
    design::focus_ring(ui, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if elided || (!keys.is_empty() && (keys_left - (rect.right() - pad)).abs() < f32::EPSILON) {
        response
            .on_hover_text(if keys.is_empty() {
                label.to_owned()
            } else {
                format!("{label} ({keys})")
            })
            .clicked()
    } else {
        response.clicked()
    }
}

pub(super) fn welcome_card(
    ui: &mut Ui,
    width: f32,
    title: &str,
    desc: &str,
    panel_bg: egui::Color32,
    accent: egui::Color32,
) -> bool {
    let fill = mix(panel_bg, accent, 0.04);
    let inner = Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, design::line_color(ui)))
        .corner_radius(CornerRadius::same(design::RADIUS))
        .inner_margin(Margin::same(design::PAD))
        .show(ui, |ui| {
            ui.set_width((width - 2.0 * (f32::from(design::PAD) + 1.0)).max(0.0));
            ui.label(RichText::new(title).size(design::TEXT).strong());
            ui.add_space(2.0);
            ui.label(
                RichText::new(desc)
                    .size(design::SMALL)
                    .color(ui.visuals().weak_text_color()),
            );
        });
    let resp = ui.interact(
        inner.response.rect,
        ui.scope_id().with(title),
        Sense::click(),
    );
    if resp.hovered() {
        ui.painter().rect_stroke(
            inner.response.rect,
            CornerRadius::same(design::RADIUS),
            Stroke::new(1.0, accent),
            egui::StrokeKind::Inside,
        );
    }
    resp.clicked()
}
