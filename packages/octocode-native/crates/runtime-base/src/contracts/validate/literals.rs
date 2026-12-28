use serde_json::{Number, Value};

/// A value outside its allowed literals: the message names the value sent,
/// the literal a near miss means and every allowed value, so a wrong
/// view/role/entryType is self-correcting. The issue's path names the field.
pub(super) fn enum_message(
    received: Option<&Value>,
    literals: &[Value],
    replaced: Option<&Value>,
) -> String {
    let allowed = literals
        .iter()
        .map(|literal| {
            literal
                .as_str()
                .map_or_else(|| literal.to_string(), str::to_owned)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let meant = received
        .and_then(Value::as_str)
        .map(|sent| meant(sent, literals, replaced))
        .filter(|meant| !meant.is_empty())
        .map(|meant| format!("use {}; ", quoted_choice(&meant)))
        .unwrap_or_default();
    const MAX_SHOWN_VALUE_CHARS: usize = 120;
    let sent = received.map_or_else(String::new, |value| {
        let rendered = value.to_string();
        if rendered.chars().count() > MAX_SHOWN_VALUE_CHARS {
            let shown: String = rendered.chars().take(MAX_SHOWN_VALUE_CHARS).collect();
            format!(" {shown}...")
        } else {
            format!(" {rendered}")
        }
    });
    format!("Value{sent} is outside the allowed enum; {meant}allowed: {allowed}")
}

/// `"a"`, `"a" or "b"`, `"a", "b" or "c"`.
fn quoted_choice(names: &[String]) -> String {
    let quoted = names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// Words other tools use for a literal of an enum (`tags` / `branches` for
/// `ghStructure`'s `refs`, `gh pr diff` for a pull request's `patches`),
/// applied only when the enum declares the target literal and not the word
/// sent.
const FOREIGN_LITERALS: &[(&str, &str)] = &[
    ("tag", "refs"),
    ("tags", "refs"),
    ("branch", "refs"),
    ("branches", "refs"),
    ("diff", "patches"),
    ("diffs", "patches"),
    ("size", "bytes"),
    ("updated", "pushedAt"),
    ("updatedAt", "pushedAt"),
    ("incomingCalls", "callers"),
    ("outgoingCalls", "callees"),
];

/// The literals `sent` means. First the value the contract says a former
/// one is now (`x-replacedValues`, in any case or separator style). For an
/// ecosystem enum, what the contract's names for ecosystems say
/// ([`ecosystems`]): all of them when one spans several distributions. Else a
/// foreign word whose target this enum declares, else the nearest spelling,
/// else the one literal it is the start of (`rocky` for `Rocky Linux`), shares
/// its words with (`findReferences` for `references`) or is short for (`defn`
/// for `definition`). None for a word nothing explains: no literal is a guess.
pub(super) fn meant(sent: &str, literals: &[Value], replaced: Option<&Value>) -> Vec<String> {
    let names = || literals.iter().filter_map(Value::as_str);
    if let Some(now) = replaced
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .find(|(former, _)| super::repair::same_name(former, sent))
        .and_then(|(_, now)| now.as_str())
        .filter(|now| names().any(|name| name == *now))
    {
        return vec![now.to_owned()];
    }
    if let Some(named) = ecosystems(sent, literals) {
        return named;
    }
    if let Some((_, target)) = FOREIGN_LITERALS.iter().find(|(word, target)| {
        super::repair::same_name(word, sent)
            && names().any(|name| name == *target)
            && !names().any(|name| super::repair::same_name(name, word))
    }) {
        return vec![(*target).to_owned()];
    }
    if let Some(site) = super::repair::registry_site(&sent.to_ascii_lowercase())
        && let Some(literal) = names().find(|name| name.eq_ignore_ascii_case(site))
    {
        return vec![literal.to_owned()];
    }
    if let Some(near) = super::repair::closest(sent, names()) {
        return vec![near.to_owned()];
    }
    let folded = |text: &str| text.to_ascii_lowercase();
    let start = folded(sent);
    let starting = names()
        .filter(|name| start.len() >= 3 && folded(name).starts_with(&start))
        .collect::<Vec<_>>();
    for meant in [
        starting,
        super::repair::sharing_words(sent, names()),
        super::repair::short_for(sent, names()),
    ] {
        if let [only] = meant.as_slice() {
            return vec![(*only).to_owned()];
        }
    }
    Vec::new()
}

/// The ecosystems `sent` names where `literals` is an ecosystem enum (it lists
/// every registry the contract reads): those of the contract's purl type of that
/// name (`cargo`, `golang`, `deb`), else the one GitHub's advisories call so
/// (`rust`, `actions`), as far as the enum holds them.
fn ecosystems(sent: &str, literals: &[Value]) -> Option<Vec<String>> {
    let holds = |one: &String| literals.iter().any(|literal| literal == one.as_str());
    let known = &crate::contracts::security::security_contract()
        .ok()?
        .ecosystems;
    if !known.registry_readers.iter().all(holds) {
        return None;
    }
    let word = sent.to_ascii_lowercase();
    let named = match known.purl_types.get(&word) {
        Some(named) => named.clone(),
        None => vec![known.github_ecosystems.get(&word)?.clone()],
    };
    let held = named.into_iter().filter(holds).collect::<Vec<_>>();
    (!held.is_empty()).then_some(held)
}

/// JSON Schema compares numeric values, independently of JSON integer/float spelling.
pub(super) fn equivalent(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => {
            let left = integral_number(left).unwrap_or_else(|| left.clone());
            let right = integral_number(right).unwrap_or_else(|| right.clone());
            left == right
        }
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| equivalent(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .all(|(key, left)| right.get(key).is_some_and(|right| equivalent(left, right)))
        }
        _ => left == right,
    }
}

/// Convert only exactly representable integral floats; never round an integer via f64.
pub(super) fn integral_number(number: &Number) -> Option<Number> {
    if !number.is_f64() {
        return None;
    }
    let number = number.as_f64()?;
    if !number.is_finite() || number.fract() != 0.0 {
        return None;
    }
    let magnitude = integral_magnitude(number.abs())?;
    if number.is_sign_negative() && magnitude != 0 {
        0_i64.checked_sub_unsigned(magnitude).map(Number::from)
    } else {
        Some(Number::from(magnitude))
    }
}

/// The exact integer an integral, finite, non-negative float holds, read
/// from its bits: `None` past `u64::MAX`, never a rounded or saturated value.
fn integral_magnitude(number: f64) -> Option<u64> {
    const FRACTION_BITS: u32 = 52;
    let bits = number.to_bits();
    let fraction = bits & ((1_u64 << FRACTION_BITS) - 1);
    let biased = i64::try_from(bits >> FRACTION_BITS).ok()?;
    if biased == 0 {
        // Zero or subnormal; an integral subnormal is zero.
        return Some(0);
    }
    let significand = fraction | (1_u64 << FRACTION_BITS);
    // value = significand * 2^(biased - 1023 - 52)
    let shift = biased - 1023 - i64::from(FRACTION_BITS);
    if shift < 0 {
        // Integral, so the dropped bits are zero.
        return Some(significand >> u32::try_from(-shift).ok()?);
    }
    let shift = u32::try_from(shift).ok()?;
    let value = significand.checked_shl(shift)?;
    (value >> shift == significand).then_some(value)
}
