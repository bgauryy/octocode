//! Tool identity and purpose from the provider's public title and request receipt.
use egui::{Color32, Label, RichText, Ui};
use std::sync::Arc;
use tiny_core::agent::acp::ToolUpdate;

pub(super) fn show(ui: &mut Ui, tool: &ToolUpdate, (ink, muted): (Color32, Color32)) {
    let (action, purpose) = tool.title.split_once(" · ").unwrap_or((&tool.title, ""));
    let name = tool
        .metadata
        .name
        .as_deref()
        .filter(|name| !name.is_empty());
    let action = if action.is_empty() {
        name.unwrap_or("Tool call")
    } else {
        action
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = tiny_ui::design::UNIT / 2.0;
        ui.add(Label::new(RichText::new(action).small().strong().color(ink)).wrap());
        if let Some(name) = name.filter(|name| *name != action) {
            ui.add(Label::new(RichText::new(name).small().monospace().color(muted)).wrap());
        }
        if !purpose.is_empty() {
            ui.add(Label::new(RichText::new(purpose).small().color(muted)).wrap());
        }
        for (label, text) in cached_purposes(ui, tool).iter() {
            if text != purpose {
                ui.add(
                    Label::new(
                        RichText::new(format!("{label}: {text}"))
                            .small()
                            .color(muted),
                    )
                    .wrap(),
                );
            }
        }
    });
}

#[derive(Clone)]
struct PurposeCache {
    request: Option<Arc<str>>,
    values: Arc<[(&'static str, String)]>,
}

fn cached_purposes(ui: &Ui, tool: &ToolUpdate) -> Arc<[(&'static str, String)]> {
    let id = ui.make_persistent_id(("tool-purpose", &tool.id));
    ui.data_mut(|data| {
        if let Some(cache) = data.get_temp::<PurposeCache>(id) {
            let unchanged = match (&cache.request, &tool.request) {
                (Some(before), Some(after)) => Arc::ptr_eq(before, after),
                (None, None) => true,
                _ => false,
            };
            if unchanged {
                return cache.values;
            }
        }
        let values: Arc<[_]> = purposes(tool.request.as_deref()).into();
        data.insert_temp(
            id,
            PurposeCache {
                request: tool.request.clone(),
                values: Arc::clone(&values),
            },
        );
        values
    })
}

// Read only the public projection. Opaque rawInput and model-private fields never enter here.
fn purposes(request: Option<&str>) -> Vec<(&'static str, String)> {
    let Some(request) = request else {
        return Vec::new();
    };
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(request) {
        return fields(&value);
    }
    request
        .lines()
        .flat_map(|line| {
            let Some((key, text)) = line.split_once("  ") else {
                return Vec::new();
            };
            if let Some(label) = purpose_label(key) {
                let text = text.trim();
                return if text.is_empty() {
                    Vec::new()
                } else {
                    vec![(label, text.to_owned())]
                };
            }
            if matches!(key, "queries" | "query" | "arguments") {
                return serde_json::from_str(text)
                    .map(|value| fields(&value))
                    .unwrap_or_default();
            }
            Vec::new()
        })
        .collect()
}

fn purpose_label(key: &str) -> Option<&'static str> {
    match key {
        "goal" | "mainResearchGoal" | "researchGoal" => Some("Goal"),
        "reason" | "reasoning" => Some("Reason"),
        _ => None,
    }
}

fn fields(value: &serde_json::Value) -> Vec<(&'static str, String)> {
    match value {
        serde_json::Value::Array(values) => values.iter().flat_map(fields).collect(),
        serde_json::Value::Object(object) => object
            .iter()
            .flat_map(|(key, value)| {
                if let Some(label) = purpose_label(key) {
                    return value
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|text| vec![(label, text.to_owned())])
                        .unwrap_or_default();
                }
                if matches!(key.as_str(), "queries" | "query" | "arguments") {
                    fields(value)
                } else {
                    Vec::new()
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_public_goals_and_reasons_are_shown() {
        assert_eq!(
            purposes(Some(
                "goal  Find the caller\nreason  Verify behavior\npath  src"
            )),
            [
                ("Goal", "Find the caller".into()),
                ("Reason", "Verify behavior".into())
            ]
        );
        assert_eq!(
            purposes(Some(
                r#"{"goal":"Check layout","reason":"","command":"secret"}"#
            )),
            [("Goal", "Check layout".into())]
        );
        assert!(purposes(Some("No parameters")).is_empty());
        assert!(purposes(None).is_empty());
        assert_eq!(
            purposes(Some(
                r#"queries  [{"researchGoal":"Find callers","reasoning":"Check usage"}]"#
            )),
            [
                ("Reason", "Check usage".into()),
                ("Goal", "Find callers".into())
            ]
        );
    }
}
