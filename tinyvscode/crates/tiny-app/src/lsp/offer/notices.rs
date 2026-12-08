//! The offers as notifications: a project's grouped offer and one file's offer, in words.

use tiny_notify::{Level, Notification, Source};

use super::{
    CHOOSE, INSTALL, LATER, LspOffers, PROJECT_OFFER_KEY, Plan, PlanAction, USE, never_key,
    offer_key,
};
use tiny_lsp::catalog::Recipe;

impl LspOffers {
    /// The grouped notification for a project's plan; `None` when there is nothing to offer.
    /// `is_never` says whether "Don't ask again" was chosen for a file key.
    pub(crate) fn project_offer(
        &mut self,
        offers: Vec<Plan>,
        is_never: impl Fn(&str) -> bool,
    ) -> Option<Notification> {
        self.project_planned = true;
        let offers: Vec<_> = offers
            .into_iter()
            .filter(|offer| offer.keys.iter().any(|key| !is_never(key)))
            .collect();
        if offers.is_empty() {
            return None;
        }
        let names: Vec<String> = offers
            .iter()
            .flat_map(|offer| offer.languages.iter().map(|l| display(l)))
            .collect();
        let mut notification = Notification::new(
            PROJECT_OFFER_KEY,
            format!("This project uses {}", list(&names)),
            Level::Info,
            Source::Lsp,
        );
        let mut body = Vec::new();
        for offer in &offers {
            let server = offer.server();
            let languages = list(
                &offer
                    .languages
                    .iter()
                    .map(|l| display(l))
                    .collect::<Vec<_>>(),
            );
            match &offer.action {
                PlanAction::Use { .. } => {
                    body.push(format!("{} is installed.", server.name));
                    notification = notification.button(
                        format!("{USE}{}", server.name),
                        format!("Use {}", server.name),
                        true,
                    );
                }
                PlanAction::Install { recipes } => {
                    body.push(format!(
                        "{languages} has no server: {}{}.",
                        server.name,
                        how(&recipes[0])
                    ));
                    notification = notification.button(
                        format!("{INSTALL}{}", server.name),
                        format!("Install {}", server.name),
                        true,
                    );
                }
                PlanAction::NeedTool { tools } => {
                    body.push(format!(
                        "{languages}: {} needs {}.",
                        server.name,
                        alternatives(tools)
                    ));
                }
            }
        }
        for offer in &offers {
            let language = &offer.languages[0];
            notification = notification.button(
                format!("{CHOOSE}{language}"),
                format!("Choose for {}…", display(language)),
                false,
            );
        }
        notification = notification
            .button(LATER, "Not now", false)
            .body(body.join("\n"));
        self.remember(offers);
        Some(notification)
    }

    /// The notification for one file's offer; `key` is the file's key, whose "Don't ask
    /// again" it carries. `None` when the project's offer covers the key, or while that offer is
    /// not planned yet: the file's offer then waits for [`Self::deferred_offers`].
    pub(crate) fn file_offer(&mut self, offer: Plan, key: &str) -> Option<Notification> {
        if !self.project_planned {
            self.deferred.push((offer, key.to_owned()));
            return None;
        }
        if offer.keys.iter().any(|k| self.asked.contains(k)) {
            return None;
        }
        let server = offer.server();
        let language = display(&offer.languages[0]);
        let mut notification = match &offer.action {
            PlanAction::Use { .. } => Notification::new(
                offer_key(&offer.languages[0]),
                format!("{} is installed: use it for .{key} files?", server.name),
                Level::Info,
                Source::Lsp,
            )
            .button(format!("{USE}{}", server.name), "Use", true),
            PlanAction::Install { recipes } => Notification::new(
                offer_key(&offer.languages[0]),
                format!("Install {}, the {language} language server?", server.name),
                Level::Info,
                Source::Lsp,
            )
            .body(format!("It{}.", how(&recipes[0])))
            .button(format!("{INSTALL}{}", server.name), "Install", true),
            PlanAction::NeedTool { tools } => Notification::new(
                offer_key(&offer.languages[0]),
                format!("{language} has no language server"),
                Level::Info,
                Source::Lsp,
            )
            .body(format!(
                "Install {} to get {}.",
                alternatives(tools),
                server.name
            )),
        };
        notification = notification
            .button(
                format!("{CHOOSE}{}", offer.languages[0]),
                "Other server…",
                false,
            )
            .button(LATER, "Not now", false)
            .never(never_key(key));
        self.remember(vec![offer]);
        Some(notification)
    }

    /// The file offers that waited for the project's plan and that it does not cover; call it
    /// right after [`Self::project_offer`].
    pub(crate) fn deferred_offers(&mut self) -> Vec<Notification> {
        std::mem::take(&mut self.deferred)
            .into_iter()
            .filter_map(|(offer, key)| self.file_offer(offer, &key))
            .collect()
    }

    fn remember(&mut self, offers: Vec<Plan>) {
        for offer in offers {
            self.asked.extend(offer.keys.iter().cloned());
            self.offers.insert(offer.server().name.clone(), offer);
        }
    }
}

/// " uses npm", or " uses brew and installs outside the editor's folder".
fn how(recipe: &Recipe) -> String {
    match recipe {
        Recipe::Release(_) => " downloads from its GitHub release".to_owned(),
        recipe if recipe.global() => format!(
            " uses {} and installs outside the editor's folder",
            recipe.kind()
        ),
        recipe => format!(" uses {}", recipe.kind()),
    }
}

/// "uv", "uv or npm", "uv, npm or curl".
fn alternatives(tools: &[String]) -> String {
    match tools {
        [] => "a missing tool".to_owned(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// "Rust", "Rust and TypeScript", "Rust, TypeScript and Python".
fn list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// A catalog language's name, or a protocol `languageId`, as people write it.
pub(crate) fn display(language: &str) -> String {
    match language {
        "typescript" => "TypeScript".to_owned(),
        "javascript" => "JavaScript".to_owned(),
        "typescriptreact" => "TypeScript JSX".to_owned(),
        "javascriptreact" => "JavaScript JSX".to_owned(),
        "jsonc" => "JSON with Comments".to_owned(),
        "shellscript" => "Shell Script".to_owned(),
        "powershell" => "PowerShell".to_owned(),
        "coffeescript" => "CoffeeScript".to_owned(),
        "graphql" => "GraphQL".to_owned(),
        "bibtex" => "BibTeX".to_owned(),
        "fsharp" => "F#".to_owned(),
        "vb" => "Visual Basic".to_owned(),
        "cpp" => "C++".to_owned(),
        "csharp" => "C#".to_owned(),
        "objective-c" => "Objective-C".to_owned(),
        "objective-cpp" => "Objective-C++".to_owned(),
        "php" | "html" | "css" | "scss" | "json" | "yaml" | "toml" | "sql" | "xml" | "xsl"
        | "ini" => language.to_uppercase(),
        "latex" => "LaTeX".to_owned(),
        "cmake" => "CMake".to_owned(),
        other => {
            let mut chars = other.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    }
}
