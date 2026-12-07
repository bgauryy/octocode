//! Planning offers: use a server that is present, install one whose tools are present, or
//! name the tools that are missing.

use std::path::Path;

use super::find::{FindContext, Found, find_server};
use super::languages::LanguageShare;
use crate::catalog::{Catalog, Recipe, ServerEntry};
use crate::process::which;

/// What [`plan_offer`] asks of the machine; [`SystemFinder`] is the real one.
pub trait Finder {
    fn find(&self, entry: &ServerEntry) -> Option<Found>;
    fn has_tool(&self, tool: &str) -> bool;
    fn platform(&self) -> &str;
}

/// [`Finder`] on this machine through a [`FindContext`] (whose `configured` should be `None`:
/// configured keys are left out of a plan).
pub struct SystemFinder<'a> {
    pub ctx: &'a FindContext,
}

impl Finder for SystemFinder<'_> {
    fn find(&self, entry: &ServerEntry) -> Option<Found> {
        find_server(entry, self.ctx)
    }

    fn has_tool(&self, tool: &str) -> bool {
        which(tool, &self.ctx.search_path).is_some()
    }

    fn platform(&self) -> &str {
        &self.ctx.platform
    }
}

/// What to do for some languages.
#[derive(Debug, Clone, PartialEq)]
pub enum OfferAction<'c> {
    /// The server is present but not configured: only "Use" is needed.
    Use {
        server: &'c ServerEntry,
        found: Found,
    },
    /// No server is present; these recipes can install this one (catalog order).
    Install {
        server: &'c ServerEntry,
        recipes: Vec<&'c Recipe>,
    },
    /// No recipe can run: these tools (or the toolchain that ships the server) are missing.
    NeedTool {
        server: &'c ServerEntry,
        tools: Vec<String>,
    },
}

/// One offer, for one or more languages that resolve to the same server.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer<'c> {
    pub languages: Vec<String>,
    /// The file keys the offer covers (the languages' unconfigured extensions).
    pub keys: Vec<String>,
    pub action: OfferAction<'c>,
}

impl<'c> Offer<'c> {
    pub fn server(&self) -> &'c ServerEntry {
        match &self.action {
            OfferAction::Use { server, .. }
            | OfferAction::Install { server, .. }
            | OfferAction::NeedTool { server, .. } => server,
        }
    }
}

/// Plans one offer per server for `languages` (the ones the caller decided to offer, in its
/// order). A key `is_configured` says yes to is left out; a language with no key left, or with
/// no server offered alone, gets no offer. Per language: the first present candidate is used;
/// else the first candidate with a usable recipe (its tools and run-time programs present, and
/// for a release an asset for this platform) is installed; else the first candidate's missing
/// tools are named. Candidates are the preferred server, then the catalog order.
pub fn plan_offer<'c>(
    languages: &[LanguageShare],
    catalog: &'c Catalog,
    finder: &impl Finder,
    is_configured: impl Fn(&str) -> bool,
) -> Vec<Offer<'c>> {
    let mut offers: Vec<Offer<'c>> = Vec::new();
    for share in languages {
        let Some(language) = catalog.language(&share.language) else {
            continue;
        };
        let keys: Vec<String> = language
            .extensions
            .iter()
            .filter(|key| !is_configured(key) && !catalog.servers_for(key).is_empty())
            .cloned()
            .collect();
        let mut candidates: Vec<&ServerEntry> = Vec::new();
        for key in &keys {
            for server in catalog.servers_for(key) {
                if !candidates.iter().any(|known| known.name == server.name) {
                    candidates.push(server);
                }
            }
        }
        let Some(action) = action_for(&candidates, finder) else {
            continue;
        };
        let same = offers.iter_mut().find(|offer| {
            offer.server().name == action_server(&action).name
                && std::mem::discriminant(&offer.action) == std::mem::discriminant(&action)
        });
        match same {
            Some(offer) => {
                offer.languages.push(share.language.clone());
                offer.keys.extend(keys);
            }
            None => offers.push(Offer {
                languages: vec![share.language.clone()],
                keys,
                action,
            }),
        }
    }
    offers
}

/// The offer for one file that has no server: its language, planned alone.
pub fn offer_for_file<'c>(
    path: &Path,
    catalog: &'c Catalog,
    finder: &impl Finder,
    is_configured: impl Fn(&str) -> bool,
) -> Option<Offer<'c>> {
    let key = catalog.key_of(path)?;
    let language = catalog.language_of_key(&key)?;
    let share = LanguageShare {
        language: language.name.clone(),
        files: 1,
        share: 1.0,
        manifests: Vec::new(),
    };
    plan_offer(&[share], catalog, finder, is_configured)
        .into_iter()
        .next()
}

/// What to do for one server the user picked ("Choose…"): use it when present, else install it
/// with its usable recipes, else name what is missing.
pub fn action_for_server<'c>(server: &'c ServerEntry, finder: &impl Finder) -> OfferAction<'c> {
    action_for(&[server], finder).unwrap_or_else(|| need_tool(server, finder))
}

fn action_server<'c>(action: &OfferAction<'c>) -> &'c ServerEntry {
    match action {
        OfferAction::Use { server, .. }
        | OfferAction::Install { server, .. }
        | OfferAction::NeedTool { server, .. } => server,
    }
}

fn action_for<'c>(candidates: &[&'c ServerEntry], finder: &impl Finder) -> Option<OfferAction<'c>> {
    for server in candidates {
        if let Some(found) = finder.find(server) {
            return Some(OfferAction::Use { server, found });
        }
    }
    let platform = finder.platform();
    let usable = |server: &ServerEntry, recipe: &Recipe| {
        recipe.installable()
            && recipe.applies_on(platform)
            && recipe
                .tools(platform)
                .iter()
                .all(|tool| finder.has_tool(tool))
            && server.requires.iter().all(|tool| finder.has_tool(tool))
    };
    for server in candidates {
        let recipes: Vec<&Recipe> = server
            .install
            .iter()
            .filter(|recipe| usable(server, recipe))
            .collect();
        if !recipes.is_empty() {
            return Some(OfferAction::Install { server, recipes });
        }
    }
    Some(need_tool(candidates.first()?, finder))
}

/// The tools (or the toolchain that ships the server) missing for `server`.
fn need_tool<'c>(server: &'c ServerEntry, finder: &impl Finder) -> OfferAction<'c> {
    let platform = finder.platform();
    let mut tools: Vec<String> = Vec::new();
    let mut add = |tool: &str| {
        if !finder.has_tool(tool) && !tools.iter().any(|known| known == tool) {
            tools.push(tool.to_owned());
        }
    };
    for recipe in server
        .install
        .iter()
        .filter(|recipe| recipe.applies_on(platform))
    {
        match recipe {
            Recipe::Bundled { provider, .. } => add(provider),
            recipe => recipe.tools(platform).into_iter().for_each(&mut add),
        }
    }
    server.requires.iter().for_each(|tool| add(tool));
    OfferAction::NeedTool { server, tools }
}
