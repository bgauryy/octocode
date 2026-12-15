//! A source judged part by part, answered in one row: every part (a unit
//! of the text, [`super::scout`]) is asked every question, and the parts'
//! answers combine into one answer per question that names the lines of its
//! deciding part. The rule per question type:
//!
//! - `noul`: the highest part (a fact stated anywhere in the source holds
//!   for the source); a no below a yes ([`YES`]) names its highest part's
//!   lines in `details` only, since no part decided it;
//! - `score`: the highest level, for the same reason;
//! - `choice`: the label of the most confident part that did not abstain.
//!   A part abstains when it chose `unknown`, a label a caller may offer for
//!   "this text does not say": a part that lacks the evidence says nothing
//!   about the source, so many of them never outvote the one that holds it.
//!   Only when every part abstained is the answer `unknown`. Each label's
//!   share of the parts is its probability, so a disagreement stays visible.
//!
//! Every part's own answers stay in the row (`sections`), ranked by their
//! highest `noul`, and the row's read opens the parts judged yes
//! ([`bands`]).
use super::reply;
use super::units::UnitSpend;
use octocode_contract_types::ErrorCode;
use serde_json::{Map, Value, json};

/// A `noul` answer at or above this is a yes: its part is worth reading.
/// The provider documents 0.7 and 0.3 as the starting thresholds: at or
/// above 0.7 yes, below 0.3 no ([`NO`]), between them the evidence does not
/// settle the question (docs.typesafe.ai, noul thresholds). 0.5 is unsure,
/// not a yes.
pub(super) const YES: f64 = 0.7;

/// Below this a `noul` answer is a no; from it up to [`YES`] it is
/// unsettled.
pub(super) const NO: f64 = 0.3;

/// A row answered whole: its output, and, while its usage is still to be
/// stated ([`Self::finish`]), what its requests spent.
pub struct Combined {
    pub output: Value,
    pub spent: Option<Spent>,
}

/// What a combined row's requests spent: each request with its identity,
/// so an identical request of a sibling row is billed once, how many the
/// window refused, and the price the row was admitted at.
pub struct Spent {
    pub spends: Vec<UnitSpend>,
    pub refused: u64,
    pub price: Option<reply::Price>,
}

impl Combined {
    /// The row's data with its usage: the spend that stayed with its
    /// requests, summed once, and its price.
    pub(super) fn finish(self) -> Value {
        let mut output = self.output;
        let Some(spent) = self.spent else {
            return output;
        };
        let sum = |count: fn(&UnitSpend) -> u64| {
            spent
                .spends
                .iter()
                .fold(0_u64, |sum, spend| sum.saturating_add(count(spend)))
        };
        let calls = sum(|spend| spend.calls);
        let mut request_ids = Vec::new();
        for id in spent
            .spends
            .iter()
            .filter(|spend| spend.calls > 0)
            .flat_map(|spend| spend.request_ids.iter())
        {
            if !request_ids.contains(id) {
                request_ids.push(id.clone());
            }
        }
        output["usage"] = reply::evaluation_usage(
            sum(|spend| spend.input_tokens),
            sum(|spend| spend.output_tokens),
            calls,
            spent.refused.min(calls),
            &request_ids,
        );
        reply::disclose_reuse(
            &mut output,
            spent.spends.iter().filter_map(|spend| spend.reused_after),
        );
        reply::priced(&mut output, spent.price);
        output
    }
}

/// One judged part of a source: its target lines, its kind when it is a
/// fragment of a cut block, and each question's outcome, in question order
/// (`None`: not assessed).
pub(super) struct JudgedSection {
    /// Where the part sits in the source: its lines.
    pub target: Value,
    pub kind: Option<String>,
    pub cells: Vec<Option<Value>>,
}

impl JudgedSection {
    /// The part's target lines.
    pub(super) fn lines(&self) -> &Value {
        &self.target["lines"]
    }
}

