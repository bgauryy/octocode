//! Canonicalize equivalent named schemas for signatures only. Split classes
//! until references to child classes no longer distinguish any two members.
use crate::simplify::extract_local_ref;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

fn rewrite(value: &mut Value, names: &HashMap<String, String>) {
    let Some(node) = value.as_object_mut() else {
        return;
    };
    for (key, child) in node.iter_mut() {
        match key.as_str() {
            "$ref" => {
                if let Some(name) = child.as_str().and_then(extract_local_ref)
                    && let Some(target) = names.get(&unescape(name))
                {
                    *child = Value::String(format!("#/$defs/{target}"));
                }
            }
            "default" | "examples" | "enum" | "const" => {}
            "properties" | "patternProperties" | "dependentSchemas" | "$defs" | "definitions" => {
                if let Some(map) = child.as_object_mut() {
                    for item in map.values_mut() {
                        rewrite(item, names);
                    }
                }
            }
            _ => {
                if let Some(list) = child.as_array_mut() {
                    for v in list {
                        rewrite(v, names);
                    }
                } else {
                    rewrite(child, names);
                }
            }
        }
    }
}

pub(crate) fn unescape(name: &str) -> String {
    name.replace("~1", "/").replace("~0", "~")
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'))
}
fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    chars
        .next()
        .map(|c| format!("{}{}", c.to_uppercase(), chars.as_str()))
        .unwrap_or_default()
}
fn first_field<'a>(node: &'a Value, target: &str, field: Option<&'a str>) -> Option<&'a str> {
    if let Some(name) = node
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(extract_local_ref)
    {
        return if unescape(name) == target {
            field
        } else {
            None
        };
    }
    if let Some(list) = node.as_array() {
        return list.iter().find_map(|v| first_field(v, target, field));
    }
    node.as_object()?
        .iter()
        .find_map(|(k, v)| match k.as_str() {
            "$defs" | "definitions" | "default" | "const" | "enum" | "examples" => None,
            "properties" | "patternProperties" | "dependentSchemas" => v
                .as_object()?
                .iter()
                .find_map(|(key, c)| first_field(c, target, Some(key))),
            _ => first_field(v, target, field),
        })
}

pub(crate) fn canonical(root: &Value) -> Option<Value> {
    let key = if root["$defs"].is_object() {
        "$defs"
    } else {
        "definitions"
    };
    let defs = root[key].as_object()?;
    let mut names: HashMap<_, _> = defs.keys().map(|k| (k.clone(), String::new())).collect();
    let mut count = 1;
    loop {
        let mut classes = HashMap::new();
        let mut next = HashMap::new();
        for (name, item) in defs {
            let mut shape = item.clone();
            rewrite(&mut shape, &names);
            let rep = classes.entry(shape).or_insert_with(|| name.clone());
            next.insert(name.clone(), rep.clone());
        }
        names = next;
        if classes.len() <= count {
            break;
        }
        count = classes.len();
    }
    let mut taken: HashSet<_> = defs.keys().filter(|k| identifier(k)).cloned().collect();
    let mut normalized = Map::new();
    let mut labels = HashMap::new();
    for (name, item) in defs {
        if &names[name] != name {
            continue;
        }
        let mut label = name.clone();
        if !identifier(name) {
            let keys = item["properties"]
                .as_object()
                .filter(|p| (1..=3).contains(&p.len()))
                .map(|p| p.keys().map(|k| capitalize(k)).collect::<String>());
            let field = first_field(root, name, None).map(capitalize);
            let fallback = format!(
                "T{}",
                name.replace(|c: char| !c.is_ascii_alphanumeric() && c != '$', "_")
            );
            label = [keys, field]
                .into_iter()
                .flatten()
                .find(|n| identifier(n) && !taken.contains(n))
                .unwrap_or(fallback);
            while taken.contains(&label) {
                label.push('_');
            }
            taken.insert(label.clone());
        }
        normalized.insert(label.clone(), item.clone());
        labels.insert(name.clone(), label);
    }
    for name in names.values_mut() {
        *name = labels[name].clone();
    }
    if names.iter().all(|(k, v)| k == v) {
        return None;
    }
    let mut out = root.clone();
    out[key] = Value::Object(normalized);
    rewrite(&mut out, &names);
    Some(out)
}
