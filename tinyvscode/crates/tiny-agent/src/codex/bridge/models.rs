//! Persist the chat's requested model until Codex acknowledges the next turn.
use super::{Bridge, Output, Pending, fail, reply};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs::File, io::ErrorKind};

#[derive(Default)]
pub(super) struct Selection {
    pub(super) current: String,
    previous: Option<String>,
}

impl Selection {
    pub(super) fn confirmed(model: &str) -> Self {
        Self {
            current: model.into(),
            previous: None,
        }
    }
}

impl super::Sessions {
    pub(super) fn read_model(&self, thread: &str) -> Result<Option<Selection>> {
        let path = self.path(thread)?.with_extension("model");
        match File::open(path) {
            Ok(f) => {
                let (current, previous): (String, Option<String>) = serde_json::from_reader(f)
                    .context("Could not read the saved Codex model selection")?;
                Ok(Some(Selection { current, previous }))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn write_model(&self, thread: &str, choice: &Selection) -> Result<()> {
        let path = self.path(thread)?.with_extension("model");
        let mut pending =
            tempfile::NamedTempFile::new_in(path.parent().context("Missing chat bindings")?)?;
        serde_json::to_writer(&mut pending, &(&choice.current, &choice.previous))?;
        pending.as_file().sync_all()?;
        pending.persist(path)?;
        Ok(())
    }
}

impl Bridge {
    pub(super) fn options(&self, current: &str) -> Value {
        if !self.catalog.contains_key(current) {
            return json!([]);
        }
        let choices: Vec<_> = self
            .catalog
            .iter()
            .map(|(id, name)| json!({"value":id,"name":name}))
            .collect();
        json!([{"type":"select","category":"model","id":"model","name":"Model","currentValue":current,"options":choices}])
    }

    pub(super) fn set_model(&mut self, id: &Value, thread: &str, params: &Value) -> Output {
        let Some(next) = params["value"]
            .as_str()
            .filter(|v| self.catalog.contains_key(*v))
        else {
            return fail(
                id,
                "Select a model offered by this Codex account and profile",
            );
        };
        if params["configId"] != "model" || self.busy(thread) {
            return fail(id, "Unknown model option or busy Codex chat");
        }
        let Some(bound) = self.threads.get_mut(thread) else {
            return fail(id, "Unknown Codex chat");
        };
        let before = &bound.selection;
        if before.current != next {
            let prior = before.previous.as_ref().unwrap_or(&before.current);
            let selection = Selection {
                current: next.to_owned(),
                previous: (prior != next).then(|| prior.clone()),
            };
            if self.sessions.write_model(thread, &selection).is_err() {
                return fail(id, "Could not save the Codex model selection");
            }
            bound.selection = selection;
        }
        reply(id, json!({"configOptions":self.options(next)}))
    }

    pub(super) fn settle_model(&mut self, thread: &str, accepted: bool) -> Result<Output> {
        let bound = self
            .threads
            .get_mut(thread)
            .context("Missing Codex thread")?;
        let Some(previous) = bound.selection.previous.as_ref() else {
            return Ok(Vec::new());
        };
        let confirmed = Selection::confirmed(if accepted {
            &bound.selection.current
        } else {
            previous
        });
        self.sessions.write_model(thread, &confirmed)?;
        bound.selection = confirmed;
        if accepted {
            return Ok(Vec::new());
        }
        let current = bound.selection.current.clone();
        Ok(vec![(
            super::To::Editor,
            json!({"jsonrpc":"2.0","method":"session/update","params":{
                "sessionId":thread,"update":{"sessionUpdate":"config_option_update","configOptions":self.options(&current)}
            }}),
        )])
    }

    pub(super) fn resume_choice(&self, thread: &str) -> Result<Option<Selection>> {
        let saved = self.sessions.read_model(thread)?;
        if let Some(selection) = &saved {
            ensure!(
                self.catalog.contains_key(&selection.current) || selection.current == self.model,
                "The saved model is no longer available on this Codex profile"
            );
        }
        Ok(saved)
    }
    pub(super) fn busy(&self, thread: &str) -> bool {
        self.turns.contains_key(thread)
            || self
                .requests
                .values()
                .any(|req| matches!(req, Pending::Resume(_, key, ..) if key == thread))
    }
}