/// The row over `sections`: one answer per question ([`combine`]), the
/// parts ranked ([`parts`]) and the coverage. A question no part answered
/// becomes an error cell carrying its parts' code, next to the answered
/// ones; when no question was answered, the one reason they failed for
/// (`Err`), their code when they agree.
pub(super) fn answered(
    row: &super::Row,
    sections: Vec<JudgedSection>,
) -> Result<Value, (ErrorCode, String)> {
    let mut answers = Map::new();
    let mut failures = Vec::new();
    for (index, (key, question)) in row.keys.iter().zip(&row.questions).enumerate() {
        match combine(question, &sections, index) {
            Some(answer) => {
                answers.insert(key.clone(), answer);
            }
            None => {
                let (code, message) = unanswered(&sections, index);
                answers.insert(
                    key.clone(),
                    json!({"status":"error","error":{"errorCode":code,"error":message}}),
                );
                failures.push((code, message));
            }
        }
    }
    if failures.len() == row.keys.len() {
        let code = failures
            .first()
            .map(|(code, _)| *code)
            .filter(|code| failures.iter().all(|(other, _)| other == code))
            .unwrap_or(ErrorCode::ClassificationContextFailed);
        let message = failures
            .first()
            .map(|(_, message)| message.clone())
            .unwrap_or_default();
        return Err((code, message));
    }
    let mut coverage = coverage(&sections);
    let parts = parts(row, sections);
    // The parts a summary holds back, counted as a `sections` row counts them.
    let quiet = parts
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| super::units::is_quiet(&part["answers"]))
        .count();
    if quiet > 0 {
        coverage["quiet"] = json!(quiet);
    }
    Ok(Value::Object(Map::from_iter([
        ("answers".into(), Value::Object(answers)),
        ("coverage".into(), coverage),
        ("sections".into(), parts),
    ])))
}

/// Every part as the part of the source it is, ranked: highest `noul`
/// first, parts without one after them in source order. Each states where
/// it sits and its own outcome for every question, so no second, billed
/// call is needed to learn every place.
fn parts(row: &super::Row, sections: Vec<JudgedSection>) -> Value {
    let mut parts = sections
        .into_iter()
        .map(|section| {
            let mut cells = section.cells.into_iter();
            let answers =
                row.keys
                    .iter()
                    .map(|key| {
                        let cell = cells.next().flatten().unwrap_or_else(
                            || json!({"status":"unassessed","reason":"Not assessed."}),
                        );
                        (key.clone(), cell)
                    })
                    .collect::<Map<_, _>>();
            let mut part = Map::new();
            part.insert("target".into(), section.target);
            part.insert("answers".into(), Value::Object(answers));
            if let Some(kind) = section.kind {
                part.insert("kind".into(), Value::String(kind));
            }
            let part = Value::Object(part);
            (top_noul(&part), part)
        })
        .collect::<Vec<_>>();
    parts.sort_by(|a, b| b.0.total_cmp(&a.0));
    Value::Array(parts.into_iter().map(|(_, part)| part).collect())
}

/// A part's highest `noul` answer, else below every probability.
pub(super) fn top_noul(part: &Value) -> f64 {
    part["answers"]
        .as_object()
        .into_iter()
        .flat_map(Map::values)
        .filter_map(|cell| cell["answer"]["noul"].as_f64().or(cell["noul"].as_f64()))
        .fold(-1.0, f64::max)
}

/// Why question `index` has no answer: the code and message of the first
/// part error that was neither the window's refusal nor a cap that stopped
/// its splits, else the window's refusal, else the first error, else that no
/// part was assessed.
fn unanswered(sections: &[JudgedSection], index: usize) -> (ErrorCode, String) {
    let errors = sections
        .iter()
        .filter_map(|section| section.cells.get(index)?.as_ref())
        .filter(|cell| cell["status"] == "error")
        .filter_map(|cell| {
            let code =
                serde_json::from_value::<ErrorCode>(cell["error"]["errorCode"].clone()).ok()?;
            let message = cell["error"]["error"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            Some((code, message))
        })
        .collect::<Vec<_>>();
    // A spent cap only stops the splits of what the window refused: it is no
    // reason of its own, so the refusal stays the question's.
    let window = |code: ErrorCode| {
        matches!(
            code,
            ErrorCode::ClassificationStateTooLarge | ErrorCode::ClassificationOverBudget
        )
    };
    errors
        .iter()
        .find(|(code, _)| !window(*code))
        .or_else(|| {
            errors
                .iter()
                .find(|(code, _)| *code == ErrorCode::ClassificationStateTooLarge)
        })
        .or_else(|| errors.first())
        .cloned()
        .unwrap_or_else(|| {
            (
                ErrorCode::ClassificationContextFailed,
                "No section was assessed for this question.".to_owned(),
            )
        })
}

/// Question `index`'s answered parts: each one's lines and answer.
fn answered_in(sections: &[JudgedSection], index: usize) -> Vec<(&Value, &Value)> {
    sections
        .iter()
        .filter_map(|section| {
            let cell = section.cells.get(index)?.as_ref()?;
            (cell["status"] == "answered").then(|| (section.lines(), &cell["answer"]))
        })
        .collect()
}

/// The section whose `field` is highest; the first of equals, in source order.
fn highest<'a>(answers: &[(&'a Value, &'a Value)], field: &str) -> Option<(&'a Value, &'a Value)> {
    answers.iter().copied().reduce(|best, next| {
        if next.1[field].as_f64() > best.1[field].as_f64() {
            next
        } else {
            best
        }
    })
}

