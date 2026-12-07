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
        ui.horizontal(|ui| {
            if let Some(plugin_id) = &self.plugin_form {
                ui.label(
                    egui::RichText::new(format!(
                        "Plugin settings · {plugin_id} (sandboxed local form)"
                    ))
                    .color(ui.visuals().weak_text_color()),
                );
            } else if let Some(path) = &self.preview_of {
                ui.label(
                    egui::RichText::new(path.display().to_string())
                        .color(ui.visuals().weak_text_color()),
                );
                if ui.button("Open as Text").clicked() {
                    asked = Asked::OpenAsText(path.clone());
                }
            } else {
                if ui.add(IconButton::new(icons::BACK, "Back")).clicked() {
                    self.script("history.back()");
                }
                if ui.add(IconButton::new(icons::FORWARD, "Forward")).clicked() {
                    self.script("history.forward()");
                }
                if ui.add(IconButton::new(icons::RELOAD, "Reload")).clicked() {
                    self.script("location.reload()");
                }
            }
            if self.plugin_form.is_none() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button("Open in Default App")
                        .on_hover_text("Your browser, or the app this kind of file opens in")
                        .clicked()
                        && !self.url.is_empty()
                        && let Err(err) = open_externally(&self.url)
                    {
                        asked = Asked::Problem(format!("could not open {}: {err}", self.url));
                    }
                    if self.preview_of.is_none() {
                        self.address_box(ui, &mut asked);
                    }
                });
            }
        });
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
