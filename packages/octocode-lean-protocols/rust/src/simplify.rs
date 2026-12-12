use crate::options::{SimplifyMode, SimplifyOptions};
use crate::references::unescape;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

const SAFE_INT_MIN: i64 = -9_007_199_254_740_991;
const SAFE_INT_MAX: i64 = 9_007_199_254_740_991;

// Exact matches only. See scripts/update-zod-patterns.mjs.
static BUILTINS: std::sync::LazyLock<HashMap<String, String>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("zod-patterns.json")).unwrap_or_default()
});

fn default_bound(obj: &Map<String, Value>, key: &str, v: &Value) -> bool {
    let lower = key == "minimum";
    match obj.get("type").and_then(Value::as_str) {
        Some("integer") => {
            v.as_f64() == Some(if lower { SAFE_INT_MIN } else { SAFE_INT_MAX } as f64)
        }
        Some("number") => v.as_f64() == Some(if lower { -f64::MAX } else { f64::MAX }),
        _ => false,
    }
}

pub(crate) fn patterns(obj: &Map<String, Value>) -> (Vec<String>, Vec<String>) {
    let mut formats: Vec<String> = obj
        .get("format")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .into_iter()
        .collect();
    let mut regexes = Vec::new();
    for pat in obj
        .get("pattern")
        .into_iter()
        .chain(
            obj.get("allOf")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|p| p.get("pattern")),
        )
        .filter_map(Value::as_str)
    {
        if let Some(f) = BUILTINS.get(pat) {
            if !formats.contains(f) {
                formats.push(f.clone());
            }
        } else if !regexes.iter().any(|s| s == pat) {
            regexes.push(pat.to_owned());
        }
    }
    (formats, regexes)
}

fn hint_group(obj: &Map<String, Value>) -> bool {
    obj.get("type")
        .and_then(Value::as_str)
        .is_some_and(|t| t != "object")
        && obj
            .get("allOf")
            .and_then(Value::as_array)
            .is_some_and(|parts| {
                parts.iter().all(|p| {
                    p.as_object().is_some_and(|m| {
                        m.keys().all(|k| {
                            matches!(
                                k.as_str(),
                                "format"
                                    | "pattern"
                                    | "minLength"
                                    | "maxLength"
                                    | "minimum"
                                    | "maximum"
                                    | "exclusiveMinimum"
                                    | "exclusiveMaximum"
                                    | "multipleOf"
                                    | "minItems"
                                    | "maxItems"
                                    | "default"
                                    | "rule"
                                    | "rules"
                            )
                        })
                    })
                })
            })
}

pub(crate) fn extract_local_ref(r: &str) -> Option<&str> {
    r.strip_prefix("#/$defs/")
        .or_else(|| r.strip_prefix("#/definitions/"))
}

pub(crate) fn extract_rules(obj: &Map<String, Value>) -> Vec<String> {
    let mut rules = Vec::new();
    if let Some(r) = obj.get("rule").and_then(Value::as_str).map(str::trim)
        && !r.is_empty()
    {
        rules.push(r.to_owned());
    }
    if let Some(arr) = obj.get("rules").and_then(Value::as_array) {
        for item in arr {
            if let Some(r) = item.as_str().map(str::trim)
                && !r.is_empty()
            {
                rules.push(r.to_owned());
            }
        }
    }
    rules
}

fn join_description_with_hints(base_desc: &str, hints: &[String]) -> String {
    if hints.is_empty() {
        return base_desc.to_owned();
    }
    let formatted = if !base_desc.is_empty()
        && hints.len() == 1
        && hints[0].starts_with('(')
        && hints[0].ends_with(')')
    {
        format!("range:{}", hints[0])
    } else {
        hints.join(", ")
    };
    if base_desc.is_empty() {
        formatted
    } else {
        format!("{base_desc} ({formatted})")
    }
}

fn count_refs(node: &Value, counts: &mut HashMap<String, usize>) {
    match node {
        Value::Array(items) => {
            for item in items {
                count_refs(item, counts);
            }
        }
        Value::Object(map) => {
            if let Some(r) = map.get("$ref").and_then(Value::as_str)
                && let Some(name) = extract_local_ref(r)
            {
                *counts.entry(unescape(name)).or_insert(0) += 1;
            }
            for (k, v) in map {
                if k == "$defs" || k == "definitions" {
                    continue;
                }
                count_refs(v, counts);
            }
        }
        _ => {}
    }
}

