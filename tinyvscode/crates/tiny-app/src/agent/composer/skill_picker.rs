//! Metadata-only slash completion for the shared dock and editor chat composer.
use std::path::Path;
use std::sync::{Arc, OnceLock};

use egui::{Align, Context, Id, Key, Modifiers, Popup, RectAlign, Response, ScrollArea};
use tiny_core::agent::direct::{LocalSkill, local_skill_catalog};

use crate::shell::smoke::publish_button;
use tiny_ui::design;

#[derive(Clone, Default)]
struct Picker {
    query: String,
    entries: Arc<OnceLock<Vec<LocalSkill>>>,
    cursor: Option<usize>,
    visible: bool,
    dismissed: bool,
    follow: bool,
}

fn query(draft: &str) -> Option<&str> {
    let query = draft.strip_prefix('/')?;
    (!query.contains(char::is_whitespace)
        && !matches!(query, "compact" | "delegate" | "subagent" | "fork"))
    .then_some(query)
}

fn matches(entries: &[LocalSkill], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    entries
        .iter()
        .enumerate()
        .filter_map(|(index, skill)| {
            (skill.id.contains(&query) || skill.description.to_lowercase().contains(&query))
                .then_some(index)
        })
        .collect()
}

fn unique_named_match(entries: &[LocalSkill], matches: &[usize], query: &str) -> Option<usize> {
    let [index] = matches else { return None };
    let query = query.to_lowercase();
    let entry = &entries[*index];
    (!query.is_empty() && (entry.name.starts_with(&query) || entry.id.starts_with(&query)))
        .then_some(0)
}

fn select(draft: &mut String, skill: &LocalSkill, direct: bool) {
    *draft = if direct {
        format!("/{} ", skill.id)
    } else {
        let path = serde_json::json!(skill.descriptor.to_string_lossy());
        format!(
            "Use the skill {} from {path} for this request.\n\n",
            skill.id
        )
    };
}

pub(super) fn restore_focus(ctx: &Context, input: Id, draft: &str) {
    let mut edit = egui::text_edit::TextEditState::load(ctx, input).unwrap_or_default();
    edit.cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(draft.chars().count()),
        )));
    edit.store(ctx, input);
    ctx.memory_mut(|memory| memory.request_focus(input));
}

pub(super) fn keys(ctx: &Context, input: Id, draft: &mut String, direct: bool) {
    let state_id = input.with("local-skills");
    let Some(mut state) = ctx.data(|data| data.get_temp::<Picker>(state_id)) else {
        return;
    };
    if !state.visible || query(draft) != Some(state.query.as_str()) {
        return;
    }
    let entries = state.entries.clone();
    let entries = entries.get().map(Vec::as_slice).unwrap_or_default();
    let matches = matches(entries, &state.query);
    let ready = state
        .cursor
        .or_else(|| unique_named_match(entries, &matches, &state.query));
    let selected = ctx.input_mut(|event| {
        if !event.modifiers.is_none() {
            return None;
        }
        if event.consume_key(Modifiers::NONE, Key::Escape) {
            state.dismissed = true;
            state.visible = false;
        } else if !matches.is_empty() {
            if event.consume_key(Modifiers::NONE, Key::ArrowDown) {
                state.cursor = Some(state.cursor.map_or(0, |index| (index + 1) % matches.len()));
                state.follow = true;
            } else if event.consume_key(Modifiers::NONE, Key::ArrowUp) {
                state.cursor = Some(state.cursor.map_or(matches.len() - 1, |index| {
                    (index + matches.len() - 1) % matches.len()
                }));
                state.follow = true;
            } else if ready.is_some() && event.consume_key(Modifiers::NONE, Key::Enter) {
                return ready;
            }
        }
        None
    });
    if let Some(index) = selected.and_then(|row| matches.get(row)) {
        select(draft, &entries[*index], direct);
        restore_focus(ctx, input, draft);
    }
    ctx.data_mut(|data| data.insert_temp(state_id, state));
}

fn discovery(ctx: &Context, workspace: &Path, personal: &Path) -> Arc<OnceLock<Vec<LocalSkill>>> {
    let result = Arc::new(OnceLock::new());
    let out = Arc::clone(&result);
    let (workspace, personal, ctx) = (workspace.to_owned(), personal.to_owned(), ctx.clone());
    if std::thread::Builder::new()
        .name("chat-skills".into())
        .spawn(move || {
            let _ = out.set(local_skill_catalog(&workspace, &personal));
            ctx.request_repaint();
        })
        .is_err()
    {
        let _ = result.set(Vec::new());
    }
    result
}

