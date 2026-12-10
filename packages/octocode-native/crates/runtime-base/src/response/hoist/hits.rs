//! Search hit lists as line-first hit strings
//! ([`crate::response::symbol_outline::hit_text`]), formed here from the
//! sealed objects and never by a tool, as declaration lists are
//! ([`super::outline`]): the output gate judges a hit's fields as leaves, and
//! joining the redacted leaves after it keeps every redaction.
use super::pattern::Pattern;
use serde_json::Value;

/// Turns each object hit of the lists `lists` names into its string; a hit
/// whose string would not read back as it (and a string) stays. A hit on
/// the line of the declaration it declares leaves `declaration` out: the
/// declaration row beside it states that line ([`declared_lines`]).
pub(crate) fn apply(lists: &[Pattern], data: &mut Value) {
    for list in lists {
        for found in list.matches(data).into_iter().rev() {
            let pointer = found.pointer();
            let lines = pointer
                .rsplit_once('/')
                .and_then(|(file, _)| data.pointer(&format!("{file}/declarations")))
                .map(declared_lines)
                .unwrap_or_default();
            if let Some(Value::Array(items)) = data.pointer_mut(&pointer) {
                for item in items.iter_mut() {
                    let Some(fields) = item.as_object_mut() else {
                        continue;
                    };
                    let line = fields.get("line").and_then(Value::as_u64);
                    let declared = fields
                        .get("declaration")
                        .and_then(Value::as_u64)
                        .and_then(|index| usize::try_from(index).ok())
                        .and_then(|index| lines.get(index).copied().flatten());
                    if line.is_some() && declared == line {
                        fields.shift_remove("declaration");
                    }
                }
                for item in items.iter_mut().filter(|item| item.is_object()) {
                    if let Some(text) = crate::response::symbol_outline::hit_text(item) {
                        *item = Value::String(text);
                    }
                }
            }
        }
    }
}

/// The line each declaration of a file's `declarations` opens on, by index:
/// an outline string's first line, an object's `line`.
fn declared_lines(declarations: &Value) -> Vec<Option<u64>> {
    declarations
        .as_array()
        .into_iter()
        .flatten()
        .map(|declaration| match declaration {
            Value::String(text) => {
                crate::response::numbered::span_row(text).map(|(line, _, _)| line)
            }
            other => other.get("line").and_then(Value::as_u64),
        })
        .collect()
}
