use crate::options::SignatureOptions;
use crate::stringify_schema;
use serde_json::{Map, Value};
use std::collections::HashSet;

/// A rendered type, and whether it joins types at its own level (`A | B`): the text alone does
/// not say, as a literal or a note may hold a `|`.
struct Rendered {
    text: String,
    joined: bool,
}

impl Rendered {
    fn one(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            joined: false,
        }
    }

    fn join(types: Vec<Self>, by: &str) -> Self {
        let joined = types.len() > 1 || types.iter().any(|ty| ty.joined);
        let texts: Vec<String> = types.into_iter().map(|ty| ty.text).collect();
        Self {
            text: texts.join(by),
            joined,
        }
    }

    /// As the operand of `[]` or `&`: `A | B[]` would read as `A`, or a list of `B`.
    fn operand(self) -> Self {
        if self.joined {
            Self::one(format!("({})", self.text))
        } else {
            self
        }
    }
}

fn literal(value: &Value) -> Rendered {
    Rendered::one(stringify_schema(value))
}

/// The rule a union of bare `required` lists states, or none for any other union.
fn required_rule(branches: &[Value], exactly_one: bool) -> Option<String> {
    let sets: Option<Vec<String>> = branches
        .iter()
        .map(|branch| {
            let branch = branch.as_object()?;
            let bare = branch.iter().all(|(key, value)| match key.as_str() {
                "required" | "description" | "title" => true,
                "type" => value == "object",
                _ => false,
            });
            let names = branch.get("required")?.as_array()?;
            let names: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
            bare.then(|| names.join(" + "))
        })
        .collect();
    let count = if exactly_one {
        "exactly one"
    } else {
        "at least one"
    };
    Some(format!("needs {count} of: {}", sets?.join(" | ")))
}

/// A list's items as a tuple: the fixed ones, and the schema of the rest. 2020-12 writes them
/// `prefixItems` and `items`, Draft-07 a list of `items` and `additionalItems`.
fn tuple_of(obj: &Map<String, Value>) -> Option<(&[Value], Option<&Value>)> {
    if let Some(items) = obj.get("items").and_then(Value::as_array) {
        return Some((items, obj.get("additionalItems")));
    }
    let closed = obj.get("items") == Some(&Value::Bool(false));
    match obj.get("prefixItems").and_then(Value::as_array) {
        Some(items) => Some((items, obj.get("items"))),
        None => closed.then_some((&[], None)),
    }
}

use crate::simplify::{
    detect_discriminated_union, extract_local_ref, extract_rules, format_count_bounds,
    numeric_bounds, patterns,
};
use serde_json::json;
use std::collections::HashMap;
type Object = Map<String, Value>;

struct Renderer<'a> {
    opts: &'a SignatureOptions,
    defs: &'a Object,
    shapes: HashMap<&'a Value, &'a str>,
    named: HashSet<String>,
    used: Vec<String>,
    active: HashSet<String>,
}

fn note(text: &str, line: bool) -> String {
    if text.is_empty() {
        String::new()
    } else if line {
        format!(" // {text}")
    } else {
        format!(" /* {text} */")
    }
}

fn rules_of(obj: &Object, subtract: u64) -> Vec<String> {
    let mut rules = extract_rules(obj);
    let count = |key: &str| {
        obj.get(key)
            .and_then(Value::as_u64)
            .map(|n| n.saturating_sub(subtract))
    };
    let lo = count("minProperties").filter(|n| *n > 0);
    let hi = count("maxProperties");
    let keys = |n| format!("{n} key{}", if n == 1 { "" } else { "s" });
    match (lo, hi) {
        (Some(a), Some(b)) if a == b => rules.push(format!("exactly {}", keys(a))),
        (Some(a), Some(b)) => rules.push(format!("{a}..{}", keys(b))),
        (Some(n), None) => rules.push(format!("at least {}", keys(n))),
        (None, Some(n)) => rules.push(format!("at most {}", keys(n))),
        _ => {}
    }
    rules
}

fn local(node: &Value) -> Option<&str> {
    node.get("$ref")?.as_str().and_then(extract_local_ref)
}

fn plain(node: &Value) -> bool {
    if ["description", "const", "enum"]
        .iter()
        .any(|k| node.get(k).is_some())
    {
        return false;
    }
    match node["type"].as_str() {
        Some("array") => plain(&node["items"]),
        Some("integer" | "number" | "boolean" | "string") => true,
        _ => false,
    }
}

