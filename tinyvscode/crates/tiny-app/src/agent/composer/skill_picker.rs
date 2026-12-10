//! `/` at the start of the draft: the built-in commands and every local skill by name with
//! its one-line description and where it comes from, ranked as the user types ([`rank`]).
//! Reads skill metadata only.
use std::path::Path;
use std::sync::{Arc, OnceLock};

use egui::{Context, Id, Response, Ui};
use tiny_core::agent::direct::{LocalSkill, local_skill_catalog};
use tiny_ui::file_icons;

use super::picker::{self, Look, Row};

mod rank;

/// What the open chat can run besides skills.
#[derive(Debug, Clone, Copy)]
pub(in crate::agent) struct Slash<'a> {
    /// The built-in agent: skills go as `/id`, and `/delegate` and `/subagent` exist.
    pub direct: bool,
    /// The agent compacts and forks sessions (`/compact`, `/fork`).
    pub sessions: bool,
    pub workspace: &'a Path,
    pub personal: &'a Path,
}

impl<'a> Slash<'a> {
    pub(in crate::agent) fn new(
        direct: bool,
        sessions: bool,
        workspace: &'a Path,
        personal: &'a Path,
    ) -> Self {
        Self {
            direct,
            sessions,
            workspace,
            personal,
        }
    }
}

/// A command the chat itself understands: its name, what it does, what the draft becomes,
/// and whether only the built-in agent has it.
struct Command {
    name: &'static str,
    detail: &'static str,
    insert: &'static str,
    direct_only: bool,
}

const COMMANDS: [Command; 4] = [
    Command {
        name: "/compact",
        detail: "Shorten earlier context to the summary you write after it",
        insert: "/compact ",
        direct_only: false,
    },
    Command {
        name: "/fork",
        detail: "Continue in a new chat that shares this one's context",
        insert: "/fork",
        direct_only: false,
    },
    Command {
        name: "/delegate",
        detail: "Ask an advisor about a task, with only this message as context",
        insert: "/delegate ",
        direct_only: true,
    },
    Command {
        name: "/subagent",
        detail: "Run a task in a subagent that shares this chat's context",
        insert: "/subagent ",
        direct_only: true,
    },
];

#[derive(Clone, Copy)]
enum Entry<'a> {
    Command(&'static Command),
    Skill(&'a LocalSkill),
}

impl Entry<'_> {
    fn candidate(&self) -> rank::Candidate<'_> {
        match self {
            Entry::Command(command) => rank::Candidate {
                name: &command.name[1..],
                description: command.detail,
                origin: "command",
                icon: file_icons::SHELL,
                group: 0,
            },
            Entry::Skill(skill) => {
                let origin = skill.id.split_once('/').map_or("", |(origin, _)| origin);
                rank::Candidate {
                    name: &skill.name,
                    description: &skill.description,
                    origin,
                    icon: file_icons::PACKAGE,
                    group: if origin.starts_with("workspace") {
                        1
                    } else {
                        2
                    },
                }
            }
        }
    }
}

/// The query after `/`, while the draft is a single word starting with it.
fn query(draft: &str) -> Option<&str> {
    let query = draft.strip_prefix('/')?;
    (!query.contains(char::is_whitespace)).then_some(query)
}

/// The commands the chat has and every skill, ranked for `query`, each with whether its name
/// matched (else its description did).
fn entries<'a>(skills: &'a [LocalSkill], query: &str, slash: &Slash<'_>) -> Vec<(Entry<'a>, bool)> {
    let commands = COMMANDS.iter().filter(|command| {
        if command.direct_only {
            slash.direct
        } else {
            slash.sessions
        }
    });
    let all: Vec<Entry<'a>> = commands
        .map(Entry::Command)
        .chain(skills.iter().map(Entry::Skill))
        .collect();
    let candidates: Vec<rank::Candidate<'_>> = all.iter().map(Entry::candidate).collect();
    rank::order(&candidates, query)
        .into_iter()
        .map(|(index, named)| (all[index], named))
        .collect()
}