fn detect_cycles(
    name: &str,
    defs: &Map<String, Value>,
    visiting: &mut HashSet<String>,
    visited: &mut HashSet<String>,
    recursive: &mut HashSet<String>,
) {
    if visited.contains(name) {
        return;
    }
    visiting.insert(name.to_owned());
    if let Some(def_node) = defs.get(name) {
        let mut refs = HashMap::new();
        count_refs(def_node, &mut refs);
        for target in refs.keys() {
            if visiting.contains(target) {
                recursive.insert(target.clone());
                recursive.insert(name.to_owned());
            } else if defs.contains_key(target) {
                detect_cycles(target, defs, visiting, visited, recursive);
            }
        }
    }
    visiting.remove(name);
    visited.insert(name.to_owned());
}

use crate::stringify_schema as compact_value;

/// One side of a range, and whether it is exclusive: with both an inclusive and an exclusive
/// bound, the stricter one holds (`tighter(exclusive, inclusive)`).
fn strictest<'a>(
    inclusive: Option<&'a Value>,
    exclusive: Option<&'a Value>,
    tighter: fn(&f64, &f64) -> bool,
) -> Option<(&'a Value, bool)> {
    let exclusive = exclusive.filter(|value| value.is_number());
    let holds = match (
        inclusive.and_then(Value::as_f64),
        exclusive.and_then(Value::as_f64),
    ) {
        (Some(inclusive), Some(exclusive)) => tighter(&exclusive, &inclusive),
        (None, Some(_)) => true,
        _ => false,
    };
    if holds {
        exclusive.map(|value| (value, true))
    } else {
        inclusive.map(|value| (value, false))
    }
}

/// A number's stated bounds: `[1..50]` (or `(0..1)` exclusive) when both sides are stated, and
/// `≥1`, `>0`, `≤100` or `<5` when one is. A side the schema leaves out is no claim, so it is
/// never written as `-inf`, `inf` or `0`: a published schema may omit a bound its validator keeps.
fn format_range(min: Option<&Value>, max: Option<&Value>, ex_min: bool, ex_max: bool) -> String {
    match (min, max) {
        (Some(lo), Some(hi)) => {
            let lb = if ex_min { '(' } else { '[' };
            let rb = if ex_max { ')' } else { ']' };
            format!("{lb}{}..{}{rb}", compact_value(lo), compact_value(hi))
        }
        (Some(lo), None) => format!("{}{}", if ex_min { ">" } else { "≥" }, compact_value(lo)),
        (None, Some(hi)) => format!("{}{}", if ex_max { "<" } else { "≤" }, compact_value(hi)),
        (None, None) => String::new(),
    }
}

/// A count's stated bounds: `a..b`, `a` when equal, and `≥a` or `≤b` when one side is stated.
pub(crate) fn format_count_bounds(
    prefix: &str,
    min: Option<u64>,
    max: Option<u64>,
) -> Option<String> {
    match (min, max) {
        (None, None) => None,
        (Some(lo), Some(hi)) if lo == hi => Some(format!("{prefix}:{lo}")),
        (Some(lo), Some(hi)) => Some(format!("{prefix}:{lo}..{hi}")),
        (Some(lo), None) => Some(format!("{prefix}:≥{lo}")),
        (None, Some(hi)) => Some(format!("{prefix}:≤{hi}")),
    }
}

pub(crate) fn numeric_bounds(obj: &Map<String, Value>) -> String {
    let min = strictest(
        obj.get("minimum")
            .filter(|v| !default_bound(obj, "minimum", v)),
        obj.get("exclusiveMinimum"),
        f64::ge,
    );
    let max = strictest(
        obj.get("maximum")
            .filter(|v| !default_bound(obj, "maximum", v)),
        obj.get("exclusiveMaximum"),
        f64::le,
    );
    if min.is_some() || max.is_some() {
        let (min_value, min_open) = min.unzip();
        let (max_value, max_open) = max.unzip();
        return format_range(
            min_value,
            max_value,
            min_open == Some(true),
            max_open == Some(true),
        );
    }

    String::new()
}

