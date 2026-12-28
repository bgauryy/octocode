//! Share the question only for a complete set of named preview captures.
//! The caller supplies sanitized output, never the provider's request.
use serde_json::{Map, Value};

#[cfg(test)]
mod tests;

pub(super) fn project(data: &mut Map<String, Value>) {
    let Some(selection) = data
        .get_mut("preview")
        .and_then(|preview| preview.get_mut("selection"))
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    let Some(question) = common_question(selection).map(str::to_owned) else {
        return;
    };
    if let Some(Value::Object(captures)) = selection.get_mut("captured") {
        for fields in captures.values_mut().filter_map(Value::as_object_mut) {
            fields.shift_remove("question");
        }
        let mut shared = Map::new();
        shared.insert("question".into(), Value::String(question));
        selection.insert("shared".into(), Value::Object(shared));
    }
}

fn common_question(selection: &Map<String, Value>) -> Option<&str> {
    let resources = selection.get("resources")?.as_object()?;
    let captures = selection.get("captured")?.as_object()?;
    if selection.contains_key("shared") || resources.len() < 2 || resources.len() != captures.len()
    {
        return None;
    }
    let question = captures.values().next()?.get("question")?.as_str()?;
    // Charge the full wrapper against repeated text alone, ignoring saved keys.
    if question.trim().is_empty()
        || question.len() * (captures.len() - 1) <= r#","shared":{"question":""}"#.len()
    {
        return None;
    }
    for (key, resource) in resources {
        let capture = captures.get(key)?.as_object()?;
        if resource.as_object().is_none_or(Map::is_empty)
            || capture.len() != 3
            || !capture.get("context")?.is_string()
            || !capture.get("content")?.is_object()
            || capture.get("question")?.as_str()? != question
        {
            return None;
        }
    }
    Some(question)
}
