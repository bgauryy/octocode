//! Interactive design specimens with local workbench and chat fixtures.

use std::sync::OnceLock;

use egui::{Context, Id, Response, Ui};
use tiny_ui::{design, theme::Theme};

use crate::app::App;
use crate::shell::smoke::{gallery_requested, publish_button};

mod panels;
mod preview;
mod scenes;

use panels::{Panel, Panels};
use scenes::{Scene, Specimen};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Foundations,
    Chat,
    Components,
    Panels,
    Overview,
}

#[derive(Clone, Copy)]
struct Startup {
    page: Page,
    panel: Panel,
    chat: Scene,
    compact: bool,
}

impl Startup {
    fn parse(value: &str) -> Option<Self> {
        let mut config = Self::default();
        match value {
            "foundations" => config.page = Page::Foundations,
            "components" => config.page = Page::Components,
            "chat" => config.page = Page::Chat,
            _ => {
                if let Some(panel) = Panel::parse(value) {
                    config.page = Page::Panels;
                    config.panel = panel;
                } else {
                    config.page = Page::Chat;
                    config.chat = Scene::parse(value.strip_prefix("chat:")?)?;
                }
            }
        }
        Some(config)
    }
}

impl Default for Startup {
    fn default() -> Self {
        Self {
            page: Page::Foundations,
            panel: Panel::Files,
            chat: Scene::Finished,
            compact: false,
        }
    }
}

pub(super) struct Lab {
    page: Page,
    scene: Scene,
    specimen: Specimen,
    panels: Panels,
    theme: Option<bool>,
    reduced: bool,
    compact: bool,
    replay: u64,
}

fn switch_id() -> Id {
    Id::unique("show-design-system")
}

fn startup() -> Option<Startup> {
    static REQUESTED: OnceLock<Option<Startup>> = OnceLock::new();
    *REQUESTED.get_or_init(|| {
        let mut config = if let Some(value) = tiny_core::app_env("DESIGN_SYSTEM") {
            Startup::parse(&value.to_string_lossy()).unwrap_or_default()
        } else if let Some(value) = tiny_core::app_env("CHAT_LAB") {
            Startup {
                page: Page::Chat,
                chat: Scene::parse(&value.to_string_lossy()).unwrap_or(Scene::Finished),
                ..Startup::default()
            }
        } else if gallery_requested() {
            Startup {
                page: Page::Overview,
                ..Startup::default()
            }
        } else {
            return None;
        };
        config.compact =
            tiny_core::app_env("DESIGN_SYSTEM_WIDTH").is_some_and(|width| width == "compact");
        Some(config)
    })
}

pub(crate) fn is_open(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(switch_id()))
        .unwrap_or_else(|| startup().is_some())
}

fn set_open(ctx: &Context, open: bool) {
    ctx.data_mut(|data| data.insert_temp(switch_id(), open));
    ctx.request_repaint();
}

pub(crate) fn menu_item(ui: &mut Ui) {
    let open = is_open(ui.ctx());
    let entry = ui.add(design::menu_entry("Design System", String::new(), open));
    if publish(ui, "Design System", entry).clicked() {
        set_open(ui.ctx(), !open);
        ui.close();
    }
}

impl App {
    pub(crate) fn draw_chat_design_lab(&mut self, ui: &mut Ui) {
        let lab = self.agent.design_lab.get_or_insert_with(Lab::new);
        lab.show(ui, &self.theme, &self.languages);
    }
}

impl Lab {
    fn new() -> Self {
        let Startup {
            page,
            panel,
            chat,
            compact,
        } = startup().unwrap_or_default();
        Self {
            page,
            scene: chat,
            specimen: Specimen::new(chat),
            panels: Panels::new(panel),
            theme: None,
            reduced: false,
            compact,
            replay: 0,
        }
    }

