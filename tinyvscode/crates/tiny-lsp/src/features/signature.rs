//! Signature help: the called function's signatures and the parameter being typed.

use serde_json::Value;

use super::markup::documentation;
use super::position::char_offset_of_utf16;

/// One signature of the called function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    pub label: String,
    /// Markdown, as for [`Completion::documentation`].
    pub documentation: Option<String>,
    /// Each parameter's place in `label`, as a character range; a parameter whose label
    /// cannot be found has an empty range at 0, so indices stay aligned.
    pub parameters: Vec<std::ops::Range<usize>>,
}

/// A signature-help answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signatures {
    pub signatures: Vec<Signature>,
    /// An index into `signatures` (0 when the server named none or one out of range).
    pub active_signature: usize,
    /// The bold parameter of the active signature, an index into its `parameters`.
    pub active_parameter: Option<usize>,
}

/// Whether a parameter label found at `at` in `label` stands as its own word.
fn stands_alone(label: &[char], param: &[char], at: usize) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let open_before = !param.first().is_some_and(|&c| word(c))
        || at == 0
        || !label.get(at - 1).is_some_and(|&c| word(c));
    let open_after = !param.last().is_some_and(|&c| word(c))
        || !label.get(at + param.len()).is_some_and(|&c| word(c));
    open_before && open_after
}

fn find_param(label: &[char], param: &[char], from: usize) -> Option<usize> {
    if param.is_empty() || param.len() > label.len() {
        return None;
    }
    (from..=label.len() - param.len())
        .find(|&at| label[at..at + param.len()] == *param && stands_alone(label, param, at))
}

/// A parameter's character range in its signature's label: its label as a whole word
/// (searched after the previous parameter, or after the first `(`, first), or its
/// `[start, end]` UTF-16 offsets.
fn parameter_range(
    label: &str,
    chars: &[char],
    parameter: &Value,
    after: usize,
) -> Option<std::ops::Range<usize>> {
    match parameter.get("label")? {
        Value::String(name) => {
            let name: Vec<char> = name.chars().collect();
            find_param(chars, &name, after)
                .or_else(|| find_param(chars, &name, 0))
                .map(|at| at..at + name.len())
        }
        Value::Array(offsets) => match offsets.as_slice() {
            [start, end] => {
                let start = char_offset_of_utf16(label, usize::try_from(start.as_u64()?).ok()?);
                let end = char_offset_of_utf16(label, usize::try_from(end.as_u64()?).ok()?);
                Some(start..end.max(start))
            }
            _ => None,
        },
        _ => None,
    }
}

/// What an answer says of the active parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Active {
    /// Not named: the protocol's default applies.
    Unsaid,
    /// `null` (or not a usable number): no parameter is active.
    Null,
    At(u32),
}

fn active_of(value: Option<&Value>) -> Active {
    match value {
        None => Active::Unsaid,
        Some(active) => active
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map_or(Active::Null, Active::At),
    }
}

fn signature_of(value: &Value) -> Option<(Signature, Active)> {
    let label = value.get("label")?.as_str()?.to_owned();
    let chars: Vec<char> = label.chars().collect();
    // Parameters sit inside the parentheses: `fn a(a: u8)`'s `a` is not the name.
    let mut after = chars
        .iter()
        .position(|&c| c == '(')
        .map_or(0, |open| open + 1);
    let parameters = value
        .get("parameters")
        .and_then(Value::as_array)
        .map(|parameters| {
            parameters
                .iter()
                .map(|parameter| {
                    let found = parameter_range(&label, &chars, parameter, after);
                    if let Some(found) = &found {
                        after = found.end;
                    }
                    found.unwrap_or(0..0)
                })
                .collect()
        })
        .unwrap_or_default();
    let active = active_of(value.get("activeParameter"));
    Some((
        Signature {
            label,
            documentation: documentation(value.get("documentation")),
            parameters,
        },
        active,
    ))
}

/// A `textDocument/signatureHelp` answer; `None` for no answer or no signatures.
///
/// The active parameter is the active signature's own when it names one, else the answer's.
/// Omitted or out of range, it is the first parameter when the signature has any (as the
/// protocol says); an explicit `null` means none is active.
pub(crate) fn signatures_of(answer: &Value) -> Option<Signatures> {
    let parsed: Vec<(Signature, Active)> = answer
        .get("signatures")?
        .as_array()?
        .iter()
        .filter_map(signature_of)
        .collect();
    if parsed.is_empty() {
        return None;
    }
    let active_signature = answer
        .get("activeSignature")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n < parsed.len())
        .unwrap_or(0);
    let top = active_of(answer.get("activeParameter"));
    let (signature, own) = &parsed[active_signature];
    let count = signature.parameters.len();
    let chosen = if *own == Active::Unsaid { top } else { *own };
    let active_parameter = match chosen {
        Active::Null => None,
        Active::At(n) if (n as usize) < count => Some(n as usize),
        _ => (count > 0).then_some(0),
    };
    Some(Signatures {
        signatures: parsed.into_iter().map(|(signature, _)| signature).collect(),
        active_signature,
        active_parameter,
    })
}

#[cfg(test)]
mod tests;
