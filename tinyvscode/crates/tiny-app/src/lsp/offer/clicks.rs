//! What a click on an offer's button does: use a server, start an install, choose another,
//! cancel, or show an install's output.

use std::collections::VecDeque;
use std::sync::Arc;

use tiny_lsp::catalog::{Recipe, ServerEntry};
use tiny_notify::Progress;

use super::installs::{join_log, progress_notification};
use super::{
    CANCEL, CHOOSE, Effect, INSTALL, Install, LspOffers, OUTPUT, PlanAction, USE, output_title,
};

impl LspOffers {
    /// A click on one of this module's notifications (any other button gives nothing).
    pub(crate) fn clicked(&mut self, _key: &str, button: &str) -> Vec<Effect> {
        if let Some(name) = button.strip_prefix(USE) {
            let Some(offer) = self.offers.remove(name) else {
                return Vec::new();
            };
            let PlanAction::Use { found } = &offer.action else {
                return Vec::new();
            };
            return vec![Effect::Use {
                server: name.to_owned(),
                keys: offer.keys.clone(),
                command: found.command_line(),
            }];
        }
        if let Some(name) = button.strip_prefix(INSTALL) {
            let Some(offer) = self.offers.remove(name) else {
                return Vec::new();
            };
            let PlanAction::Install { recipes } = &offer.action else {
                return Vec::new();
            };
            return vec![self.start(offer.server.clone(), &recipes[0], offer.keys.clone())];
        }
        if let Some(language) = button.strip_prefix(CHOOSE) {
            let catalog = self.catalog();
            let Some(language) = catalog.language(language) else {
                return Vec::new();
            };
            let mut servers: Vec<String> = Vec::new();
            for key in &language.extensions {
                for server in catalog.servers_for(key) {
                    if !servers.contains(&server.name) {
                        servers.push(server.name.clone());
                    }
                }
            }
            return vec![Effect::Choose {
                languages: vec![language.name.clone()],
                keys: language.extensions.clone(),
                servers,
            }];
        }
        if let Some(name) = button.strip_prefix(CANCEL) {
            if let Some(install) = self.installs.iter().find(|i| i.server.name == name) {
                install.handle.cancel();
            }
            return Vec::new();
        }
        if let Some(name) = button.strip_prefix(OUTPUT) {
            self.watching.insert(name.to_owned());
            let text = self.logs.get(name).map(join_log).unwrap_or_default();
            let mut effects = vec![Effect::Output {
                title: output_title(name),
                text,
                focus: true,
            }];
            // The click dismissed the toast; a running install's comes back.
            if let Some(install) = self.installs.iter().find(|i| i.server.name == name) {
                effects.push(Effect::Post(progress_notification(
                    &install.server,
                    install.progress.clone(),
                )));
            }
            return effects;
        }
        Vec::new()
    }

    fn start(&mut self, server: ServerEntry, recipe: &Recipe, keys: Vec<String>) -> Effect {
        let wake = Arc::clone(&self.wake);
        let handle = self.installer.spawn(
            &server,
            recipe,
            &server.home_in(&self.servers_dir),
            Box::new(move || wake()),
        );
        let progress = Progress::Indeterminate {
            line: format!("Starting {}…", recipe.kind()),
        };
        self.logs.insert(server.name.clone(), VecDeque::new());
        let notification = progress_notification(&server, progress.clone());
        self.installs.push(Install {
            server,
            keys,
            handle,
            progress,
        });
        Effect::Post(notification)
    }
}