// Merge only independent object fields. Conflicting keys and other constraints
// stay under allOf so neither operand can overwrite the other.
fn merge_objects(obj: &Map<String, Value>, preserve_strict: bool) -> Option<Value> {
    let parts = obj.get("allOf")?.as_array()?;
    if parts.is_empty()
        || obj.get("type").is_some_and(|v| v != "object")
        || obj.keys().any(|k| {
            !matches!(
                k.as_str(),
                "allOf"
                    | "type"
                    | "description"
                    | "rule"
                    | "rules"
                    | "$schema"
                    | "$defs"
                    | "definitions"
                    | "title"
            )
        })
    {
        return None;
    }
    let mut props = Map::new();
    let mut required = Vec::new();
    for part in parts {
        let m = part.as_object()?;
        if part["type"] != "object"
            || m.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "type" | "properties" | "required" | "additionalProperties"
                )
            })
            || m.get("additionalProperties")
                .is_some_and(|v| v != true && (v != false || preserve_strict))
        {
            return None;
        }
        for (k, v) in part["properties"].as_object()? {
            if props.insert(k.clone(), v.clone()).is_some() {
                return None;
            }
        }
        for name in part["required"].as_array().into_iter().flatten() {
            if !required.contains(name) {
                required.push(name.clone());
            }
        }
    }
    let mut merged = obj.clone();
    merged.shift_remove("allOf");
    merged.insert("type".into(), Value::String("object".into()));
    merged.insert("properties".into(), Value::Object(props));
    if !required.is_empty() {
        merged.insert("required".into(), Value::Array(required));
    }
    Some(Value::Object(merged))
}

fn is_null_branch(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|m| m.len() == 1 && m.get("type").and_then(Value::as_str) == Some("null"))
}

fn append_null_to_enum(map: &mut Map<String, Value>) {
    if let Some(Value::Array(enum_vals)) = map.get_mut("enum")
        && !enum_vals.contains(&Value::Null)
    {
        enum_vals.push(Value::Null);
    }
}

fn widen_nullable(node: Value) -> Value {
    let Value::Object(mut map) = node else {
        return if node == false {
            serde_json::json!({"type":"null"})
        } else {
            node
        };
    };
    if map.get("const").is_some_and(|v| !v.is_null())
        && let Some(v) = map.shift_remove("const")
    {
        map.insert("enum".into(), Value::Array(vec![v, Value::Null]));
    }
    if let Some(t) = map.get("type").cloned() {
        match t {
            Value::String(s) if s != "null" => {
                map.insert(
                    "type".into(),
                    Value::Array(vec![Value::String(s), Value::String("null".into())]),
                );
                append_null_to_enum(&mut map);
                return Value::Object(map);
            }
            Value::Array(mut arr) => {
                if !arr.iter().any(|x| x.as_str() == Some("null")) {
                    arr.push(Value::String("null".into()));
                    append_null_to_enum(&mut map);
                }
                map.insert("type".into(), Value::Array(arr));
                return Value::Object(map);
            }
            _ => return Value::Object(map),
        }
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(Value::Array(branches)) = map.get_mut(key) {
            if !branches.iter().any(|b| b["type"] == "null") {
                branches.push(serde_json::json!({"type":"null"}));
            }
            return Value::Object(map);
        }
    }
    serde_json::json!({"anyOf":[map,{"type":"null"}]})
}

pub(crate) struct DiscBranch<'a> {
    pub(crate) tag: Value,
    pub(crate) schema: &'a Value,
}

fn json_scalar_type(v: &Value) -> Option<&'static str> {
    match v {
        Value::String(_) => Some("string"),
        Value::Number(_) => Some("number"),
        Value::Bool(_) => Some("boolean"),
        _ => None,
    }
}