/// One answer for `question` from every section's answer to it; `None` when
/// no section answered.
fn combine(question: &Value, sections: &[JudgedSection], index: usize) -> Option<Value> {
    let answers = answered_in(sections, index);
    let kind = question["type"].as_str()?;
    let combined = match kind {
        "noul" => {
            let (lines, answer) = highest(&answers, "noul")?;
            // Below a yes the section is only the strongest weak one, derived
            // rather than picked: `details` states it, a summary does not,
            // and it never narrows the read.
            json!({"noul":answer["noul"],"lines":lines})
        }
        "score" => {
            let (lines, answer) = highest(&answers, "score")?;
            let mut combined = answer.clone();
            combined["lines"] = lines.clone();
            // A section cell carries no legend; the row's answer does.
            combined["legend"] = question["criteria"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(level, criterion)| (level.to_string(), criterion.clone()))
                .collect::<Map<_, _>>()
                .into();
            combined
        }
        "choice" => decide(question, &answers)?,
        _ => return None,
    };
    Some(combined)
}

/// Whether a choice of `label` abstains: `unknown` is a label a caller may
/// offer for evidence the text does not hold, so a part that chose it has no
/// answer. No label is ever added for it: the provider documents a companion
/// `noul` ("does any option fit?") for absence, since a choice always picks
/// one of its labels.
pub(super) fn abstains(label: &str) -> bool {
    label.eq_ignore_ascii_case("unknown")
}

/// The label of the most confident section that did not abstain (the first
/// in source order among equals), or, when every section abstained, the
/// abstention; each label's share of the sections as its probability, and
/// the lines of the deciding section. An answer every section abstained on
/// decides no lines.
fn decide(question: &Value, answers: &[(&Value, &Value)]) -> Option<Value> {
    let labels = question["criteria"].as_object()?;
    let total = answers.len();
    let chosen: Vec<_> = answers
        .iter()
        .copied()
        .filter(|(_, answer)| answer["choice"].as_str().is_some())
        .collect();
    let substantive: Vec<_> = chosen
        .iter()
        .copied()
        .filter(|(_, answer)| {
            answer["choice"]
                .as_str()
                .is_some_and(|label| !abstains(label))
        })
        .collect();
    let deciding = if substantive.is_empty() {
        highest(&chosen, "confidence")?
    } else {
        highest(&substantive, "confidence")?
    };
    let count = |label: &str| {
        answers
            .iter()
            .filter(|(_, answer)| answer["choice"] == label)
            .count()
    };
    // To the provider's own two decimals; a minority never rounds to none.
    let share = |votes: usize| {
        let share = (votes as f64 / total as f64 * 100.0).round() / 100.0;
        if votes > 0 { share.max(0.01) } else { share }
    };
    let probabilities: Map<String, Value> = labels
        .keys()
        .map(|label| (label.clone(), json!(share(count(label)))))
        .collect();
    let (lines, answer) = deciding;
    let mut combined = json!({"choice": answer["choice"], "probabilities": probabilities});
    if let Some(confidence) = answer["confidence"].as_f64() {
        combined["confidence"] = json!(confidence);
    }
    if !substantive.is_empty() {
        combined["lines"] = lines.clone();
    }
    Some(combined)
}