fn collect(node: &Value, refs: &mut Vec<String>, shapes: &HashMap<&Value, &str>, top: bool) {
    if !top && let Some(name) = local(node).or_else(|| shapes.get(node).copied()) {
        refs.push(name.to_owned());
        return;
    }
    if let Some(obj) = node.as_object() {
        for (key, v) in obj {
            match key.as_str() {
                "$defs" | "definitions" | "default" | "enum" | "const" | "examples" => {}
                "properties" | "patternProperties" | "dependentSchemas" => {
                    if let Some(props) = v.as_object() {
                        for p in props.values() {
                            collect(p, refs, shapes, false);
                        }
                    }
                }
                _ => {
                    if let Some(items) = v.as_array() {
                        for item in items {
                            collect(item, refs, shapes, false);
                        }
                    } else if v.is_object() {
                        collect(v, refs, shapes, false);
                    }
                }
            }
        }
    }
}

impl Renderer<'_> {
    fn plan(&mut self, root: &Value) {
        let mut uses = HashMap::new();
        let mut edges = HashMap::new();
        for (name, item) in self
            .defs
            .iter()
            .map(|(k, v)| (Some(k), v))
            .chain(std::iter::once((None, root)))
        {
            let mut refs = vec![];
            collect(item, &mut refs, &self.shapes, true);
            for r in &refs {
                *uses.entry(r.clone()).or_insert(0usize) += 1;
            }
            if let Some(name) = name {
                edges.insert(name.clone(), refs);
            }
        }
        for name in self.defs.keys() {
            let mut stack = edges[name].clone();
            let mut seen = HashSet::new();
            while let Some(at) = stack.pop() {
                if &at == name {
                    self.named.insert(name.clone());
                    break;
                }
                if seen.insert(at.clone())
                    && let Some(children) = edges.get(&at)
                {
                    stack.extend(children.iter().cloned());
                }
            }
        }
        let mut shorter = vec![];
        for (name, item) in self.defs {
            let count = uses.get(name).copied().unwrap_or(0);
            if count < 2 || self.named.contains(name) || plain(item) {
                continue;
            }
            let size = self.declaration(item).encode_utf16().count();
            let len = name.encode_utf16().count();
            if 9 + len + size + count * len < count * size {
                shorter.push(name.clone());
            }
        }
        self.named.extend(shorter);
        self.used.clear();
    }

    fn stated<'a>(&'a self, mut node: &'a Value, key: &str) -> Option<&'a Value> {
        let mut seen = HashSet::new();
        loop {
            if let Some(v) = node.get(key) {
                return Some(v);
            }
            let name = local(node)?;
            if !seen.insert(name) || (key == "description" && self.named.contains(name)) {
                return None;
            }
            node = self.defs.get(name)?;
        }
    }
    fn description<'a>(&'a self, node: &'a Value) -> &'a str {
        if !self.opts.include_descriptions {
            return "";
        }
        if let Some(name) = self.shapes.get(node)
            && self.named.contains(*name)
            && !std::ptr::eq(node, &self.defs[*name])
        {
            return "";
        }
        self.stated(node, "description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
    }
    fn declaration(&mut self, v: &Value) -> String {
        format!(
            "{}{}",
            self.render_node(v, 0).text,
            note(self.description(v), false)
        )
    }
    fn render(&mut self, node: &Value, depth: usize) -> Rendered {
        if node.get("$ref").is_none()
            && let Some(name) = self
                .shapes
                .get(node)
                .copied()
                .filter(|n| self.named.contains(*n))
        {
            if !self.used.iter().any(|n| n == name) {
                self.used.push(name.to_owned());
            }
            return Rendered::one(name);
        }
        self.render_node(node, depth)
    }
    fn render_node(&mut self, node: &Value, depth: usize) -> Rendered {
        let Some(obj) = node.as_object() else {
            return Rendered::one(if node == false { "never" } else { "any" });
        };
        if let Some(r) = node["$ref"].as_str() {
            if r == "#" {
                return Rendered::one("self");
            }
            let Some(name) = extract_local_ref(r) else {
                return Rendered::one(r);
            };
            let Some(target) = self.defs.get(name) else {
                return Rendered::one(name);
            };
            let name = self.shapes.get(target).copied().unwrap_or(name);
            if self.named.contains(name) {
                if !self.used.iter().any(|n| n == name) {
                    self.used.push(name.to_owned());
                }
                return Rendered::one(name);
            }
            if !self.active.insert(name.to_owned()) {
                return Rendered::one(name);
            }
            let result = self.render(target, depth);
            self.active.remove(name);
            return result;
        }
        if node["not"].as_object().is_some_and(Map::is_empty) {
            return Rendered::one("never");
        }
        if let Some(v) = obj.get("const") {
            return literal(v);
        }
        if let Some(v) = node["enum"].as_array() {
            return Rendered::join(v.iter().map(literal).collect(), " | ");
        }
        if let Some(parts) = node["allOf"].as_array() {
            if let Some(merged) = merge_scalar(obj, parts) {
                if let Some(value) = merged.get("const") {
                    return literal(value);
                }
                if let Some(values) = merged.get("enum").and_then(Value::as_array) {
                    return Rendered::join(values.iter().map(literal).collect(), " | ");
                }
                return self.typed(&merged, depth);
            }
            let mut other = Vec::new();
            let mut props = Object::new();
            let mut required = Vec::new();
            let mut rules = rules_of(obj, 0);
            let mut closed = node["additionalProperties"] == false;
            for part in parts.iter().chain(std::iter::once(node)) {
                let own = std::ptr::eq(part, node);
                let resolved = local(part)
                    .filter(|n| !self.named.contains(*n))
                    .and_then(|name| self.defs.get(name))
                    .unwrap_or(part);
                if let Some(m) = resolved.as_object()
                    && (m.contains_key("properties")
                        || m.contains_key("required")
                        || resolved["type"] == "object")
                    && !m.contains_key("oneOf")
                    && !m.contains_key("anyOf")
                {
                    if let Some(fields) = resolved["properties"].as_object() {
                        for (k, v) in fields {
                            let field = if let Some(prev) = props.get(k)
                                && prev != v
                            {
                                json!({"allOf":[prev,v]})
                            } else {
                                v.clone()
                            };
                            props.insert(k.clone(), field);
                        }
                    }
                    if let Some(req) = resolved["required"].as_array() {
                        required.extend(req.iter().cloned());
                    }
                    if !own {
                        rules.extend(rules_of(m, 0));
                    }
                    closed |= resolved["additionalProperties"] == false;
                } else if !own {
                    other.push(self.render(part, depth).operand());
                }
            }
            if other.is_empty() || !props.is_empty() || !required.is_empty() || !rules.is_empty() {
                let mut merged =
                    json!({"type":"object","properties":props,"required":required,"rules":rules});
                if closed {
                    merged["additionalProperties"] = json!(false);
                }
                other.push(self.render(&merged, depth));
            }
            return Rendered::join(other, " & ");
        }
        if let Some(branches) = obj
            .get("oneOf")
            .or_else(|| obj.get("anyOf"))
            .and_then(Value::as_array)
        {
            if node["properties"]
                .as_object()
                .is_some_and(|p| !p.is_empty())
            {
                if let Some(rule) = required_rule(branches, obj.contains_key("oneOf")) {
                    return self.object(obj, depth, None, Some(rule));
                }
                let mut union = json!({"anyOf":branches});
                if obj.contains_key("oneOf") {
                    union = json!({"oneOf":branches});
                }
                return Rendered::join(
                    vec![
                        self.object(obj, depth, None, None),
                        self.render(&union, depth).operand(),
                    ],
                    " & ",
                );
            }
            if let Some((key, choices)) = detect_discriminated_union(branches) {
                let mut optional = vec![];
                let mut default = None;
                let mut parts = vec![];
                for choice in choices {
                    let branch = choice.schema;
                    let f = &branch["properties"][&key];
                    if !branch["required"]
                        .as_array()
                        .is_some_and(|r| r.iter().any(|k| k == &key))
                    {
                        optional.push(choice.tag.clone());
                        if default.is_none() {
                            default = f.get("default");
                        }
                    }
                    if let Some(m) = branch.as_object() {
                        let body = self.object(m, depth + 1, Some(&key), None);
                        parts.push(format!(
                            "{}{} => {}{}",
                            stringify_schema(&choice.tag),
                            note(self.description(f), false),
                            body.text,
                            note(self.description(branch), false)
                        ));
                    }
                }
                let omitted = default.or_else(|| {
                    if optional.len() == 1 {
                        optional.first()
                    } else {
                        None
                    }
                });
                let suffix = omitted
                    .map(|d| format!(" = {}", stringify_schema(d)))
                    .unwrap_or_default();
                let sep = if self.opts.multiline {
                    format!("\n{}| ", "  ".repeat(depth + 1))
                } else {
                    " | ".to_owned()
                };
                return Rendered::one(format!("@switch({key}{suffix}){sep}{}", parts.join(&sep)));
            }
            return Rendered::join(
                branches
                    .iter()
                    .map(|b| {
                        let r = self.render(b, depth);
                        let desc = self.description(b);
                        if desc.is_empty()
                            || (branches.len() == 2 && branches.iter().any(|x| x["type"] == "null"))
                        {
                            r
                        } else {
                            Rendered::one(format!("{}{}", r.operand().text, note(desc, false)))
                        }
                    })
                    .collect(),
                " | ",
            );
        }
        self.typed(obj, depth)
    }
    fn typed(&mut self, obj: &Object, depth: usize) -> Rendered {
        match obj.get("type") {
            Some(Value::String(t)) => self.primitive(t, obj, depth),
            Some(Value::Array(types)) => Rendered::join(
                types
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|t| *t != "null")
                    .chain(types.iter().any(|t| t == "null").then_some("null"))
                    .map(|t| self.primitive(t, obj, depth))
                    .collect(),
                " | ",
            ),
            _ if obj.contains_key("properties") => self.object(obj, depth, None, None),
            _ if obj.contains_key("prefixItems") => self.primitive("array", obj, depth),
            _ => Rendered::one("any"),
        }
    }
    fn primitive(&mut self, t: &str, obj: &Object, depth: usize) -> Rendered {
        let count = |key: &str| obj.get(key).and_then(Value::as_u64);
        Rendered::one(match t {
            "string" => {
                let (mut tags, regexes) = patterns(obj);
                tags.extend(regexes.iter().map(|p| format!("/{p}/")));
                tags.extend(format_count_bounds(
                    "len",
                    count("minLength"),
                    count("maxLength"),
                ));
                if tags.is_empty() {
                    "str".into()
                } else {
                    format!("str<{}>", tags.join(","))
                }
            }
            "number" | "integer" => {
                let name = if t == "integer" { "int" } else { "num" };
                let range = numeric_bounds(obj);
                let mut steps = Vec::new();
                for n in obj.get("multipleOf").into_iter().chain(
                    obj.get("allOf")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|p| p.get("multipleOf")),
                ) {
                    let step = format!("%{}", stringify_schema(n));
                    if !steps.contains(&step) {
                        steps.push(step);
                    }
                }
                let suffix = if steps.is_empty() {
                    String::new()
                } else {
                    format!("({})", steps.join(","))
                };
                format!("{name}{range}{suffix}")
            }
            "array" => {
                if let Some((prefix, rest)) = tuple_of(obj) {
                    let mut items = vec![];
                    for (i, v) in prefix.iter().enumerate() {
                        let ty = self.render(v, depth);
                        items.push(if count("minItems").is_some_and(|n| i as u64 >= n) {
                            format!("{}?", ty.operand().text)
                        } else {
                            ty.text
                        });
                    }
                    if let Some(r) = rest.filter(|r| r.is_object()) {
                        items.push(format!("...{}[]", self.render(r, depth).operand().text));
                    }
                    format!("[{}]", items.join(", "))
                } else {
                    let ty = self
                        .render(obj.get("items").unwrap_or(&Value::Bool(true)), depth)
                        .operand();
                    let suffix = format_count_bounds("", count("minItems"), count("maxItems"))
                        .map(|c| format!("[{} item{}]", &c[1..], if c == ":1" { "" } else { "s" }))
                        .unwrap_or_else(|| "[]".to_owned());
                    format!("{}{suffix}", ty.text)
                }
            }
            "object" => return self.object(obj, depth, None, None),
            "boolean" => "bool".into(),
            "null" => "null".into(),
            _ => "any".into(),
        })
    }
    fn object(
        &mut self,
        obj: &Object,
        depth: usize,
        skip: Option<&str>,
        extra: Option<String>,
    ) -> Rendered {
        let mut rules = if self.opts.include_rules {
            rules_of(obj, u64::from(skip.is_some()))
        } else {
            vec![]
        };
        if self.opts.include_rules {
            rules.extend(extra);
        }
        let props = obj.get("properties").and_then(Value::as_object);
        let patterns = obj.get("patternProperties").and_then(Value::as_object);
        let ap = obj.get("additionalProperties");
        let closed = ap == Some(&Value::Bool(false));
        if props.is_none() && patterns.is_none() {
            if closed && rules.is_empty() {
                return Rendered::one("{}");
            }
            let k = obj
                .get("propertyNames")
                .map(|p| {
                    let mut p = p.clone();
                    if p.is_object()
                        && ![
                            "type", "$ref", "enum", "const", "anyOf", "oneOf", "allOf", "not",
                        ]
                        .iter()
                        .any(|k| p.get(k).is_some())
                    {
                        p["type"] = json!("string");
                    }
                    self.render(&p, depth).text
                })
                .unwrap_or_else(|| "str".into());
            let v = ap
                .filter(|v| v.is_object())
                .map(|v| self.render(v, depth).text)
                .unwrap_or_else(|| "any".into());
            let notes: String = rules.iter().map(|r| format!(" /* @rule: {r} */")).collect();
            return Rendered::one(format!("Record<{k}, {v}>{notes}"));
        }
        let mut fields = Vec::new();
        let req = obj.get("required").and_then(Value::as_array);
        for (key, field) in props.into_iter().flatten() {
            if Some(key.as_str()) == skip {
                continue;
            }
            let optional = if req.is_some_and(|r| r.iter().any(|k| k == key)) {
                ""
            } else {
                "?"
            };
            let ty = self.render(field, depth + 1);
            let default = self
                .stated(field, "default")
                .map(|d| format!(" = {}", stringify_schema(d)))
                .unwrap_or_default();
            let desc = note(self.description(field), self.opts.multiline);
            fields.push(format!("{key}{optional}: {}{default}{desc}", ty.text));
        }
        for key in req.into_iter().flatten().filter_map(Value::as_str) {
            if Some(key) != skip && !props.is_some_and(|p| p.contains_key(key)) {
                fields.push(format!("{key}: any"));
            }
        }
        for (pattern, v) in patterns.into_iter().flatten() {
            fields.push(format!(
                "[key: /{pattern}/]: {}",
                self.render(v, depth + 1).text
            ));
        }
        if let Some(v) = ap.filter(|v| v.is_object()) {
            fields.push(format!("[other: str]: {}", self.render(v, depth + 1).text));
        }
        if fields.is_empty() && rules.is_empty() {
            return Rendered::one("{}");
        }
        let strict = if closed && self.opts.show_strict {
            " /* strict */"
        } else {
            ""
        };
        if self.opts.multiline {
            fields.extend(rules.iter().map(|r| format!("// @rule: {r}")));
            let pad = "  ".repeat(depth);
            Rendered::one(format!(
                "{{{strict}\n{pad}  {}\n{pad}}}",
                fields.join(&format!("\n{pad}  "))
            ))
        } else {
            fields.extend(rules.iter().map(|r| format!("/* @rule: {r} */")));
            Rendered::one(format!("{{ {} }}{strict}", fields.join(", ")))
        }
    }
}