pub(crate) fn detect_discriminated_union(
    branches: &[Value],
) -> Option<(String, Vec<DiscBranch<'_>>)> {
    if branches.len() < 2 {
        return None;
    }
    let first_props = branches[0].as_object()?.get("properties")?.as_object()?;
    for key in first_props.keys() {
        let mut extracted = Vec::with_capacity(branches.len());
        let mut seen_tags = HashSet::new();
        let mut valid = true;

        for branch in branches {
            let Some(props) = branch
                .as_object()
                .and_then(|b| b.get("properties"))
                .and_then(Value::as_object)
            else {
                valid = false;
                break;
            };
            let Some(prop_schema) = props.get(key).and_then(Value::as_object) else {
                valid = false;
                break;
            };

            let tag_opt = prop_schema.get("const").cloned().or_else(|| {
                let arr = prop_schema.get("enum")?.as_array()?;
                (arr.len() == 1).then(|| arr[0].clone())
            });
            let Some(tag) = tag_opt else {
                valid = false;
                break;
            };
            let Some(kind) = json_scalar_type(&tag) else {
                valid = false;
                break;
            };
            let tag_key = format!("{kind}:{}", compact_value(&tag));
            if !seen_tags.insert(tag_key) {
                valid = false;
                break;
            }
            extracted.push(DiscBranch {
                tag,
                schema: branch,
            });
        }

        if valid && extracted.len() == branches.len() {
            return Some((key.clone(), extracted));
        }
    }
    None
}

fn summarize_branch_fields(branch: &Value, disc_key: &str) -> String {
    let Some(obj) = branch.as_object() else {
        return "{}".to_owned();
    };
    let Some(props) = obj.get("properties").and_then(Value::as_object) else {
        return "{}".to_owned();
    };
    let req: HashSet<&str> = obj
        .get("required")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut parts = Vec::new();
    for (k, v) in props {
        if k == disc_key {
            continue;
        }
        let opt = if req.contains(k.as_str()) { "" } else { "?" };
        let ty = v
            .as_object()
            .and_then(|m| m.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("any");
        parts.push(format!("{k}{opt}:{ty}"));
    }
    format!("{{{}}}", parts.join(", "))
}

fn merge_colliding_flat_property(existing: &Value, incoming: &Value) -> Value {
    fn to_types(v: &Value) -> Option<Vec<String>> {
        let obj = v.as_object()?;
        match obj.get("type")? {
            Value::String(s) => Some(vec![s.clone()]),
            Value::Array(arr) => arr.iter().map(|x| x.as_str().map(str::to_owned)).collect(),
            _ => None,
        }
    }

    let (Some(ex_types), Some(in_types)) = (to_types(existing), to_types(incoming)) else {
        return if existing == incoming {
            existing.clone()
        } else {
            Value::Object(Map::new())
        };
    };

    let mut merged = ex_types;
    for t in in_types {
        if !merged.contains(&t) {
            merged.push(t);
        }
    }
    if merged.len() == 1
        && existing
            .as_object()
            .and_then(|m| m.get("type"))
            .and_then(Value::as_str)
            == Some(merged[0].as_str())
    {
        return existing.clone();
    }

    let mut next = Map::new();
    let ty_val = if merged.len() == 1 {
        Value::String(merged.remove(0))
    } else {
        Value::Array(merged.into_iter().map(Value::String).collect())
    };
    next.insert("type".into(), ty_val);
    if let Some(desc) = existing
        .as_object()
        .and_then(|m| m.get("description"))
        .and_then(Value::as_str)
    {
        next.insert("description".into(), Value::String(desc.to_owned()));
    }
    Value::Object(next)
}

struct Walker<'a> {
    defs: &'a Map<String, Value>,
    defs_key: &'static str,
    hoisted: HashSet<String>,
    rename_map: BTreeMap<String, String>,
    used_hoisted: Vec<String>,
    is_strict: bool,
    preserve_strict: bool,
    flatten_discriminated: bool,
    fold_bounds: bool,
}

