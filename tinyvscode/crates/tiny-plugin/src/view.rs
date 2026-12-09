//! Structured UI `ViewNode` trees and legacy `row<TAB>...` view items returned by `tiny_view`.

use serde::{Deserialize, Serialize};

/// One line of a legacy view (`parse_view`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewItem {
    Text(String),
    Row {
        label: String,
        detail: String,
        action: Option<RowAction>,
    },
}

/// What clicking a row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowAction {
    Open { path: String, line: Option<u32> },
    Command(String),
}

/// Parses legacy `row<TAB>label<TAB>detail<TAB>action` and plain-text view lines.
pub fn parse_view(text: &str) -> Vec<ViewItem> {
    text.lines()
        .map(|line| {
            let Some(rest) = line.strip_prefix("row\t") else {
                return ViewItem::Text(line.to_owned());
            };
            let mut fields = rest.splitn(3, '\t');
            let label = fields.next().unwrap_or_default().to_owned();
            let detail = fields.next().unwrap_or_default().to_owned();
            let action = fields.next().and_then(|act| {
                if let Some(id) = act.strip_prefix("command:") {
                    return Some(RowAction::Command(id.to_owned()));
                }
                let target = act.strip_prefix("open:")?;
                let numbered = target
                    .rsplit_once(':')
                    .and_then(|(path, line)| Some((path, line.parse().ok()?)));
                Some(match numbered {
                    Some((path, line)) => RowAction::Open {
                        path: path.to_owned(),
                        line: Some(line),
                    },
                    None => RowAction::Open {
                        path: target.to_owned(),
                        line: None,
                    },
                })
            });
            ViewItem::Row {
                label,
                detail,
                action,
            }
        })
        .collect()
}

/// Tone of a status pill or badge in a plugin view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BadgeTone {
    #[default]
    Neutral,
    Info,
    Ok,
    Warn,
    Error,
}

/// Action attached to a `ViewNode::Row`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum NodeRowAction {
    Command {
        command: String,
    },
    Open {
        open: String,
        #[serde(default)]
        line: Option<u32>,
    },
}

impl NodeRowAction {
    pub fn into_row_action(self) -> RowAction {
        match self {
            Self::Command { command } => RowAction::Command(command),
            Self::Open { open, line } => RowAction::Open { path: open, line },
        }
    }
}

/// Declarative UI control node returned by `tiny_view` `JSON` or normalized from legacy lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ViewNode {
    Heading {
        text: String,
    },
    Markdown {
        text: String,
    },
    Row {
        label: String,
        #[serde(default)]
        detail: String,
        #[serde(default)]
        badge: Option<String>,
        #[serde(default)]
        action: Option<NodeRowAction>,
    },
    Button {
        id: String,
        label: String,
        #[serde(default)]
        primary: bool,
    },
    Toggle {
        id: String,
        label: String,
        value: bool,
    },
    Input {
        id: String,
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        value: String,
    },
    Select {
        id: String,
        options: Vec<String>,
        value: String,
    },
    Badge {
        label: String,
        #[serde(default)]
        tone: BadgeTone,
    },
    Code {
        #[serde(default)]
        language: String,
        text: String,
    },
}

/// Maximum `ViewNode` items rendered per plugin view refresh so oversized payloads stay responsive.
pub const MAX_VIEW_NODES: usize = 1_000;

/// Parses `tiny_view` output as `JSON` `ViewNode[]` when it starts with `[`, falling back cleanly
/// to legacy `row\tlabel\tdetail\taction` and plain-text lines.
pub fn parse_view_nodes(text: &str) -> Vec<ViewNode> {
    let trimmed = text.trim();
    if trimmed.starts_with('[')
        && let Ok(mut nodes) = serde_json::from_str::<Vec<ViewNode>>(trimmed)
    {
        nodes.truncate(MAX_VIEW_NODES);
        return nodes;
    }
    parse_view(text)
        .into_iter()
        .take(MAX_VIEW_NODES)
        .map(|item| match item {
            ViewItem::Text(line) => ViewNode::Markdown { text: line },
            ViewItem::Row {
                label,
                detail,
                action,
            } => ViewNode::Row {
                label,
                detail,
                badge: None,
                action: action.map(|act| match act {
                    RowAction::Command(command) => NodeRowAction::Command { command },
                    RowAction::Open { path, line } => NodeRowAction::Open { open: path, line },
                }),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{MAX_VIEW_NODES, parse_view_nodes};

    #[test]
    fn parse_view_nodes_caps_excessive_node_arrays() {
        let items: Vec<serde_json::Value> = (0..MAX_VIEW_NODES + 250)
            .map(|i| serde_json::json!({ "kind": "markdown", "text": format!("row {i}") }))
            .collect();
        let raw = serde_json::to_string(&items).unwrap();
        let parsed = parse_view_nodes(&raw);
        assert_eq!(parsed.len(), MAX_VIEW_NODES);
    }
}