fn merge_scalar(obj: &Object, parts: &[Value]) -> Option<Object> {
    let ty = obj
        .get("type")
        .or_else(|| parts.iter().find_map(|p| p.get("type")))?;
    if ty == "array" || ty == "object" {
        return None;
    }
    let mut merged = Object::new();
    for m in parts
        .iter()
        .rev()
        .filter_map(Value::as_object)
        .chain(std::iter::once(obj))
    {
        if m.get("type").is_some_and(|t| t != ty)
            || [
                "properties",
                "$ref",
                "oneOf",
                "anyOf",
                "additionalProperties",
                "propertyNames",
            ]
            .iter()
            .any(|k| m.contains_key(*k))
        {
            return None;
        }
        for (k, v) in m {
            if let Some(prev) = merged.get(k).and_then(Value::as_f64)
                && let Some(n) = v.as_f64()
                && ((matches!(
                    k.as_str(),
                    "minimum" | "exclusiveMinimum" | "minLength" | "minItems"
                ) && n < prev)
                    || (matches!(
                        k.as_str(),
                        "maximum" | "exclusiveMaximum" | "maxLength" | "maxItems"
                    ) && n > prev))
            {
                continue;
            }
            merged.insert(k.clone(), v.clone());
        }
    }
    Some(merged)
}

/// Render the raw schema so defaults, field notes and constraints survive JSON simplification.
pub fn render_signature(schema: &Value, options: &SignatureOptions) -> String {
    let canonical = crate::references::canonical(schema);
    let schema = canonical.as_ref().unwrap_or(schema);
    let empty = Object::new();
    let defs = schema
        .get("$defs")
        .or_else(|| schema.get("definitions"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut shapes = HashMap::new();
    for (name, item) in defs {
        shapes.entry(item).or_insert(name.as_str());
    }
    let mut r = Renderer {
        opts: options,
        defs,
        shapes,
        named: HashSet::new(),
        used: Vec::new(),
        active: HashSet::new(),
    };
    r.plan(schema);
    let body = r.declaration(schema);
    let mut lines = vec![];
    while let Some(name) = r.used.get(lines.len()).cloned() {
        lines.push(format!("type {name} = {}", r.declaration(&defs[&name])));
    }
    lines.push(body);
    lines.join("\n")
}