fn row((entry, named): &(Entry<'_>, bool), query: &str) -> Row {
    rank::row(&entry.candidate(), query, *named)
}

/// What the draft becomes when `entry` is taken.
fn insertion(entry: &Entry<'_>, direct: bool) -> String {
    match entry {
        Entry::Command(command) => command.insert.to_owned(),
        Entry::Skill(skill) if direct => format!("/{} ", skill.id),
        Entry::Skill(skill) => {
            let path = serde_json::json!(skill.descriptor.to_string_lossy());
            format!(
                "Use the skill {} from {path} for this request.\n\n",
                skill.id
            )
        }
    }
}

pub(super) fn restore_focus(ctx: &Context, input: Id, draft: &str) {
    super::file_picker::set_caret(ctx, input, draft.chars().count());
}

fn catalog_id(input: Id) -> Id {
    input.with("skill-catalog")
}

fn catalog(ctx: &Context, input: Id, slash: &Slash<'_>) -> Arc<OnceLock<Vec<LocalSkill>>> {
    if let Some(found) = ctx.data(|data| data.get_temp(catalog_id(input))) {
        return found;
    }
    let result: Arc<OnceLock<Vec<LocalSkill>>> = Arc::new(OnceLock::new());
    let out = Arc::clone(&result);
    let (workspace, personal) = (slash.workspace.to_owned(), slash.personal.to_owned());
    let repaint = ctx.clone();
    if std::thread::Builder::new()
        .name("chat-skills".into())
        .spawn(move || {
            let _ = out.set(local_skill_catalog(&workspace, &personal));
            repaint.request_repaint();
        })
        .is_err()
    {
        let _ = result.set(Vec::new());
    }
    ctx.data_mut(|data| data.insert_temp(catalog_id(input), Arc::clone(&result)));
    result
}

fn list_id(input: Id) -> Id {
    input.with("slash-list")
}

/// Takes the highlighted row on Enter or Tab. Returns whether the list is open, so Enter
/// does not also send.
pub(super) fn keys(ctx: &Context, input: Id, draft: &mut String, slash: &Slash<'_>) -> bool {
    let Some(query) = query(draft).map(str::to_owned) else {
        return false;
    };
    let skills = catalog(ctx, input, slash);
    let skills = skills.get().map(Vec::as_slice).unwrap_or_default();
    let found = entries(skills, &query, slash);
    let id = list_id(input);
    let unchanged = picker::highlighted(ctx, id, &query, found.len())
        .is_some_and(|row| insertion(&found[row].0, slash.direct) == *draft);
    if let Some(row) = picker::keys(ctx, id, &query, found.len(), !unchanged) {
        *draft = insertion(&found[row].0, slash.direct);
        restore_focus(ctx, input, draft);
    }
    !found.is_empty() && !picker::dismissed(ctx, id, &query)
}

pub(super) fn show(ui: &Ui, input: &Response, look: &Look, draft: &mut String, slash: &Slash<'_>) {
    let ctx = &input.ctx;
    let Some(query) = query(draft).map(str::to_owned) else {
        ctx.data_mut(|data| data.remove::<Arc<OnceLock<Vec<LocalSkill>>>>(catalog_id(input.id)));
        return;
    };
    if !input.has_focus() {
        return;
    }
    let skills = catalog(ctx, input.id, slash);
    let loaded = skills.get();
    let found = entries(loaded.map(Vec::as_slice).unwrap_or_default(), &query, slash);
    let rows: Vec<Row> = found.iter().map(|entry| row(entry, &query)).collect();
    let list = picker::List {
        id: list_id(input.id),
        query: &query,
        rows: (loaded.is_some() || !rows.is_empty()).then_some(rows.as_slice()),
        empty: "No matching skills or commands",
    };
    if let Some(index) = picker::show(ui, input, look, &list) {
        *draft = insertion(&found[index].0, slash.direct);
        restore_focus(ctx, input.id, draft);
    }
}

/// Whether the `/` list is the one open for this draft.
pub(super) fn active(draft: &str) -> bool {
    query(draft).is_some()
}

#[cfg(test)]
mod tests;
