use crate::options::SignatureOptions;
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
    Rendered::one(serde_json::to_string(value).unwrap_or_else(|_| "any".to_owned()))
}

fn union_of(branches: &[Value], opts: &SignatureOptions) -> Rendered {
    let branches = branches.iter().map(|b| render_node(b, opts)).collect();
    Rendered::join(branches, " | ")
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

fn render_node(node: &Value, opts: &SignatureOptions) -> Rendered {
    let Some(obj) = node.as_object() else {
        // A schema may be `true` (any value) or `false` (none).
        let never = node == &Value::Bool(false);
        return Rendered::one(if never { "never" } else { "any" });
    };

    if let Some(r) = obj.get("$ref").and_then(Value::as_str) {
        let name = r
            .strip_prefix("#/$defs/")
            .or_else(|| r.strip_prefix("#/definitions/"));
        return Rendered::one(name.unwrap_or(r));
    }

    // Zod 4 writes `z.never()` as `{"not": {}}`.
    if obj
        .get("not")
        .and_then(Value::as_object)
        .is_some_and(Map::is_empty)
    {
        return Rendered::one("never");
    }

    if let Some(value) = obj.get("const") {
        return literal(value);
    }

    if let Some(values) = obj.get("enum").and_then(Value::as_array) {
        return Rendered::join(values.iter().map(literal).collect(), " | ");
    }

    let props = obj.get("properties").and_then(Value::as_object);
    let union = obj.get("oneOf").or_else(|| obj.get("anyOf"));
    if let Some(branches) = union.and_then(Value::as_array) {
        // Fields beside a union hold whichever branch does.
        return match (props, required_rule(branches, obj.contains_key("oneOf"))) {
            (Some(props), Some(rule)) => render_object(obj, props, Some(&rule), opts),
            (Some(props), None) => Rendered::join(
                vec![
                    render_object(obj, props, None, opts),
                    union_of(branches, opts).operand(),
                ],
                " & ",
            ),
            (None, _) => union_of(branches, opts),
        };
    }

    // Every part holds, the node's own fields among them: `A & B`, as the legend's intersection reads.
    if let Some(parts) = obj.get("allOf").and_then(Value::as_array) {
        let own = props.map(|props| render_object(obj, props, None, opts));
        let parts = parts.iter().map(|part| render_node(part, opts).operand());
        return Rendered::join(parts.chain(own).collect(), " & ");
    }

    if let Some(props) = props {
        return render_object(obj, props, None, opts);
    }

    match obj.get("type") {
        Some(Value::String(ty)) => render_primitive(ty, obj, opts),
        Some(Value::Array(types)) => {
            let types = types.iter().filter_map(Value::as_str);
            Rendered::join(
                types.map(|ty| render_primitive(ty, obj, opts)).collect(),
                " | ",
            )
        }
        _ => Rendered::one("any"),
    }
}

fn render_object(
    obj: &Map<String, Value>,
    props: &Map<String, Value>,
    rule: Option<&str>,
    opts: &SignatureOptions,
) -> Rendered {
    let required: HashSet<&str> = obj
        .get("required")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();

    let fields: Vec<String> = props
        .iter()
        .map(|(key, field)| {
            let opt = if required.contains(key.as_str()) {
                ""
            } else {
                "?"
            };
            let ty = render_node(field, opts).text;
            let default_part = field
                .as_object()
                .and_then(|m| m.get("default"))
                .and_then(|d| serde_json::to_string(d).ok())
                .map(|s| format!(" = {s}"))
                .unwrap_or_default();
            let desc_part = if opts.include_descriptions {
                field
                    .as_object()
                    .and_then(|m| m.get("description"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|d| !d.is_empty())
                    .map(|d| format!(" /* {d} */"))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            format!("{key}{opt}: {ty}{default_part}{desc_part}")
        })
        .chain(rule.map(|rule| format!("/* @rule: {rule} */")))
        .collect();

    Rendered::one(format!("{{ {} }}", fields.join(", ")))
}

fn render_primitive(ty: &str, obj: &Map<String, Value>, opts: &SignatureOptions) -> Rendered {
    Rendered::one(match ty {
        "string" => match obj.get("format").and_then(Value::as_str) {
            Some(fmt) => format!("str<{fmt}>"),
            None => "str".to_owned(),
        },
        "integer" => "int".to_owned(),
        "number" => "num".to_owned(),
        "boolean" => "bool".to_owned(),
        "array" => {
            if let Some((items, rest)) = tuple_of(obj) {
                let rest = rest
                    .filter(|rest| rest.is_object())
                    .map(|rest| format!("...{}[]", render_node(rest, opts).operand().text));
                let items = items.iter().map(|item| render_node(item, opts).text);
                format!("[{}]", items.chain(rest).collect::<Vec<_>>().join(", "))
            } else {
                let items = obj.get("items").unwrap_or(&Value::Bool(true));
                format!("{}[]", render_node(items, opts).operand().text)
            }
        }
        "object" if obj.get("additionalProperties") == Some(&Value::Bool(false)) => "{}".to_owned(),
        "object" => "Record<str, any>".to_owned(),
        other => other.to_owned(),
    })
}

/// Renders a compact TypeScript-like signature string for prompts and CLI help.
pub fn render_signature(schema: &Value, options: &SignatureOptions) -> String {
    render_node(schema, options).text
}
