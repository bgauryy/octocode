//! ACP select options classified by the server as its session `model` and `mode` selectors.
use super::{AcpClient, AcpEvent, PendingKind};
use anyhow::{Result, ensure};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelOptions {
    pub config_id: String,
    pub current: String,
    pub choices: Vec<(String, String)>,
}

/// Session mode selector (such as `permission_mode`: Ask / Auto-edit / Read-only).
pub type ModeOptions = ModelOptions;

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str().filter(|s| !s.is_empty())
}

fn parse_category(option: &Value, category: &str) -> Option<ModelOptions> {
    if option["category"] != category || option["type"] != "select" {
        return None;
    }
    let mut choices = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |v: &Value| -> Option<()> {
        let value = field(v, "value")?;
        let name = field(v, "name")?;
        if !seen.insert(value.to_owned()) {
            return None;
        }
        choices.push((value.to_owned(), name.to_owned()));
        Some(())
    };
    for item in option["options"].as_array()? {
        if let Some(group) = item.get("options") {
            field(item, "group")?;
            for item in group.as_array()? {
                add(item)?;
            }
        } else {
            add(item)?;
        }
    }
    let current = field(option, "currentValue")?;
    if !seen.contains(current) {
        return None;
    }
    Some(ModelOptions {
        config_id: field(option, "id")?.to_owned(),
        current: current.to_owned(),
        choices,
    })
}

pub(super) fn update(session_id: String, frame: &Value, ack: bool) -> Option<AcpEvent> {
    let options = frame["configOptions"].as_array()?;
    Some(AcpEvent::Models {
        session_id,
        options: options.iter().find_map(|o| parse_category(o, "model")),
        ack,
    })
}

pub(super) fn mode_update(session_id: String, frame: &Value, ack: bool) -> Option<AcpEvent> {
    let options = frame["configOptions"].as_array()?;
    Some(AcpEvent::Modes {
        session_id,
        options: options.iter().find_map(|o| parse_category(o, "mode")),
        ack,
    })
}

pub(super) fn cache_update(session_id: String, frame: &Value, ack: bool) -> Option<AcpEvent> {
    let options = frame["configOptions"].as_array()?;
    Some(AcpEvent::CachePolicies {
        session_id,
        options: options.iter().find_map(|o| parse_category(o, "cache")),
        ack,
    })
}

impl AcpClient {
    pub fn set_model(&self, session: &str, options: &ModelOptions, value: &str) -> Result<()> {
        ensure!(
            options.choices.iter().any(|(id, _)| id == value),
            "Model is unavailable in this session"
        );
        let params = json!({"sessionId":session,"configId":options.config_id,"value":value});
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut state| state.send_request(
                    "session/set_config_option",
                    &params,
                    PendingKind::SetModel {
                        session_id: session.to_owned()
                    }
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }

    pub fn set_mode(&self, session: &str, options: &ModeOptions, value: &str) -> Result<()> {
        ensure!(
            options.choices.iter().any(|(id, _)| id == value),
            "Mode is unavailable in this session"
        );
        let params = json!({"sessionId":session,"configId":options.config_id,"value":value});
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut state| state.send_request(
                    "session/set_config_option",
                    &params,
                    PendingKind::SetMode {
                        session_id: session.to_owned()
                    }
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }

    pub fn set_cache_policy(
        &self,
        session: &str,
        options: &ModeOptions,
        value: &str,
    ) -> Result<()> {
        ensure!(
            options.choices.iter().any(|(id, _)| id == value),
            "Cache policy is unavailable in this session"
        );
        let params = json!({"sessionId":session,"configId":options.config_id,"value":value});
        ensure!(
            self.shared
                .lock()
                .ok()
                .is_some_and(|mut state| state.send_request(
                    "session/set_config_option",
                    &params,
                    PendingKind::SetCachePolicy {
                        session_id: session.to_owned()
                    }
                )),
            "ACP agent connection is closed"
        );
        Ok(())
    }
}

/// Publish initial model, mode, and cache catalogs, including confirmed absence, for each new or restored chat.
pub(super) fn session_ready(
    session_id: String,
    result: &Value,
    emit: &(dyn Fn(AcpEvent) + Send + Sync),
) {
    emit(AcpEvent::SessionReady {
        session_id: session_id.clone(),
    });
    emit(
        update(session_id.clone(), result, false).unwrap_or(AcpEvent::Models {
            session_id: session_id.clone(),
            options: None,
            ack: false,
        }),
    );
    emit(
        mode_update(session_id.clone(), result, false).unwrap_or(AcpEvent::Modes {
            session_id: session_id.clone(),
            options: None,
            ack: false,
        }),
    );
    emit(
        cache_update(session_id.clone(), result, false).unwrap_or(AcpEvent::CachePolicies {
            session_id,
            options: None,
            ack: false,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn model_controls_require_an_advertised_select_and_exact_current_value() {
        let mut setting = json!({"id":"custom-model","name":"Pick a model","category":"mode","type":"select","currentValue":"one","options":[{"value":"one","name":"One"}]});
        assert!(parse_category(&setting, "model").is_none());
        assert_eq!(parse_category(&setting, "mode").unwrap().current, "one");
        setting["category"] = json!("model");
        assert_eq!(parse_category(&setting, "model").unwrap().current, "one");
        setting["currentValue"] = json!("unknown");
        assert!(parse_category(&setting, "model").is_none());
        setting["currentValue"] = json!("one");
        let duplicate = setting["options"][0].clone();
        setting["options"].as_array_mut().unwrap().push(duplicate);
        assert!(parse_category(&setting, "model").is_none());
    }
}
