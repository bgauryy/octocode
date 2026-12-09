//! Record each confirmed result before another tool can run. A surviving partial batch must
//! still have a legal response for each provider call, including those without a known outcome.
use super::{Catalog, Value, display};
use crate::direct::{RoundWriter, Wire, envelope::attach_tool_envelope, tool_wire::Batch};
use anyhow::Result;

fn stamp_envelopes(catalog: &Catalog, results: &mut [(Value, Value)]) {
    for (call, result) in results {
        let id = call["id"].as_str().unwrap_or_default();
        let name = call["function"]["name"].as_str().unwrap_or_default();
        let arguments = call["function"]["arguments"]
            .as_str()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok());
        let mcp = (name == "mcp")
            .then_some(arguments.as_ref())
            .flatten()
            .filter(|args| args["type"] == "call");
        let resolved = mcp.and_then(|args| catalog.resolve_mcp(args).ok());
        let route = resolved.unwrap_or(name);
        let public = resolved
            .and(mcp)
            .and_then(|args| args["tool"].as_str())
            .unwrap_or(name);
        attach_tool_envelope(result, id, public, catalog.tool_origin(route));
    }
}

pub(super) fn persist(
    writer: &RoundWriter,
    wire: Wire,
    batch: &Batch,
    results: &[(Value, Value)],
    catalog: &Catalog,
) -> Result<()> {
    let mut recorded = results.to_vec();
    for call in &batch.calls[results.len()..] {
        recorded.push((call.clone(), crate::tools::error_result("No result was recorded before the turn was interrupted. Verify workspace state before repeating this action.")));
    }
    stamp_envelopes(catalog, &mut recorded);
    display::omit_skill_bodies(&mut recorded);
    let mut rows = vec![batch.assistant.clone()];
    rows.extend(wire.results(&batch.assistant, &recorded));
    writer(rows, results.len() == batch.calls.len())
}

pub(super) fn finish(
    wire: Wire,
    body: &mut Value,
    assistant: Value,
    mut results: Vec<(Value, Value)>,
    catalog: &Catalog,
    exchange: Option<&mut Vec<Value>>,
) {
    stamp_envelopes(catalog, &mut results);
    let feedback = wire.results(&assistant, &results);
    let rows = body[wire.rows_key()]
        .as_array_mut()
        .expect("provider messages array");
    rows.push(assistant.clone());
    rows.extend(feedback.iter().cloned());
    if let Some(exchange) = exchange {
        let recorded = if display::omit_skill_bodies(&mut results) {
            wire.results(&assistant, &results)
        } else {
            feedback
        };
        exchange.push(assistant);
        exchange.extend(recorded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn an_unknown_mcp_tool_cannot_inherit_core_tool_authority() {
        let call = json!({"id":"mcp","function":{"name":"mcp","arguments":json!({"type":"call","server":"invalid","tool":"ask"}).to_string()}});
        let mut results = [(call, crate::tools::error_result("Unknown MCP tool"))];
        stamp_envelopes(&Catalog::default(), &mut results);
        assert_eq!(results[0].1["_envelope"]["level"], "untrusted");
        assert_eq!(results[0].1["_envelope"]["source"], "workspace:mcp");
    }

    #[test]
    fn interrupted_batch_keeps_each_wire_pair_and_replaces_only_unknown_results() {
        for wire in [
            Wire::OpenAiChat,
            Wire::AnthropicMessages {
                adaptive_thinking: false,
            },
            Wire::GeminiGenerateContent,
        ] {
            let calls = vec![
                json!({"type":"function", "id":"one","function":{"name":"read","arguments":"{}"}}),
                json!({"type":"function", "id":"two","function":{"name":"edit","arguments":"{}"}}),
            ];
            let assistant = match wire {
                Wire::OpenAiChat => json!({"role":"assistant","tool_calls":calls}),
                Wire::AnthropicMessages { .. } => {
                    json!({"role":"assistant","content":[{"type":"tool_use","id":"one","name":"read","input":{}},{"type":"tool_use","id":"two","name":"edit","input":{}}]})
                }
                Wire::GeminiGenerateContent => {
                    json!({"role":"model","parts":[{"functionCall":{"id":"one","name":"read","args":{}}},{"thoughtSignature":"preserve","functionCall":{"id":"two","name":"edit","args":{}}}]})
                }
            };
            let batch = Batch { assistant, calls };
            let saved = Arc::new(Mutex::new(Vec::new()));
            let sink = Arc::clone(&saved);
            let writer: RoundWriter = Arc::new(move |rows, complete| {
                sink.lock().unwrap().push((rows, complete));
                Ok(())
            });
            let mut results = vec![(batch.calls[0].clone(), json!({"text":"confirmed-output"}))];
            let catalog = Catalog::default();
            persist(&writer, wire, &batch, &results, &catalog).unwrap();
            results.push((batch.calls[1].clone(), json!({"text":"second-output"})));
            persist(&writer, wire, &batch, &results, &catalog).unwrap();
            let saved = saved.lock().unwrap();
            for (index, (rows, complete)) in saved.iter().enumerate() {
                assert_eq!(rows[0], batch.assistant);
                assert_eq!(*complete, index == 1);
                let data = json!(&rows[1..]).to_string();
                assert_eq!(data.matches("confirmed-output").count(), 1);
                assert_eq!(data.contains("No result was recorded"), index == 0);
                assert_eq!(data.contains("second-output"), index == 1);
            }
        }
    }
}
