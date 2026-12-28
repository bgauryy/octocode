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
        questions: &[Value],
        model: &str,
        assets: Option<Value>,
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
                (key, question.clone())
            })
            .collect();
        let security = ContentSecurity::new();
        let mut request = Value::Object(Map::from_iter([
            ("model".into(), Value::from(model)),
            ("questions".into(), Value::Object(keyed)),
            ("state".into(), state.clone()),
        ]));
        if let Some(assets) = assets {
            request["assets"] = assets;
        }
        security.sanitize_request_data(&mut request);
        request
    }

    /// Serialized bytes of all questions and the largest screened single
    /// question. Measure the same payload a send uses, without cloning its state.
    pub fn request_sizes(&self, state: &Value, questions: &[Value], model: &str) -> (usize, usize) {
        let request = self.build(state, questions, model, None);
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

    /// Split one screened payload into single-question requests, each built
    /// when it is taken ([`Singles`]). State and questions are screened once,
    /// together, and never re-scanned per question.
    pub fn build_singles(
        &self,
        state: &Value,
        questions: &[Value],
        model: &str,
        assets_for: &dyn Fn(&Value) -> Option<Value>,
    ) -> Singles {
        // Per-question assets join the same walk, so a secret detected in
        // state is also hidden in asset keys and values. The temporary array
        // is dismantled as the requests are built; every sent request has its
        // own assets object.
        let mut assets = Vec::new();
        for (index, question) in questions.iter().enumerate() {
            if let Some(selected) = assets_for(question) {
                assets.resize(index, Value::Null);
                assets.push(Value::Object(Map::from_iter([("assets".into(), selected)])));
            }
        }
        let assets = (!assets.is_empty()).then_some(Value::Array(assets));
        let mut base = self.build(state, questions, model, assets);
        let keyed = base["questions"].take();
        let assets = base
            .as_object_mut()
            .and_then(|fields| fields.remove("assets"))
            .unwrap_or_default();
        Singles {
            base,
            keyed,
            assets,
            count: questions.len(),
            next: 0,
        }
    }
}

/// The single-question requests of one screened payload
/// ([`ClassificationProvider::build_singles`]), in question order. Each is
/// built when it is taken, so a sender holds only the requests it has in
/// flight, not one copy of the state per question.
pub struct Singles {
    /// The screened request without its questions and assets.
    base: Value,
    /// The screened questions, keyed as one request asks them all.
    keyed: Value,
    /// The screened assets of each question (`{"assets": …}` or `{}`).
    assets: Value,
    count: usize,
    /// The question the next request asks.
    next: usize,
}

impl Iterator for Singles {
    type Item = Value;

    fn next(&mut self) -> Option<Value> {
        let index = self.next;
        if index >= self.count {
            return None;
        }
        self.next += 1;
        #[cfg(test)]
        BUILT.with(|built| built.set(built.get() + 1));
        let key = if self.count == 1 {
            SINGLE_ANSWER_KEY.to_owned()
        } else {
            batch_answer_key(index)
        };
        // The last request takes the screened state instead of a copy.
        let mut single = if self.next == self.count {
            std::mem::take(&mut self.base)
        } else {
            self.base.clone()
        };
        let question = self
            .keyed
            .get_mut(&key)
            .map(Value::take)
            .unwrap_or_default();
        single["questions"] = Value::Object(Map::from_iter([(SINGLE_ANSWER_KEY.into(), question)]));
        if let Some(assets) = self
            .assets
            .get_mut(index)
            .and_then(|assets| assets.get_mut("assets"))
        {
            single["assets"] = assets.take();
        }
        Some(single)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.count - self.next;
        (left, Some(left))
    }
}

impl ExactSizeIterator for Singles {}

#[cfg(test)]
thread_local! {
    /// Single-question requests built on this thread.
    static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
