use serde_json::Value;

pub(crate) fn preserve(root: &Value) -> Value {
    let mut out = root.clone();
    let text = root.to_string();
    if !["\"$ref\":", "\"$dynamicRef\":", "\"$recursiveRef\":"]
        .iter()
        .any(|needle| text.contains(needle))
    {
        visit(&mut out);
    }
    out
}

fn visit(value: &mut Value) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    for (k, child) in obj.iter_mut() {
        match k.as_str() {
            "properties" | "patternProperties" | "dependentSchemas" | "$defs" | "definitions" => {
                if let Some(map) = child.as_object_mut() {
                    map.values_mut().for_each(visit);
                }
            }
            "items"
            | "prefixItems"
            | "allOf"
            | "oneOf"
            | "anyOf"
            | "additionalItems"
            | "additionalProperties"
            | "contains"
            | "not"
            | "if"
            | "then"
            | "else" => {
                if let Some(list) = child.as_array_mut() {
                    list.iter_mut().for_each(visit);
                } else {
                    visit(child);
                }
            }
            _ => {}
        }
    }
    if obj
        .get("propertyNames")
        .is_some_and(|n| n["type"] == "string" && n.as_object().is_some_and(|m| m.len() == 1))
    {
        obj.shift_remove("propertyNames");
    }
    if !obj.contains_key("type")
        && let Some(branches) = obj.get("anyOf").and_then(Value::as_array)
        && !branches.is_empty()
        && branches
            .iter()
            .all(|b| b["type"].is_string() && b.as_object().is_some_and(|m| m.len() == 1))
    {
        let mut types = Vec::new();
        for b in branches {
            if !types.contains(&b["type"]) {
                types.push(b["type"].clone());
            }
        }
        obj.shift_remove("anyOf");
        obj.insert("type".into(), Value::Array(types));
    }
}
