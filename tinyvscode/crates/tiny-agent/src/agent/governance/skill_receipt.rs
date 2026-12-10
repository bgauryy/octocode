//! Skill contents belong to the approved turn. Restore older journals with the same scope.
use serde_json::{Value, json};
use std::collections::BTreeMap;

const PRIOR_NOTE: &str = "Read again for the current contents.";
const DELIVERY_NOTE: &str = "The contents were available in the original approved turn and are omitted from this replay. Reading current contents requires fresh approval.";

fn receipt_fields(name: &str) -> &[(&'static str, &'static str)] {
    match name {
        "activate_skill" => &[("instructions", "sha256")],
        "read_skill_file" => &[("data", "page_sha256")],
        "skill" => &[("instructions", "sha256"), ("data", "page_sha256")],
        _ => &[],
    }
}

pub(in crate::agent) fn strip(name: &str, result: &mut Value) -> bool {
    if name == "mcp"
        && result["_envelope"]["source"]
            .as_str()
            .is_some_and(|source| source.starts_with("skill:"))
    {
        return result
            .as_object_mut()
            .is_some_and(|fields| fields.remove("untrustedContent").is_some());
    }
    receipt_fields(name)
        .iter()
        .fold(false, |changed, &(body, digest)| {
            strip_body(body, digest, result) | changed
        })
}

fn strip_body(body: &str, digest: &str, result: &mut Value) -> bool {
    if result["isError"] == true {
        return false;
    }
    let Some(blocks) = result.get_mut("content").and_then(Value::as_array_mut) else {
        return false;
    };
    let mut changed = false;
    for block in blocks {
        let Some(mut receipt) = block["text"]
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
        else {
            continue;
        };
        let Some(fields) = receipt.as_object_mut() else {
            continue;
        };
        let original = fields.remove(body);
        let prior_delivery = original.is_none()
            && !fields.contains_key("contentDelivered")
            && fields.get("note").and_then(Value::as_str) == Some(PRIOR_NOTE)
            && ["id", "path"].iter().all(|key| {
                fields
                    .get(*key)
                    .and_then(Value::as_str)
                    .is_some_and(|text| !text.is_empty())
            })
            && fields
                .get(digest)
                .and_then(Value::as_str)
                .is_some_and(|hash| {
                    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                });
        if prior_delivery || original.as_ref().is_some_and(Value::is_string) {
            fields.insert("contentDelivered".into(), json!(true));
            fields.insert("note".into(), json!(DELIVERY_NOTE));
        }
        if original.is_some() || prior_delivery {
            block["text"] = json!(receipt.to_string());
            changed = true;
        }
    }
    changed
}

fn restore_text(active: &BTreeMap<String, String>, id: Option<&str>, text: &mut Value) {
    if let Some(name) = id.and_then(|id| active.get(id))
        && let Some(mut result) = text
            .as_str()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
        && strip(name, &mut result)
    {
        *text = json!(result.to_string());
    }
}

