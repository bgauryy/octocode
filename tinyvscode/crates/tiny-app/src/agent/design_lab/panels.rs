//! Workbench compositions rendered from local fixtures through the shared design controls.

use egui::{Response, Ui};
use tiny_ui::{design, theme::Theme};

use super::{action, preview_width, publish, tab};

mod explorer;
mod tools;

pub(super) use tools::{TEST_OUTPUT, terminal_output};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Files,
    Search,
    SourceControl,
    Terminal,
    Problems,
    Settings,
    Debugger,
}

impl Panel {
    const ALL: [Self; 7] = [
        Self::Files,
        Self::Search,
        Self::SourceControl,
        Self::Terminal,
        Self::Problems,
        Self::Settings,
        Self::Debugger,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Search => "Search",
            Self::SourceControl => "Source Control",
            Self::Terminal => "Terminal",
            Self::Problems => "Problems",
            Self::Settings => "Settings",
            Self::Debugger => "Debugger",
        }
    }

    pub(super) fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|panel| panel.label().to_ascii_lowercase().replace(' ', "-") == value)
    }
}

pub(super) struct Panels {
    current: Panel,
    files: explorer::Files,
    search: explorer::Search,
    source_control: explorer::SourceControl,
    terminal: tools::Terminal,
    problems: tools::Problems,
    settings: tools::Settings,
    debugger: tools::Debugger,
}

impl Panels {
    pub(super) fn new(current: Panel) -> Self {
        Self {
            current,
            files: explorer::Files::default(),
            search: explorer::Search::default(),
            source_control: explorer::SourceControl::default(),
            terminal: tools::Terminal::default(),
            problems: tools::Problems::default(),
            settings: tools::Settings::default(),
            debugger: tools::Debugger::default(),
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme, compact: bool) {
        ui.horizontal_wrapped(|ui| {
            for panel in Panel::ALL {
                if tab(ui, panel.label(), self.current == panel) {
                    self.current = panel;
                }
            }
        });
        ui.add_space(design::UNIT);
        preview_width(ui, compact, |ui| {
            design::card(ui).fill(theme.panel).show(ui, |ui| {
                ui.set_width(ui.available_width());
                design::title_bar(ui, self.current.label(), |ui| {
                    if action(ui, "Reset panel") {
                        self.reset();
                    }
                });
                ui.separator();
                tiny_ui::scroll::vertical()
                    .id_salt(self.current.label())
                    .auto_shrink([false, true])
                    .show(ui, |ui| match self.current {
                        Panel::Files => self.files.show(ui, theme),
                        Panel::Search => self.search.show(ui),
                        Panel::SourceControl => self.source_control.show(ui, theme),
                        Panel::Terminal => self.terminal.show(ui, theme),
                        Panel::Problems => self.problems.show(ui, theme),
                        Panel::Settings => self.settings.show(ui),
                        Panel::Debugger => self.debugger.show(ui, theme),
                    });
            });
        });
    }

    fn reset(&mut self) {
        match self.current {
            Panel::Files => self.files = explorer::Files::default(),
            Panel::Search => self.search = explorer::Search::default(),
            Panel::SourceControl => self.source_control = explorer::SourceControl::default(),
            Panel::Terminal => self.terminal = tools::Terminal::default(),
            Panel::Problems => self.problems = tools::Problems::default(),
            Panel::Settings => self.settings = tools::Settings::default(),
            Panel::Debugger => self.debugger = tools::Debugger::default(),
        }
    }
}

fn edit(ui: &mut Ui, label: &str, value: &mut String) -> Response {
    let input = ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(label)
            .desired_width(ui.available_width()),
    );
    publish(ui, label, input)
}

fn row(ui: &mut Ui, name: &str, detail: &str, selected: bool) -> bool {
    described_row(ui, name, detail, selected, None)
}

fn described_row(
    ui: &mut Ui,
    name: &str,
    detail: &str,
    selected: bool,
    icon: Option<(&str, egui::Color32)>,
) -> bool {
    let (mut rect, response) = design::list_row(ui, selected);
    if let Some((glyph, ink)) = icon {
        let left = rect.left() + 2.0 * design::UNIT;
        let mark = design::label_galley(ui, glyph, design::ICON, ink, design::ICON * 2.0);
        design::paint_left(ui, rect, left, mark);
        rect.min.x += design::ICON + design::UNIT;
    }
    design::panel::row_description(ui, rect, name, detail);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
    publish(ui, name, response.on_hover_text(name)).clicked()
}

fn primary(ui: &mut Ui, theme: &Theme, label: &str) -> bool {
    let response = design::primary_button(ui, label, theme.on_accent(), 0.0);
    publish(ui, label, response).clicked()
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, RawInput, Rect, vec2};

    use super::*;
    use crate::shell::smoke::button_rect;

    #[test]
    fn each_panel_keeps_its_primary_action_in_reach_at_both_widths() {
        for (panel, action) in [
            (Panel::Files, "src/status.rs"),
            (Panel::Search, "Search workspace"),
            (Panel::SourceControl, "Stage"),
            (Panel::Terminal, "Run command"),
            (Panel::Problems, "Errors only"),
            (Panel::Settings, "Line numbers"),
            (Panel::Debugger, "Start debugging"),
        ] {
            for (width, compact) in [(400.0, true), (1100.0, false)] {
                let ctx = tiny_ui::typeface::test_context();
                let theme = Theme::dark();
                design::apply(&ctx, design::TEXT);
                ctx.set_visuals(theme.visuals());
                let mut panels = Panels::new(panel);
                let bounds = Rect::from_min_size(Pos2::ZERO, vec2(width, 560.0));
                let frame = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(bounds),
                        ..RawInput::default()
                    },
                    |ui| panels.show(ui, &theme, compact),
                );
                let viewport_width = if compact { 320.0 } else { 920.0 };
                let viewport =
                    Rect::from_center_size(bounds.center(), vec2(viewport_width, bounds.height()));
                for control in [action, "Reset panel"] {
                    let rect = button_rect(&ctx, control).expect("panel action is visible");
                    assert!(
                        rect.is_positive() && viewport.contains_rect(rect),
                        "{panel:?} {control} leaves its preview at {width} pt: {rect:?}",
                    );
                }
                frame.drop_without_applying_deltas();
            }
        }
    }
}