/// The row's coverage, counted as a `sections` resource counts it: outcomes
/// are per section and question.
fn coverage(sections: &[JudgedSection]) -> Value {
    let mut counts = [0usize; 4];
    for cell in sections.iter().flat_map(|section| &section.cells) {
        let slot = match cell.as_ref().and_then(|cell| cell["status"].as_str()) {
            Some("answered") => 0,
            Some("error") => 1,
            Some("unsupported") => 2,
            _ => 3,
        };
        counts[slot] += 1;
    }
    let mut coverage = json!({"totalSections":sections.len(),"answered":counts[0]});
    for (name, count) in [
        ("error", counts[1]),
        ("unsupported", counts[2]),
        ("unassessed", counts[3]),
    ] {
        if count > 0 {
            coverage[name] = json!(count);
        }
    }
    coverage
}

/// Whether `answer` decides what a read opens: any answer but a `noul`
/// below a yes, which decides nothing to read.
pub(super) fn decides_read(answer: &Value) -> bool {
    answer["noul"].as_f64().is_none_or(|noul| noul >= YES)
}

/// The deciding lines of `answers`, adjacent spans merged: every answer that
/// names lines and decides a read ([`decides_read`]).
fn deciding_lines<'a>(answers: impl IntoIterator<Item = &'a Value>) -> Vec<(u64, u64)> {
    named_lines(answers.into_iter().filter(|answer| decides_read(answer)))
}

/// The lines a read of `answers` cites: their deciding lines
/// ([`deciding_lines`]); with none, the lines a `noul` no names, the part or
/// section that came nearest to a yes, so the negative is checked where it
/// was closest. Empty when no answer names lines.
pub(super) fn read_lines<'a>(
    answers: impl IntoIterator<Item = &'a Value> + Clone,
) -> Vec<(u64, u64)> {
    let deciding = deciding_lines(answers.clone());
    if deciding.is_empty() {
        named_lines(answers)
    } else {
        deciding
    }
}

/// The lines `answers` name, adjacent spans merged.
fn named_lines<'a>(answers: impl IntoIterator<Item = &'a Value>) -> Vec<(u64, u64)> {
    let mut lines: Vec<(u64, u64)> = answers
        .into_iter()
        .filter_map(|answer| {
            let lines = &answer["lines"];
            Some((lines["startLine"].as_u64()?, lines["endLine"].as_u64()?))
        })
        .collect();
    lines.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (start, end) in lines {
        match merged.last_mut() {
            Some(last) if start <= last.1.saturating_add(1) => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// A combined row's parts by the band their highest `noul` falls in
/// ([`YES`], [`NO`]), as line ranges (adjacent parts merged, each range its
/// own), and the parts its answers name.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Bands {
    /// Parts judged yes: what a read opens first.
    pub yes: Vec<(u64, u64)>,
    /// Parts the evidence does not settle: read apart.
    pub unsettled: Vec<(u64, u64)>,
    /// How many parts are a no.
    pub no: usize,
    /// The part each answer names: on a row that asks no `noul` the parts
    /// that decide, else each question's highest part, the nearest miss.
    pub named: Vec<(u64, u64)>,
}

/// The bands of `output`'s parts ([`Bands`]). A row that asks no `noul`
/// has its named parts as its yes.
pub(super) fn bands(output: &Value) -> Bands {
    let parts = output["sections"].as_array().map_or(&[][..], Vec::as_slice);
    let named = named_lines(
        output["answers"]
            .as_object()
            .into_iter()
            .flat_map(Map::values),
    );
    if parts.iter().all(|part| top_noul(part) < 0.0) {
        return Bands {
            yes: named.clone(),
            named,
            ..Bands::default()
        };
    }
    let (mut yes, mut unsettled, mut no) = (Vec::new(), Vec::new(), 0);
    for part in parts {
        let lines = json!({"lines": part["target"]["lines"]});
        match top_noul(part) {
            noul if noul >= YES => yes.push(lines),
            noul if noul >= NO => unsettled.push(lines),
            _ => no += 1,
        }
    }
    Bands {
        yes: named_lines(&yes),
        unsettled: named_lines(&unsettled),
        no,
        named,
    }
}

#[cfg(test)]
mod tests;