impl<'a> Walker<'a> {
    fn collect_hints(obj: &Map<String, Value>) -> Vec<String> {
        let mut hints = Vec::new();
        let (formats, regexes) = patterns(obj);
        hints.extend(formats.iter().map(|f| format!("fmt:{f}")));
        hints.extend(regexes.iter().map(|p| format!("regex:/{p}/")));

        let min_len = obj.get("minLength").and_then(Value::as_u64);
        let max_len = obj.get("maxLength").and_then(Value::as_u64);
        if let Some(len_hint) = format_count_bounds("len", min_len, max_len) {
            hints.push(len_hint);
        }

        let range = numeric_bounds(obj);
        if !range.is_empty() {
            hints.push(range);
        }

        if let Some(step) = obj.get("multipleOf")
            && step.is_number()
        {
            hints.push(format!("step:{}", compact_value(step)));
        }

        let min_items = obj.get("minItems").and_then(Value::as_u64);
        let max_items = obj.get("maxItems").and_then(Value::as_u64);
        if let Some(items_hint) = format_count_bounds("items", min_items, max_items) {
            hints.push(items_hint);
        }

        if let Some(def_val) = obj.get("default") {
            hints.push(format!("default:{}", compact_value(def_val)));
        }

        for rule in extract_rules(obj) {
            hints.push(format!("rule:{rule}"));
        }

        if hint_group(obj)
            && let Some(parts) = obj.get("allOf").and_then(Value::as_array)
        {
            for part in parts {
                if let Some(mut rest) = part.as_object().cloned() {
                    rest.shift_remove("pattern");
                    hints.extend(Self::collect_hints(&rest));
                }
            }
        }
        hints
    }

