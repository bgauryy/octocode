//! ACP model selection belongs to one conversation and costs no inference.
use super::{Context, HarnessConfig, Host, Result, Value, ensure, json};

impl HarnessConfig {
    pub(super) fn model_options(&self, current: &str) -> Value {
        let options: Vec<_> = self
            .models
            .iter()
            .map(|id| json!({"value":id,"name":id}))
            .collect();
        json!([{"id":"model","category":"model","name":"Model","type":"select","currentValue":current,"options":options}])
    }
}

impl Host {
    pub(super) fn set_model(&mut self, id: &str, params: &Value) -> Result<Value> {
        ensure!(params["configId"] == "model", "Unknown session option");
        let next = params["value"].as_str().context("Expected a model ID")?;
        ensure!(
            self.harness.models.iter().any(|id| id == next),
            "Model is outside this profile"
        );
        let session = self.sessions.get_mut(id).context("Unknown session")?;
        ensure!(session.pending.is_none(), "Session has an active turn");
        let _lock = self.journal.lock(id)?;
        let pending = self.journal.unchanged(
            id,
            &session.cwd,
            session.history.len(),
            &session.model,
            &self.harness.default_model,
        )?;
        if session.model != next {
            self.journal
                .write(id, &session.cwd, &session.history, pending, next)?;
            next.clone_into(&mut session.model);
        }
        Ok(json!({"configOptions":self.harness.model_options(next)}))
    }
}
