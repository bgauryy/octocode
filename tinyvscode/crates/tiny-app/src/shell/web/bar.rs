//! The bar above a web tab's page: back, forward and reload with the address box for a
//! browser tab, the file and "Open as Text" for a preview.

use eframe::egui::{self, Key, Ui};

use super::{Asked, WebTab, open_externally, web_url};
use crate::look::design::{self, IconButton};
use crate::look::icons;

impl WebTab {
    /// Draws the bar above the page and returns the rectangle left for the page itself.
    pub fn show(&mut self, ui: &mut Ui) -> (Asked, egui::Rect) {
        self.sync();
        let mut asked = Asked::Nothing;
        if let Some(plugin_id) = &self.plugin_form {
            ui.add(
                egui::Label::new(format!(
                    "Plugin settings · {plugin_id} (sandboxed local form)"
                ))
                .truncate(),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                if let Some(path) = &self.preview_of {
                    if ui.button("Open as Text").clicked() {
                        asked = Asked::OpenAsText(path.clone());
                    }
                } else {
                    for (icon, label, command) in [
                        (icons::BACK, "Back", "history.back()"),
                        (icons::FORWARD, "Forward", "history.forward()"),
                        (icons::RELOAD, "Reload", "location.reload()"),
                    ] {
                        if ui.add(IconButton::new(icon, label)).clicked() {
                            self.script(command);
                        }
                    }
                }
                if ui
                    .button("Open in Default App")
                    .on_hover_text("Your browser, or the app this kind of file opens in")
                    .clicked()
                    && !self.url.is_empty()
                    && let Err(err) = open_externally(&self.url)
                {
                    asked = Asked::Problem(format!("could not open {}: {err}", self.url));
                }
                if let Some(path) = &self.preview_of {
                    let path = path.display().to_string();
                    ui.add(egui::Label::new(egui::RichText::new(&path).weak()).truncate())
                        .on_hover_text(path);
                } else {
                    self.address_box(ui, &mut asked);
                }
            });
        }
        ui.add_space(design::UNIT);
        let rect = ui.available_rect_before_wrap();
        if let Some(problem) = &self.problem {
            ui.colored_label(ui.visuals().warn_fg_color, problem);
            if self.plugin_form.is_none() {
                ui.weak("“Open in Default App” shows it outside this window.");
            }
        } else if self.url.is_empty() && self.page.is_none() {
            ui.weak("Type a web address above.");
        }
        (asked, rect)
    }

    /// The address box of a browser tab; Enter loads what it holds.
    fn address_box(&mut self, ui: &mut Ui, asked: &mut Asked) {
        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.address)
                .hint_text("Type a web address, then Enter")
                .desired_width(f32::INFINITY),
        );
        if std::mem::take(&mut self.focus_address) {
            edit.request_focus();
        }
        if edit.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)) {
            match web_url(&self.address) {
                Some(url) => self.load(url),
                None => {
                    *asked =
                        Asked::Problem(format!("{} is not a web address", self.address.trim()));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_preview_path_leaves_both_actions_visible() {
        let path = format!("/{}README.md", "nested-directory/".repeat(18));
        let mut tab = WebTab::preview(std::path::Path::new(&path));
        let ctx = crate::look::typeface::test_context();
        let size = egui::vec2(170.0, 240.0);
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ui| {
                tab.show(ui);
            },
        );
        output.textures_delta.clear();
        for action in ["Open as Text", "Open in Default App"] {
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text() == action
                    && t.visual_bounding_rect().right() <= size.x && t.visual_bounding_rect().left() >= 0.0)
            }), "{action}");
        }
    }
}