    fn walk(&mut self, node: &Value, seen_refs: &mut HashSet<String>) -> Value {
        let Value::Object(obj) = node else {
            return node.clone();
        };

        // 1. Handle local `$ref`
        if let Some(r) = obj.get("$ref").and_then(Value::as_str)
            && let Some(encoded) = extract_local_ref(r)
            && let Some((ref_name, target)) = self.defs.get_key_value(&unescape(encoded))
            && let ref_name = ref_name.as_str()
        {
            let should_inline = !self.hoisted.contains(ref_name) && !seen_refs.contains(ref_name);

            // Keywords beside a `$ref` (description, default, rules) apply with it: an
            // inlined `$ref` merges them over its target, a kept one carries them as the
            // general walk renders them.
            let siblings: Map<String, Value> = obj
                .iter()
                .filter(|(key, _)| key.as_str() != "$ref")
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            if should_inline {
                let mut merged = target.as_object().cloned().unwrap_or_default();
                if siblings.keys().any(|k| {
                    merged.contains_key(k)
                        && !matches!(k.as_str(), "description" | "title" | "default")
                }) {
                    seen_refs.insert(ref_name.to_owned());
                    let left = self.walk(target, seen_refs);
                    seen_refs.remove(ref_name);
                    let right = self.walk(&Value::Object(siblings), seen_refs);
                    return serde_json::json!({"allOf":[left,right]});
                }
                merged.extend(siblings);
                seen_refs.insert(ref_name.to_owned());
                let inlined = self.walk(&Value::Object(merged), seen_refs);
                seen_refs.remove(ref_name);
                return inlined;
            }

            if !self.used_hoisted.iter().any(|n| n == ref_name) {
                self.used_hoisted.push(ref_name.to_owned());
            }
            let out_name = self
                .rename_map
                .get(ref_name)
                .map_or(encoded, String::as_str);
            let mut out = Map::new();
            out.insert(
                "$ref".into(),
                Value::String(format!("#/{}/{out_name}", self.defs_key)),
            );
            if !siblings.is_empty()
                && let Value::Object(notes) = self.walk(&Value::Object(siblings), seen_refs)
            {
                out.extend(notes);
            }
            return Value::Object(out);
        }

        if hint_group(obj) && !self.fold_bounds {
            let (formats, regexes) = patterns(obj);
            let mut base = obj.clone();
            let parts = base.shift_remove("allOf").unwrap_or_default();
            if let Value::Object(mut out) = self.walk(&Value::Object(base), seen_refs) {
                if let Some(fmt) = formats.first() {
                    out.insert("format".into(), Value::String(fmt.clone()));
                }
                let mut extras: Vec<_> = formats
                    .iter()
                    .skip(1)
                    .map(|f| serde_json::json!({"format":f}))
                    .collect();
                for regex in regexes {
                    if out.get("pattern").and_then(Value::as_str) != Some(regex.as_str()) {
                        extras.push(serde_json::json!({"pattern":regex}));
                    }
                }
                for part in parts.as_array().into_iter().flatten() {
                    if let Some(mut rest) = part.as_object().cloned() {
                        rest.shift_remove("pattern");
                        if !rest.is_empty() {
                            extras.push(self.walk(&Value::Object(rest), seen_refs));
                        }
                    }
                }
                if extras.len() == 1
                    && extras[0]["pattern"].is_string()
                    && !out.contains_key("pattern")
                {
                    out.insert("pattern".into(), extras[0]["pattern"].clone());
                } else if !extras.is_empty() {
                    out.insert("allOf".into(), Value::Array(extras));
                }
                return Value::Object(out);
            }
        }
        if let Some(merged) = merge_objects(obj, self.preserve_strict) {
            return self.walk(&merged, seen_refs);
        }
        // 2. Collapse 2-branch nullable `anyOf` / `oneOf` OR opt-in `flatten_discriminated_unions`
        let union_branches = obj
            .get("anyOf")
            .and_then(Value::as_array)
            .or_else(|| obj.get("oneOf").and_then(Value::as_array));
        if let Some(branches) = union_branches {
            if branches.len() == 2
                && obj.keys().all(|k| {
                    matches!(
                        k.as_str(),
                        "anyOf"
                            | "oneOf"
                            | "$schema"
                            | "$defs"
                            | "definitions"
                            | "title"
                            | "description"
                            | "default"
                            | "rule"
                            | "rules"
                    )
                })
                && let Some(null) = branches.iter().position(is_null_branch)
                && let Some(inner) = branches[1 - null].as_object()
                && inner
                    .get("type")
                    .is_some_and(|t| t.is_string() && t != "null")
                && !["allOf", "anyOf", "oneOf", "not", "$ref", "if"]
                    .iter()
                    .any(|k| inner.contains_key(*k))
                && let Value::Object(mut widened) =
                    widen_nullable(self.walk(&branches[1 - null], seen_refs))
            {
                let mut outer = obj.clone();
                outer.shift_remove("anyOf");
                outer.shift_remove("oneOf");
                if let Value::Object(mut notes) = self.walk(&Value::Object(outer), seen_refs) {
                    if let Some(a) = notes.get("description").and_then(Value::as_str)
                        && let Some(b) = widened.get("description").and_then(Value::as_str)
                    {
                        notes.insert("description".into(), Value::String(format!("{a} — {b}")));
                    }
                    widened.extend(notes);
                }
                return Value::Object(widened);
            }

            if self.flatten_discriminated
                && let Some((disc_key, disc_branches)) = detect_discriminated_union(branches)
            {
                let tag_type = json_scalar_type(&disc_branches[0].tag).unwrap_or("string");
                let mut disc_prop = Map::new();
                disc_prop.insert("type".into(), Value::String(tag_type.to_owned()));
                disc_prop.insert(
                    "enum".into(),
                    Value::Array(disc_branches.iter().map(|b| b.tag.clone()).collect()),
                );

                let mut flat_props = Map::new();
                flat_props.insert(disc_key.clone(), Value::Object(disc_prop));
                let mut summaries = Vec::with_capacity(disc_branches.len());

                for b in disc_branches {
                    let walked_branch = self.walk(b.schema, seen_refs);
                    summaries.push(format!(
                        "{} => {}",
                        compact_value(&b.tag),
                        summarize_branch_fields(&walked_branch, &disc_key)
                    ));
                    if let Some(b_props) = walked_branch
                        .as_object()
                        .and_then(|m| m.get("properties"))
                        .and_then(Value::as_object)
                    {
                        for (pk, pv) in b_props {
                            if pk == &disc_key || !pv.is_object() {
                                continue;
                            }
                            let next_val = match flat_props.get(pk) {
                                Some(existing) => merge_colliding_flat_property(existing, pv),
                                None => pv.clone(),
                            };
                            flat_props.insert(pk.clone(), next_val);
                        }
                    }
                }

                let dispatch_desc =
                    format!("Tagged union on '{disc_key}': {}", summaries.join("; "));
                let full_desc = match obj
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(base) => format!("{base} — {dispatch_desc}"),
                    None => dispatch_desc,
                };

                let mut flat_out = Map::new();
                flat_out.insert("type".into(), Value::String("object".into()));
                flat_out.insert("description".into(), Value::String(full_desc));
                flat_out.insert("properties".into(), Value::Object(flat_props));
                flat_out.insert(
                    "required".into(),
                    Value::Array(vec![Value::String(disc_key)]),
                );
                return Value::Object(flat_out);
            }
        }