    fn select(&mut self, scene: Scene) {
        self.scene = scene;
        self.specimen = Specimen::new(scene);
        self.replay = self.replay.wrapping_add(1);
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        workspace_theme: &Theme,
        languages: &crate::editor::highlight::Registry,
    ) {
        let palette = self.theme.map(|dark| Theme::base(dark).legible());
        let theme = palette.as_ref().unwrap_or(workspace_theme);
        ui.visuals_mut().clone_from(&theme.visuals());
        ui.painter().rect_filled(ui.max_rect(), 0, theme.background);
        design::padded(ui, |ui| {
            if self.reduced {
                let style = ui.style_mut();
                style.animation_time = 0.0;
                style.scroll_animation = egui::style::ScrollAnimation::none();
            }
            self.controls(ui);
            ui.separator();
            match self.page {
                Page::Chat => self.chat(ui, theme, languages),
                Page::Panels => self.panels.show(ui, theme, self.compact),
                Page::Foundations | Page::Components | Page::Overview => {
                    let gallery = match self.page {
                        Page::Foundations => design::gallery::foundations,
                        Page::Components => design::gallery::components,
                        _ => design::gallery::show,
                    };
                    if self.compact {
                        preview_width(ui, true, |ui| gallery(ui, theme));
                    } else {
                        gallery(ui, theme);
                    }
                }
            }
        });
    }

    fn controls(&mut self, ui: &mut Ui) {
        design::panel::page_header(ui, "Design System", |ui| {
            if action(ui, "Close design system") {
                set_open(ui.ctx(), false);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, page) in [
                ("Foundations", Page::Foundations),
                ("Shared components", Page::Components),
                ("Panel previews", Page::Panels),
                ("Chat scenarios", Page::Chat),
            ] {
                if tab(ui, label, self.page == page) {
                    self.page = page;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, theme) in [
                ("Workspace theme", None),
                ("Light", Some(false)),
                ("Dark", Some(true)),
            ] {
                if tab(ui, label, self.theme == theme) {
                    self.theme = theme;
                    ui.ctx().request_repaint();
                }
            }
            if tab(ui, "Compact", self.compact) {
                self.compact = true;
            }
            if tab(ui, "Wide", !self.compact) {
                self.compact = false;
            }
            if design::motion::reduce_motion_enabled() {
                ui.label("Reduced motion")
                    .on_hover_text("Motion is reduced for the workspace");
            } else if tab(ui, "Reduced motion", self.reduced) {
                self.reduced = !self.reduced;
                ui.ctx().request_repaint();
            }
        });
    }

    fn chat(&mut self, ui: &mut Ui, theme: &Theme, languages: &crate::editor::highlight::Registry) {
        ui.horizontal_wrapped(|ui| {
            for scene in Scene::ALL {
                if tab(ui, scene.label(), scene == self.scene) {
                    self.select(scene);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Reset scenario") {
                self.select(self.scene);
            }
            if let Some(step) = self.specimen.next_step() {
                if action(ui, step) {
                    self.specimen.advance();
                }
            } else if self.specimen.chat.phase == super::AcpPhase::Idle
                && action(ui, "Run sample turn")
            {
                self.specimen.run_sample();
            }
            ui.weak("Preview only · no agent connection");
        });
        ui.add_space(design::UNIT);
        ui.push_id(("design-chat-preview", self.scene, self.replay), |ui| {
            preview_width(ui, self.compact, |ui| {
                preview::show(ui, &mut self.specimen, theme, languages);
            });
        });
    }
}

pub(super) fn tab(ui: &mut Ui, text: &str, selected: bool) -> bool {
    let response = design::segment(ui, text, text, selected);
    publish(ui, text, response).clicked()
}

fn action(ui: &mut Ui, label: &str) -> bool {
    let response = design::button(ui, label);
    publish(ui, label, response).clicked()
}

fn publish(ui: &Ui, label: &str, response: Response) -> Response {
    let shown = response.rect.intersect(ui.clip_rect());
    if shown.is_positive() && response.enabled() {
        publish_button(ui.ctx(), label, shown);
    }
    response
}

fn preview_width(ui: &mut Ui, compact: bool, draw: impl FnOnce(&mut Ui)) {
    let available = ui.available_rect_before_wrap();
    let rect = egui::Rect::from_center_size(
        available.center(),
        egui::vec2(
            available.width().min(if compact { 320.0 } else { 920.0 }),
            available.height(),
        ),
    );
    let mut preview = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    preview.shrink_clip_rect(rect);
    draw(&mut preview);
    ui.advance_cursor_after_rect(rect);
}
