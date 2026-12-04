//! Search hit lists as line-first hit strings
//! ([`crate::response::symbol_outline::hit_text`]), formed here from the
//! sealed objects and never by a tool, as declaration lists are
//! ([`super::outline`]): the output gate judges a hit's fields as leaves, and
//! joining the redacted leaves after it keeps every redaction.
use super::pattern::Pattern;
use serde_json::Value;

/// Turns each object hit of the lists `lists` names into its string; a hit
/// whose string would not read back as it (and a string) stays.
pub(crate) fn apply(lists: &[Pattern], data: &mut Value) {
    for list in lists {
        for found in list.matches(data).into_iter().rev() {
            if let Some(Value::Array(items)) = data.pointer_mut(&found.pointer()) {
                for item in items.iter_mut().filter(|item| item.is_object()) {
                    if let Some(text) = crate::response::symbol_outline::hit_text(item) {
                        *item = Value::String(text);
                    }
                }
            }
        }
    }
}