        // 3. General node walk + bound folding + noise stripping
        let hints = if self.fold_bounds {
            if obj.contains_key("allOf") && !hint_group(obj) {
                let mut outer = obj.clone();
                outer.shift_remove("allOf");
                Self::collect_hints(&outer)
            } else {
                Self::collect_hints(obj)
            }
        } else {
            Vec::new()
        };
        let has_builtin_format = obj
            .get("pattern")
            .and_then(Value::as_str)
            .and_then(|p| BUILTINS.get(p))
            .is_some_and(|f| obj.get("format").and_then(Value::as_str) == Some(f.as_str()));
        let mut out = Map::new();
        for (k, v) in obj {
            match k.as_str() {
                "$schema" | "$id" | "title" | "$defs" | "definitions" | "description" => continue,
                "rule" | "rules" if self.fold_bounds => continue,
                "additionalProperties" => {
                    if v == &Value::Bool(false) {
                        if self.preserve_strict {
                            out.insert(k.clone(), Value::Bool(false));
                        }
                    } else if v != &Value::Bool(true) {
                        let walked_ap = self.walk(v, seen_refs);
                        let is_empty_obj = walked_ap.as_object().is_some_and(Map::is_empty);
                        if !is_empty_obj {
                            out.insert(k.clone(), walked_ap);
                        }
                    }
                }
                "propertyNames" if v.is_object() => {
                    let walked_names = self.walk(v, seen_refs);
                    let is_bare_string = walked_names.as_object().is_some_and(|m| {
                        m.len() == 1 && m.get("type").and_then(Value::as_str) == Some("string")
                    });
                    if !is_bare_string {
                        out.insert(k.clone(), walked_names);
                    }
                }
                "format" => {
                    if !self.fold_bounds {
                        out.insert(k.clone(), v.clone());
                    }
                }
                "pattern" => {
                    if !self.fold_bounds && !has_builtin_format {
                        out.insert(k.clone(), v.clone());
                    }
                }
                "minimum" => {
                    if !self.fold_bounds && !default_bound(obj, "minimum", v) {
                        out.insert(k.clone(), v.clone());
                    }
                }
                "maximum" => {
                    if !self.fold_bounds && !default_bound(obj, "maximum", v) {
                        out.insert(k.clone(), v.clone());
                    }
                }
                "exclusiveMinimum" | "exclusiveMaximum" | "multipleOf" | "minLength"
                | "maxLength" | "minItems" | "maxItems" | "default" => {
                    if !self.fold_bounds {
                        out.insert(k.clone(), v.clone());
                    }
                }
                "properties" | "patternProperties" | "dependentSchemas" if v.is_object() => {
                    if let Some(props) = v.as_object() {
                        let mut next_props = Map::new();
                        for (pk, pv) in props {
                            next_props.insert(pk.clone(), self.walk(pv, seen_refs));
                        }
                        out.insert(k.clone(), Value::Object(next_props));
                    }
                }
                "allOf" if hint_group(obj) && self.fold_bounds => continue,
                "items"
                | "additionalItems"
                | "contains"
                | "not"
                | "if"
                | "then"
                | "else"
                | "unevaluatedProperties"
                | "unevaluatedItems"
                | "contentSchema" => {
                    let walked = match v {
                        Value::Object(_) => self.walk(v, seen_refs),
                        Value::Array(arr) => {
                            Value::Array(arr.iter().map(|i| self.walk(i, seen_refs)).collect())
                        }
                        _ => v.clone(),
                    };
                    out.insert(k.clone(), walked);
                }
                "prefixItems" | "anyOf" | "oneOf" | "allOf" if v.is_array() => {
                    if let Some(arr) = v.as_array() {
                        out.insert(
                            k.clone(),
                            Value::Array(arr.iter().map(|i| self.walk(i, seen_refs)).collect()),
                        );
                    }
                }
                _ => {
                    out.insert(k.clone(), v.clone());
                }
            }
        }

