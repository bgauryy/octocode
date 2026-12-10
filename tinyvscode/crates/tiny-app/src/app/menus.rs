//! Right-click menus: opening the one a view asked for, and what it lists.

use eframe::egui::Context;

use crate::shell::menu;
use crate::shell::menu::PluginEntry;

use super::App;

impl App {
    /// Opens the menu a view asked for on this frame, and draws the one that is open.
    pub(super) fn context_menu(&mut self, ctx: &Context) {
        let serial = self.menu_serial + 1;
        if let Some(open) = menu::take_request(ctx, serial, |target| self.menu_items(target)) {
            self.menu_serial = serial;
            self.menu = Some(open);
        }
        if let Some(open) = &self.menu {
            match menu::show(ctx, open) {
                menu::Shown::StillOpen => {}
                menu::Shown::Closed => self.menu = None,
                menu::Shown::Chosen(action) => {
                    self.actions.push(action);
                    self.menu = None;
                }
            }
        }
        menu::publish(ctx, self.menu.as_ref());
    }

    /// The entries of the menu for `target`. Called once, when the menu opens.
    pub(super) fn menu_items(&self, target: &menu::Target) -> Vec<menu::Item> {
        let plugins: Vec<PluginEntry> = self
            .plugins
            .iter()
            .enumerate()
            .flat_map(|(index, loaded)| {
                loaded.active_menus().iter().filter_map(move |entry| {
                    let command = loaded
                        .commands()
                        .iter()
                        .find(|command| command.id == entry.command)?;
                    Some(PluginEntry {
                        plugin: index,
                        name: loaded.name.clone(),
                        command: entry.command.clone(),
                        title: command.title.clone(),
                        place: entry.place,
                        extensions: entry.extensions.clone(),
                        selection: entry.selection,
                        result: entry.result,
                    })
                })
            })
            .collect();
        let (target_root, target_restricted, target_changes): (&std::path::Path, bool, &[_]) =
            match target {
                menu::Target::File { path } | menu::Target::Folder { path }
                    if path.is_absolute() =>
                {
                    match self.owning_root(path) {
                        Some((r, rest)) if r != self.root => (r, rest, &[]),
                        Some((r, rest)) => (r, rest, &self.status.changes),
                        None => (&self.root, self.restricted, &self.status.changes),
                    }
                }
                _ => (&self.root, self.restricted, &self.status.changes),
            };
        menu::items(
            target,
            &menu::Env {
                root: target_root,
                restricted: target_restricted,
                // A delete goes to the app's trash and Undo brings it back: no question.
                trash: true,
                previews: crate::shell::web::EMBEDDED,
                changes: target_changes,
                plugins: &plugins,
            },
        )
    }

    #[cfg(any(test, feature = "scripted"))]
    /// Opens a right-click menu for a scripted run, as a right-click on it would.
    pub(super) fn open_scripted_menu(&mut self, spec: &str) {
        match menu::scripted_key(spec, &self.root) {
            Some(key) => menu::open_scripted(&self.ctx, key),
            None => self.notify(format!("unknown scripted menu {spec}"), true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_dismisses_the_context_menu_before_widgets_can_consume_it() {
        use eframe::egui::{self, Event, Key, Modifiers};

        let home = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let mut app = App::for_test(home.path().into(), root.path().into(), true);
        let ctx = app.ctx.clone();
        let key = menu::key::tree_blank();
        menu::open_scripted(&ctx, key);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let response = ui.button("Files");
            menu::attach(ui, &response, key, || menu::Target::TreeBlank);
            app.context_menu(ui.ctx());
        })
        .drop_without_applying_deltas();
        assert!(app.menu.is_some() && menu::any_open(&ctx));

        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        ctx.run_ui(
            egui::RawInput {
                events: vec![escape],
                ..Default::default()
            },
            |ui| {
                app.shortcuts(ui);
                assert!(!ui.input(|input| input.key_pressed(Key::Escape)));
                assert!(
                    !menu::any_open(ui.ctx()),
                    "the underlying row must lose its highlight"
                );
                app.context_menu(ui.ctx());
                assert!(app.menu.is_none());
            },
        )
        .drop_without_applying_deltas();
    }
}
