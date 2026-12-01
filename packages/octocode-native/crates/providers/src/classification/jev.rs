//! The `jev` vendor (TypeSafe System One) — the first registered classification
//! provider.
//!
//! Wire format: `POST /v1/systemone` with a JSON body
//! `{"model": "...", "state": <evidence>, "questions": {"answer": <question>}}`
//! for single-question requests, and
//! `{"model": "...", "state": <evidence>, "questions": {"answer_0": q0, ...}}`
//! for batches. Response: `{"model": "...", "answers": {"answer": {...}}, "usage": {...}}`.
mod wire;
use super::{
    ClassificationProvider, ProviderContractError, ProviderDefaults, ProviderResponse,
    ProviderUsage,
};
use serde_json::{Map, Value, json};
use wire::{invalid_request, invalid_response, validate_wire};

pub struct Jev;
pub static JEV: Jev = Jev;

static DEFAULTS: ProviderDefaults = ProviderDefaults {
    host: "https://api.typesafe.ai",
    model: "jev-latest",
    endpoint_path: "v1/systemone",
    models_path: "v1/models",
    // docs.typesafe.ai/models: 64k tokens per request and 32k per question
    // by default; with the long-context header "the per-request context and
    // the per-question context are both 262k tokens".
    context_tokens: 32_000,
    request_tokens: 64_000,
    long_context_tokens: 262_000,
};

/// The question key of a single-question request and its response.
const SINGLE_ANSWER_KEY: &str = "answer";

impl ClassificationProvider for Jev {
    fn defaults(&self) -> &'static ProviderDefaults {
        &DEFAULTS
    }

    fn headers(&self, images: bool, long_context: bool) -> reqwest::header::HeaderMap {
        let mut headers = reqwest::header::HeaderMap::new();
        for (enabled, name) in [
            (images, "typesafe-danger-zone-images"),
            (long_context, "typesafe-danger-zone-long-context"),
        ] {
            if enabled {
                headers.insert(name, reqwest::header::HeaderValue::from_static("true"));
            }
        }
        headers
    }

    fn build(
        &self,
        state: &Value,
        questions: &[&Value],
        model: &str,
        assets: Option<&Value>,
    ) -> Value {
        let keyed: Map<String, Value> = match questions {
            [question] => [(SINGLE_ANSWER_KEY.to_owned(), (*question).clone())]
                .into_iter()
                .collect(),
            _ => questions
                .iter()
                .enumerate()
                .map(|(index, question)| (batch_answer_key(index), (*question).clone()))
                .collect(),
        };
        // The provider boundary protects every caller (clasify and all tool
        // selections), including callers that already passed an input gate.
        // The state is evidence, text of a source, judged as kept text is.
        // A question is the caller's own words, which only an admitted row
        // carries (a clasify row's `questions`, a tool row's
        // `classification`, or the sealed plan either started): it is judged
        // as the input gate left it, so the text the gate ran is the text
        // sent, the same bytes a GitHub search sends.
        let security = octocode_runtime_base::security::ContentSecurity::new();
        let (mut state, mut questions) = (state.clone(), Value::Object(keyed));
        security.sanitize_data(&mut state);
        security.sanitize_request_data(&mut questions);
        let mut request = json!({"model": model, "state": state, "questions": questions});
        if let Some(assets) = assets {
            request["assets"] = assets.clone();
        }
        request
    }

    fn request_sizes(&self, state: &Value, questions: &[Value], model: &str) -> (usize, usize) {
        let security = octocode_runtime_base::security::ContentSecurity::new();
        let mut state = state.clone();
        security.sanitize_data(&mut state);
        let envelope = json!({"model": model, "state": state, "questions": {}});
        let Some(base) =
            octocode_engine::json_size::bytes(&envelope).and_then(|bytes| bytes.checked_sub(2))
        else {
            return (usize::MAX, usize::MAX);
        };
        match questions {
            [] => (base.saturating_add(2), base.saturating_add(2)),
            [question] => {
                let mut single = json!({ SINGLE_ANSWER_KEY: question.clone() });
                security.sanitize_request_data(&mut single);
                let size = octocode_engine::json_size::bytes(&single)
                    .map_or(usize::MAX, |bytes| base.saturating_add(bytes));
                (size, size)
            }
            _ => {
                let largest_raw_idx = questions
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, question)| {
                        octocode_engine::json_size::bytes(*question).unwrap_or(0)
                    })
                    .map_or(0, |(idx, _)| idx);
                let keyed: Map<String, Value> = questions
                    .iter()
                    .enumerate()
                    .map(|(index, question)| (batch_answer_key(index), question.clone()))
                    .collect();
                let mut all_questions = Value::Object(keyed);
                security.sanitize_request_data(&mut all_questions);
                let all = octocode_engine::json_size::bytes(&all_questions)
                    .map_or(usize::MAX, |bytes| base.saturating_add(bytes));
                let largest_key = batch_answer_key(largest_raw_idx);
                let single_obj = json!({
                    SINGLE_ANSWER_KEY: all_questions
                        .get(&largest_key)
                        .cloned()
                        .unwrap_or(Value::Null)
                });
                let one = octocode_engine::json_size::bytes(&single_obj)
                    .map_or(usize::MAX, |bytes| base.saturating_add(bytes));
                (all, one)
            }
        }
    }

    fn build_singles(
        &self,
        state: &Value,
        questions: &[Value],
        model: &str,
        assets_for: &dyn Fn(&Value) -> Option<Value>,
    ) -> Vec<Value> {
        let security = octocode_runtime_base::security::ContentSecurity::new();
        let mut sanitized_state = state.clone();
        security.sanitize_data(&mut sanitized_state);
        let total = questions.len();
        let mut state_slot = Some(sanitized_state);
        questions
            .iter()
            .enumerate()
            .map(|(idx, question)| {
                let mut keyed = json!({ SINGLE_ANSWER_KEY: question.clone() });
                security.sanitize_request_data(&mut keyed);
                let state_val = if idx + 1 == total {
                    state_slot.take().unwrap_or(Value::Null)
                } else {
                    state_slot.as_ref().cloned().unwrap_or(Value::Null)
                };
                let mut request = json!({"model": model, "state": state_val, "questions": keyed});
                if let Some(assets) = assets_for(question) {
                    request["assets"] = assets;
                }
                request
            })
            .collect()
    }

    fn read(&self, request: &Value, response: &Value) -> ProviderResponse {
        let usage = || {
            let tokens = |key: &str| response["usage"][key].as_u64();
            Some(ProviderUsage {
                input_tokens: tokens("input_tokens")?,
                output_tokens: tokens("output_tokens")?,
            })
        };
        let single = request["questions"]
            .as_object()
            .is_some_and(|questions| questions.contains_key(SINGLE_ANSWER_KEY));
        ProviderResponse {
            answers: if single {
                validate_wire(request, response)
                    .map(|()| vec![Ok(response["answers"][SINGLE_ANSWER_KEY].clone())])
            } else {
                batch_answers(request, response)
            },
            model: response["model"].as_str().map(str::to_owned),
            usage: usage(),
        }
    }

    fn models(&self, response: &Value) -> Result<Value, ProviderContractError> {
        // A local System One server (Ollama, or FreeLlama in front of it) lists models in the
        // OpenAI form, `{"data":[{"id":...}]}`, which names a model and nothing else; what it does
        // not report stays empty rather than guessed.
        if response.get("models").is_none()
            && let Some(data) = response.get("data").and_then(Value::as_array)
        {
            let models = data
                .iter()
                .map(|model| {
                    model
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.trim().is_empty())
                        .ok_or_else(|| invalid_response("data[].id must be a non-blank string"))
                        .and_then(|id| listed(id, "", ""))
                })
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(json!({ "models": models }));
        }
        let models = response
            .get("models")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid_response("response.models must be an array"))?;
        let models = models
            .iter()
            .map(|model| {
                // The vendor wire's field names; the listing's are the contract's.
                let field = |field: &str| {
                    model
                        .get(field)
                        .and_then(Value::as_str)
                        .ok_or_else(|| invalid_response(format!("model.{field} must be a string")))
                };
                let name = field("name")?;
                if name.trim().is_empty() {
                    return Err(invalid_response("model.name must be non-blank"));
                }
                listed(name, field("description")?, field("release_date")?)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({ "models": models }))
    }
}

