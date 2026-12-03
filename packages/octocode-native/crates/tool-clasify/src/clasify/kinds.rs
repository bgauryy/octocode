//! A repetitive text (a log) as its kinds of line. Lines that differ only in
//! numbers that vary widely (timestamps, ids, durations) are one kind: its
//! first line stands for all of them, with how many lines it stands for. A
//! number that takes few distinct values across such lines (a status, a
//! level, an exit code) tells kinds apart: a status that is `200` on a
//! thousand lines and `500` on one is two kinds, each with its own first
//! line. Nothing is guessed about what a line means: digits are the only
//! thing compared.
use serde_json::{Value, json};
use std::collections::HashMap;

/// A number with at most this many distinct values across the lines of one
/// shape tells kinds apart; one with more is an identifier or a measure.
const DISTINCT_VALUES: usize = 8;

/// One kind of line.
pub(super) struct Kind {
    /// The 1-based line the kind first appears on.
    pub line: usize,
    /// What the judge reads of it.
    pub state: Value,
}

/// A line with every run of ASCII digits as one `#`, and the runs.
fn masked(line: &str) -> (String, Vec<&str>) {
    let mut shape = String::with_capacity(line.len());
    let mut numbers = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let (before, digits) = rest.split_at(start);
        shape.push_str(before);
        shape.push('#');
        let end = digits
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(digits.len());
        let (number, after) = digits.split_at(end);
        numbers.push(number);
        rest = after;
    }
    shape.push_str(rest);
    (shape, numbers)
}

/// The kinds of line of `text`, in the order they first appear; blank lines
/// are no kind.
pub(super) fn kinds(text: &str) -> Vec<Kind> {
    let lines = text
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(at, line)| (at + 1, line, masked(line)))
        .collect::<Vec<_>>();
    // Per shape and number: its distinct values, or `None` once it took
    // more than [`DISTINCT_VALUES`].
    let mut values = HashMap::<&str, Vec<Option<Vec<&str>>>>::new();
    for (_, _, (shape, numbers)) in &lines {
        let slots = values
            .entry(shape.as_str())
            .or_insert_with(|| vec![Some(Vec::new()); numbers.len()]);
        for (slot, number) in slots.iter_mut().zip(numbers) {
            if let Some(seen) = slot
                && !seen.contains(number)
            {
                if seen.len() == DISTINCT_VALUES {
                    *slot = None;
                } else {
                    seen.push(number);
                }
            }
        }
    }
    // A kind is a shape and the values of its few-valued numbers.
    let mut order: Vec<(usize, &str, usize)> = Vec::new();
    let mut known = HashMap::<(&str, Vec<&str>), usize>::new();
    for (line, text, (shape, numbers)) in &lines {
        let telling = values[shape.as_str()]
            .iter()
            .zip(numbers)
            .filter(|(slot, _)| slot.is_some())
            .map(|(_, number)| *number)
            .collect::<Vec<_>>();
        match known.get(&(shape.as_str(), telling.clone())) {
            Some(&index) => order[index].2 += 1,
            None => {
                known.insert((shape.as_str(), telling), order.len());
                order.push((*line, text, 1));
            }
        }
    }
    order
        .into_iter()
        .map(|(line, text, count)| {
            let mut state = json!({"line": line, "text": text});
            if count > 1 {
                state["lines"] = json!(count);
            }
            Kind { line, state }
        })
        .collect()
}

#[cfg(test)]
mod tests;