pub(in crate::agent) fn restore(rows: &mut [Value]) {
    let mut active = BTreeMap::new();
    for row in rows {
        if row["role"] == "assistant" {
            active.clear();
            let content = row["content"].as_array().into_iter().flatten();
            // A Responses round's calls are `function_call` items named by their `call_id`.
            let output = row["output"].as_array().into_iter().flatten();
            for call in row["tool_calls"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(content.filter(|v| v["type"] == "tool_use"))
                .chain(output.filter(|v| v["type"] == "function_call"))
            {
                let name = call
                    .pointer("/function/name")
                    .unwrap_or(&call["name"])
                    .as_str();
                if let (Some(name), Some(id)) = (
                    name.filter(|n| !receipt_fields(n).is_empty() || *n == "mcp"),
                    call["call_id"].as_str().or_else(|| call["id"].as_str()),
                ) {
                    active.insert(id.to_owned(), name.to_owned());
                }
            }
        } else if row["type"] == "function_call_output" && !active.is_empty() {
            let id = row["call_id"].as_str().map(str::to_owned);
            match row.get_mut("output") {
                Some(Value::Array(parts)) => {
                    for part in parts.iter_mut().filter(|p| p["type"] == "input_text") {
                        restore_text(&active, id.as_deref(), &mut part["text"]);
                    }
                }
                Some(text) => restore_text(&active, id.as_deref(), text),
                None => {}
            }
        } else if row["role"] == "tool" && !active.is_empty() {
            let id = row["tool_call_id"].as_str().map(str::to_owned);
            if let Some(content) = row.get_mut("content") {
                restore_text(&active, id.as_deref(), content);
            }
        } else if row["role"] == "user" {
            if !active.is_empty()
                && let Some(parts) = row.get_mut("content").and_then(Value::as_array_mut)
            {
                for part in parts
                    .iter_mut()
                    .filter(|p| p["type"] == "tool_result" && p["is_error"] != true)
                {
                    let id = part["tool_use_id"].as_str().map(str::to_owned);
                    restore_text(&active, id.as_deref(), &mut part["content"]);
                }
            }
            if let Some(parts) = row.get_mut("parts").and_then(Value::as_array_mut) {
                for part in parts {
                    if let Some(response) = part.get_mut("functionResponse")
                        && let Some(name) = response["name"]
                            .as_str()
                            .filter(|n| !receipt_fields(n).is_empty() || *n == "mcp")
                            .map(str::to_owned)
                        && let Some(result) = response.pointer_mut("/response/result")
                    {
                        strip(&name, result);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Wire;

    fn rows(wire: Wire, name: &str, output: &Value) -> Vec<Value> {
        let call = json!({"id":"c","type":"function","function":{"name":name,"arguments":"{}"}});
        let assistant = match wire {
            Wire::OpenAiChat => json!({"role":"assistant","tool_calls":[call]}),
            Wire::OpenAiResponses => json!({"role":"assistant","output":[
                {"type":"function_call","id":"fc_c","call_id":"c","name":name,"arguments":"{}"}]}),
            Wire::AnthropicMessages { .. } => {
                json!({"role":"assistant","content":[{"type":"tool_use","name":name,"id":"c"}]})
            }
            Wire::GeminiGenerateContent => {
                json!({"role":"model","parts":[{"functionCall":{"name":name,"id":"c"}}]})
            }
        };
        let results = wire.results(&assistant, &[(call, output.clone())]);
        std::iter::once(assistant).chain(results).collect()
    }

    fn result(receipt: &Value, is_error: bool) -> Value {
        json!({"content":[{"type":"text","text":receipt.to_string()}],"isError":is_error})
    }

    #[test]
    fn replay_identifies_original_delivery_on_each_wire() {
        for wire in [
            Wire::OpenAiChat,
            Wire::OpenAiResponses,
            Wire::AnthropicMessages {
                adaptive_thinking: true,
            },
            Wire::GeminiGenerateContent,
        ] {
            for (tool, body, digest) in [
                ("activate_skill", "instructions", "sha256"),
                ("read_skill_file", "data", "page_sha256"),
                ("skill", "instructions", "sha256"),
                ("skill", "data", "page_sha256"),
            ] {
                let prior = json!({"id":"workspace/qa","path":"fixture.md",digest:hex::encode([0xab; 32]),"note":"Read again for the current contents."});
                let mut raw = prior.clone();
                raw.as_object_mut().unwrap().remove("note");
                raw[body] = json!("turn-only-bytes");
                let mut live = result(&raw, false);
                assert!(strip(tool, &mut live));
                let expected = json!({"id":"workspace/qa","path":"fixture.md",digest:prior[digest],"contentDelivered":true,"note":"The contents were available in the original approved turn and are omitted from this replay. Reading current contents requires fresh approval."});
                assert_eq!(live, result(&expected, false));

                for receipt in [&raw, &prior] {
                    let mut replay = rows(wire, tool, &result(receipt, false));
                    restore(&mut replay);
                    assert_eq!(replay, rows(wire, tool, &result(&expected, false)));
                    let once = replay.clone();
                    restore(&mut replay);
                    assert_eq!(replay, once);
                }

                for (name, receipt, is_error) in [
                    (tool, prior.clone(), true),
                    (tool, json!({"error":"denied"}), true),
                    (tool, json!({"note":prior["note"]}), false),
                    ("read", prior.clone(), false),
                ] {
                    let before = rows(wire, name, &result(&receipt, is_error));
                    let mut replay = before.clone();
                    restore(&mut replay);
                    assert_eq!(replay, before);
                }
            }
        }
    }

    #[test]
    fn legacy_journal_restores_receipts_on_each_wire_without_touching_other_tools() {
        for wire in [
            Wire::OpenAiChat,
            Wire::OpenAiResponses,
            Wire::AnthropicMessages {
                adaptive_thinking: true,
            },
            Wire::GeminiGenerateContent,
        ] {
            for (name, field) in [
                ("activate_skill", "instructions"),
                ("read_skill_file", "data"),
                ("read", "data"),
            ] {
                let output = json!({"content":[{"type":"text","text":json!({"id":"workspace/qa","sha256":"revision",field:"turn-only-bytes"}).to_string()}]});
                let mut rows = rows(wire, name, &output);
                assert!(json!(rows).to_string().contains("turn-only-bytes"));
                restore(&mut rows);
                assert_eq!(
                    json!(rows).to_string().contains("turn-only-bytes"),
                    name == "read"
                );
                assert!(json!(rows).to_string().contains("revision"));
                let once = rows.clone();
                restore(&mut rows);
                assert_eq!(once, rows);
            }
        }
    }
}