pub(super) fn show(
    input: &Response,
    draft: &mut String,
    workspace: &Path,
    personal: &Path,
    direct: bool,
    available_width: f32,
) {
    let ctx = &input.ctx;
    let state_id = input.id.with("local-skills");
    let Some(query) = query(draft) else {
        ctx.data_mut(|data| data.remove::<Picker>(state_id));
        return;
    };
    let previous = ctx.data(|data| data.get_temp::<Picker>(state_id));
    if !input.has_focus() && previous.as_ref().is_none_or(|state| !state.visible) {
        return;
    }
    let mut state = previous.unwrap_or_else(|| Picker {
        entries: discovery(ctx, workspace, personal),
        ..Picker::default()
    });
    if query != state.query {
        query.clone_into(&mut state.query);
        state.dismissed = false;
        state.cursor = None;
        state.follow = false;
    }
    if state.dismissed {
        return;
    }
    let mut open = true;
    let mut selected = None;
    let entries = state.entries.get();
    let width = available_width.min(design::TAB_MAX * 2.0);
    Popup::new(state_id, ctx.clone(), input, input.layer_id)
        .align(RectAlign::TOP_START)
        .gap(design::UNIT)
        .width(width)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .open_bool(&mut open)
        .show(|ui| {
            ui.set_min_width(width);
            let Some(entries) = entries else {
                ui.weak("Loading local skills…");
                return;
            };
            let matches = matches(entries, query);
            if matches.is_empty() {
                ui.weak("No matching local skills");
                return;
            }
            ScrollArea::vertical()
                .max_height(design::BUTTON * 6.0)
                .show(ui, |ui| {
                    for (row, index) in matches.into_iter().enumerate() {
                        let entry = &entries[index];
                        let title = format!("/{}", entry.id);
                        let label = egui::RichText::new(&title)
                            .strong()
                            .color(ui.visuals().text_color());
                        let response = ui
                            .add(
                                egui::Button::selectable(state.cursor == Some(row), label)
                                    .min_size(egui::vec2(ui.available_width(), 0.0))
                                    .truncate(),
                            )
                            .on_hover_text(&title);
                        let description = ui
                            .add(
                                egui::Label::new(egui::RichText::new(&entry.description).weak())
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            )
                            .on_hover_text(&entry.description);
                        let rect = response.rect.union(description.rect);
                        publish_button(ui.ctx(), &title, rect);
                        if response.clicked() || description.clicked() {
                            selected = Some(entry);
                        }
                        if state.follow && state.cursor == Some(row) {
                            ui.scroll_to_rect(rect, Some(Align::Center));
                        }
                    }
                });
        });
    if let Some(skill) = selected {
        select(draft, skill, direct);
        restore_focus(ctx, input.id, draft);
        ctx.data_mut(|data| data.remove::<Picker>(state_id));
        return;
    }
    state.visible = open;
    state.dismissed = !open;
    state.follow = false;
    ctx.data_mut(|data| data.insert_temp(state_id, state));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill() -> LocalSkill {
        LocalSkill {
            id: "workspace/release".into(),
            name: "release".into(),
            description: "Check rollout readiness".into(),
            path: ".agents/skills/release/SKILL.md".into(),
            descriptor: "/fixture/.agents/skills/release/SKILL.md".into(),
        }
    }

    #[test]
    fn slash_query_matches_qualified_ids_and_description_and_yields_to_commands() {
        let entries = [skill()];
        assert_eq!(matches(&entries, query("/ROLLOUT").unwrap()), [0]);
        assert_eq!(matches(&entries, query("/workspace/rele").unwrap()), [0]);
        assert_eq!(unique_named_match(&entries, &[0], "release"), Some(0));
        assert_eq!(unique_named_match(&entries, &[0], ""), None);
        assert_eq!(unique_named_match(&entries, &[0], "ROLLOUT"), None);
        assert!(query("/compact").is_none());
        assert!(query("/compact factual summary").is_none());
        assert!(query(" ordinary /release").is_none());
    }

    #[test]
    fn selection_targets_the_provider_without_loading_skill_content() {
        let mut draft = String::new();
        select(&mut draft, &skill(), true);
        assert_eq!(draft, "/workspace/release ");
        select(&mut draft, &skill(), false);
        assert!(draft.contains("workspace/release") && draft.contains("release/SKILL.md"));
    }

    #[test]
    fn arrow_then_enter_selects_without_intercepting_plain_enter() {
        let ctx = Context::default();
        let input = Id::unique("fixture-draft");
        let mut additional = skill();
        additional.name = "release-notes".into();
        additional.id = "workspace/release-notes".into();
        ctx.data_mut(|data| {
            data.insert_temp(
                input.with("local-skills"),
                Picker {
                    query: "release".into(),
                    entries: Arc::new(OnceLock::from(vec![skill(), additional])),
                    visible: true,
                    ..Picker::default()
                },
            );
        });
        let mut draft = "/release".to_owned();
        for (key, expected) in [
            (Key::Enter, "/release"),
            (Key::ArrowDown, "/release"),
            (Key::Enter, "/workspace/release "),
        ] {
            let raw = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..egui::RawInput::default()
            };
            ctx.run_ui(raw, |ui| keys(ui.ctx(), input, &mut draft, true))
                .textures_delta
                .clear();
            assert_eq!(draft, expected);
        }
    }
}
