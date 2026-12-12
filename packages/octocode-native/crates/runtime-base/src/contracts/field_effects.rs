//! Which fields can change what rows a call answers with. One reviewed index
//! (`field-effect-coverage.json`) states each field's effects; a field whose
//! effects only shape, order or pace the answer can be left out of a call
//! that cannot use it, and any other field narrows or picks the answer: left
//! out, the call would answer wider than it was asked to.

use std::sync::LazyLock;

use serde_json::Value;

use crate::id::ToolId;

/// The effects that leave the rows a call answers with as they are.
const SHAPING: [&str; 3] = ["view", "ordering", "execution"];

static INDEX: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("field-effect-coverage.json")).unwrap_or_default()
});

/// Whether the top-level `field` of `tool`'s rows can change which rows come
/// back. A field the index does not hold counts as one that can: what is not
/// known to be safe to leave out is never left out.
pub(crate) fn narrows(tool: ToolId, field: &str) -> bool {
    can_narrow(&INDEX["tools"][tool.as_str()]["fields"][field])
}

/// Whether all the top-level `field` of `tool`'s rows does is pick which
/// parts of an item the row reads (`sections`, `ranges`): a shorter list of
/// them asks for part of what a longer one reads, as a shorter list of
/// filters does not.
pub(crate) fn selects_only(tool: ToolId, field: &str) -> bool {
    INDEX["tools"][tool.as_str()]["fields"][field]
        .as_array()
        .is_some_and(|effects| {
            effects.iter().any(|effect| effect == "selection")
                && effects
                    .iter()
                    .all(|effect| effect == "selection" || SHAPING.iter().any(|s| effect == s))
        })
}

/// Whether the request's own `field`, beside `queries`, can change which rows
/// come back.
pub(crate) fn request_narrows(field: &str) -> bool {
    can_narrow(&INDEX["envelope"]["fields"][field])
}

/// Whether a field of these `effects` can change which rows come back.
fn can_narrow(effects: &Value) -> bool {
    effects.as_array().is_none_or(|effects| {
        !effects
            .iter()
            .all(|effect| SHAPING.iter().any(|shaping| effect == shaping))
    })
}

#[cfg(test)]
mod tests;