        let base_desc = obj
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if !hints.is_empty() || !base_desc.is_empty() {
            out.insert(
                "description".into(),
                Value::String(join_description_with_hints(base_desc, &hints)),
            );
        }

        if self.is_strict
            && let Some(Value::Object(props)) = out.get("properties").cloned()
        {
            let req_set: HashSet<String> = out
                .get("required")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let mut next_props = Map::new();
            let mut all_keys = Vec::with_capacity(props.len());
            for (pk, pv) in props {
                all_keys.push(Value::String(pk.clone()));
                let next_val = if req_set.contains(&pk) {
                    pv
                } else {
                    widen_nullable(pv)
                };
                next_props.insert(pk, next_val);
            }
            out.insert("properties".into(), Value::Object(next_props));
            out.insert("required".into(), Value::Array(all_keys));
            out.insert("additionalProperties".into(), Value::Bool(false));
        }

        Value::Object(out)
    }
}

/// Simplifies a Draft-07 or Draft 2020-12 JSON Schema into a protocol-valid Lean (or Strict)
/// JSON Schema for AI agents and MCP `tools/list`.
pub fn simplify_json_schema(root: &Value, options: &SimplifyOptions) -> Value {
    if options.mode == SimplifyMode::Preserve {
        return crate::preserve::preserve(root);
    }
    let empty_defs = Map::new();
    let (defs, defs_key) = match root.as_object() {
        Some(map) => {
            if let Some(d) = map.get("$defs").and_then(Value::as_object) {
                (d, "$defs")
            } else if let Some(d) = map.get("definitions").and_then(Value::as_object) {
                (d, "definitions")
            } else {
                (&empty_defs, "$defs")
            }
        }
        None => return root.clone(),
    };

    let mut ref_counts = HashMap::new();
    count_refs(root, &mut ref_counts);
    for v in defs.values() {
        count_refs(v, &mut ref_counts);
    }

    let mut recursive = HashSet::new();
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for name in defs.keys() {
        detect_cycles(name, defs, &mut visiting, &mut visited, &mut recursive);
    }

    let is_strict = options.mode == SimplifyMode::Strict;
    let shorten_defs = !is_strict && options.shorten_def_names;
    let mut rename_map = BTreeMap::new();
    let mut hoisted = recursive;
    for (name, def) in defs {
        let count = ref_counts.get(name).copied().unwrap_or(0);
        let size = compact_value(def).encode_utf16().count();
        let overhead = 18
            + if shorten_defs {
                2
            } else {
                name.encode_utf16().count()
            };
        if count >= 2 && count * size > size + count * overhead {
            hoisted.insert(name.clone());
        }
        if shorten_defs && hoisted.contains(name) {
            rename_map.insert(name.clone(), format!("d{}", rename_map.len()));
        }
    }
    let mut walker = Walker {
        defs,
        defs_key,
        hoisted,
        rename_map,
        used_hoisted: Vec::new(),
        is_strict,
        preserve_strict: is_strict || options.preserve_strict,
        flatten_discriminated: !is_strict && options.flatten_discriminated_unions,
        fold_bounds: options.fold_bounds_into_description,
    };

    let mut seen = HashSet::new();
    let mut result = walker.walk(root, &mut seen);

    if !walker.used_hoisted.is_empty()
        && let Value::Object(ref mut out_map) = result
    {
        let mut out_defs = Map::new();
        let mut processed = HashSet::new();
        loop {
            let pending: Vec<String> = walker
                .used_hoisted
                .iter()
                .filter(|n| !processed.contains(*n))
                .cloned()
                .collect();
            if pending.is_empty() {
                break;
            }
            for name in pending {
                processed.insert(name.clone());
                if let Some(def_node) = defs.get(&name) {
                    let out_name = walker
                        .rename_map
                        .get(&name)
                        .cloned()
                        .unwrap_or_else(|| name.clone());
                    let mut def_seen = HashSet::from([name]);
                    out_defs.insert(out_name, walker.walk(def_node, &mut def_seen));
                }
            }
        }
        out_map.insert(defs_key.into(), Value::Object(out_defs));
    }

    result
}
