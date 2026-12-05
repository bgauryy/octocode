//! One request boundary for classification: screen once, then measure or
//! split that screened payload. No tool or vendor supplies redaction rules.
use super::ClassificationProvider;
use super::jev::{SINGLE_ANSWER_KEY, batch_answer_key};
use octocode_runtime_base::security::ContentSecurity;
use serde_json::{Map, Value, json};

impl ClassificationProvider {
    /// A configured model is an identifier, never a credential.
    pub fn check_model(&self, model: &str) -> Result<(), super::transport::ClassificationError> {
        if ContentSecurity::new().sanitize_leaf(model).is_some() {
            return Err(super::transport::ClassificationError::new(
                octocode_contract_types::ErrorCode::InvalidClassificationConfiguration,
                "The classification model contains a credential; nothing was sent.",
                "Set a model identifier without credentials.",
            ));
        }
        Ok(())
    }

    /// The screened JSON body used for both request identity and transport.
    pub fn build(
        &self,
        state: &Value,
        questions: &[&Value],
        model: &str,
        assets: Option<&Value>,
    ) -> Value {
        let keyed: Map<String, Value> = questions
            .iter()
            .enumerate()
            .map(|(index, question)| {
                let key = if questions.len() == 1 {
                    SINGLE_ANSWER_KEY.to_owned()
                } else {
                    batch_answer_key(index)
                };
                (key, (*question).clone())
            })
            .collect();
        let security = ContentSecurity::new();
        let mut request = json!({"model": model, "questions": keyed, "state": state});
        if let Some(assets) = assets {
            request["assets"] = assets.clone();
        }
        security.sanitize_request_data(&mut request);
        request
    }

    /// Serialized bytes of all questions and the largest screened single
    /// question. Measure the same payload a send uses, without cloning its state.
    pub fn request_sizes(&self, state: &Value, questions: &[Value], model: &str) -> (usize, usize) {
        let refs: Vec<_> = questions.iter().collect();
        let request = self.build(state, &refs, model, None);
        let bytes = |value: &Value| octocode_engine::json_size::bytes(value).unwrap_or(usize::MAX);
        let all = bytes(&request);
        if questions.len() <= 1 {
            return (all, all);
        }
        let keyed = &request["questions"];
        let Some(base) = all.checked_sub(bytes(keyed)) else {
            return (usize::MAX, usize::MAX);
        };
        let overhead = bytes(&json!({SINGLE_ANSWER_KEY: null})).saturating_sub(bytes(&Value::Null));
        let single = keyed
            .as_object()
            .into_iter()
            .flat_map(|map| map.values())
            .map(|question| overhead.saturating_add(bytes(question)))
            .max()
            .unwrap_or(2);
        (all, base.saturating_add(single))
    }

    /// Split one screened payload into single-question requests. State and
    /// questions are never re-scanned per question.
    pub fn build_singles(
        &self,
        state: &Value,
        questions: &[Value],
        model: &str,
        assets_for: &dyn Fn(&Value) -> Option<Value>,
    ) -> Vec<Value> {
        let refs: Vec<_> = questions.iter().collect();
        // Per-question assets join the same walk, so a secret detected in
        // state is also hidden in asset keys and values. The temporary array
        // is dismantled below; every sent request has its own assets object.
        let assets: Vec<_> = questions
            .iter()
            .map(|question| match assets_for(question) {
                Some(assets) => json!({"assets": assets}),
                None => json!({}),
            })
            .collect();
        let mut request = self.build(state, &refs, model, Some(&json!(assets)));
        let keyed = request["questions"].take();
        let assets = request
            .as_object_mut()
            .and_then(|fields| fields.remove("assets"))
            .unwrap_or_default();
        questions
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let key = if questions.len() == 1 {
                    SINGLE_ANSWER_KEY.to_owned()
                } else {
                    batch_answer_key(index)
                };
                let mut single = if index + 1 == questions.len() {
                    std::mem::take(&mut request)
                } else {
                    request.clone()
                };
                single["questions"] = json!({SINGLE_ANSWER_KEY: keyed[&key]});
                if let Some(assets) = assets[index].get("assets") {
                    single["assets"] = assets.clone();
                }
                single
            })
            .collect()
    }
}