/// One listed model as the output contract types it
/// (`ClasifyModelMetadata`): the field names are the generated type's, never
/// spelled here, so a contract rename reaches every listed model.
fn listed(
    name: &str,
    description: &str,
    release_date: &str,
) -> Result<Value, ProviderContractError> {
    wire_value(&octocode_contract_types::ClasifyModelMetadata {
        default: None,
        description: description.to_owned(),
        name: name.to_owned(),
        release_date: release_date.to_owned(),
    })
}

/// A listing value as JSON; a serialize failure fails the listing instead of
/// listing `null`.
fn wire_value<T: serde::Serialize>(value: &T) -> Result<Value, ProviderContractError> {
    serde_json::to_value(value).map_err(|error| {
        invalid_response(format!("model listing could not be serialized: {error}"))
    })
}

/// A batch response's answers, each validated on its own: global metadata
/// and unexpected answer keys fail the response; a missing or malformed
/// expected answer fails only its own question.
fn batch_answers(
    request: &Value,
    response: &Value,
) -> Result<Vec<Result<Value, ProviderContractError>>, ProviderContractError> {
    let questions = request
        .get("questions")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_request("request.questions must be an object"))?;
    let answers = response
        .get("answers")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_response("response.answers must be an object"))?;
    if answers.keys().any(|key| !questions.contains_key(key)) {
        return Err(invalid_response(
            "response contains an unexpected answer ID",
        ));
    }
    // The same validator checks global metadata once, then each keyed
    // answer. Projection omits state/assets, which response validation
    // does not read, so large input bodies are never cloned here.
    let mut projected = json!({"model":response["model"],"usage":response["usage"],"answers":{}});
    validate_wire(&json!({"questions":{}}), &projected)?;
    (0..questions.len())
        .map(|index| {
            let key = batch_answer_key(index);
            let question = questions
                .get(&key)
                .ok_or_else(|| invalid_request("batch question indexes must be contiguous"))?;
            projected["answers"] =
                json!({key.clone():answers.get(&key).cloned().unwrap_or(Value::Null)});
            let result = validate_wire(&json!({"questions":{key.clone():question}}), &projected)
                .map(|()| projected["answers"][&key].clone());
            Ok(result)
        })
        .collect()
}

/// The key of the question at `index` in a batch request and its response.
fn batch_answer_key(index: usize) -> String {
    format!("answer_{index}")
}

#[cfg(test)]
mod tests;
