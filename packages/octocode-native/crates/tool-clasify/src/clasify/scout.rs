//! A text source judged part by part: the default for a whole file, a range
//! selection or a URL capture. The text is cut into units at its own edges
//! (a declaration with its doc comment, a Markdown section, a diff hunk, a
//! paragraph or an indented body), every unit is asked every question, and
//! the units are packed into as few provider requests as the provider's
//! windows take ([`crate::selection::judge::UnitCall`]): one for a text that
//! fits them, each question naming its unit by id and lines
//! (docs.typesafe.ai: "ask many questions about the same state in one
//! request"). The answers combine as a sectioned source's do
//! ([`super::combined`]): each question's highest unit, and every unit's own
//! answers, ranked; `next.read` opens the units judged yes, their union.
//!
//! A unit gathers the text's blocks until it holds its share of the text:
//! the text over the count that balances what a unit costs (its questions in
//! the request, its part in the reply) against what reading one costs, the
//! square root of the text over a unit's cost, at most the units its
//! requests may hold ([`PACKED_UNITS`] per request the text needs); never
//! less than asking about it costs, so no unit is cheaper to read than to
//! ask about. A
//! block is never cut to keep a unit at its share; only one longer than a
//! request's room beside the questions is cut at a line, and the next unit
//! says it carries it on. A unit the provider's window still refuses is
//! halved and judged again, and the reply names every unit cut so.
//!
//! Measured in the review of 2026-12-05 (10 public files, two predicates,
//! declaration units packed in one request): the units judged 0.7 or more
//! held 1,129 of the 1,617 lines the answers cited, in 2,941 lines against
//! 4,579 for one hull per answer of the text judged whole.
//!
//! [`PACKED_UNITS`]: crate::selection::judge::PACKED_UNITS
use super::combined::{self, Combined, JudgedSection};
use super::locate::{block_ends, lines::file_lines, lines::without_gaps};
use super::{Row, RowOutcome, Target, reply};
use crate::judgment::shared::Evaluations;
use crate::judgment::{ClassificationError, Evaluator, RequestCap};
use crate::selection::judge::{PACKED_UNITS, Unit as Sent, UnitAnswers, UnitCall};
use crate::source_capture::{self, Captured, SourceReader};
use octocode_contract_types::ErrorCode;
use octocode_providers::classification::gate::GateLease;
use octocode_runtime_base::execution::ExecutionContext;
use serde_json::{Value, json};

/// The field of a unit's state that holds its text.
const TEXT: &str = "text";

/// A text cut into units, ready to judge.
pub(super) struct Scouted {
    units: Vec<Part>,
    /// What the judge reads beside every unit, unjudged: the source the
    /// units are parts of, then the row's own context.
    context: String,
    /// The source as its capture names it ([`named`]): what a unit packed
    /// beside another source's units says it is part of ([`packed`]).
    named: String,
    /// The source is a selection of `ranges`: its lines are the file's, so
    /// an answer names them even when the selection is one unit.
    ranged: bool,
    /// The judged text's lines with their file line numbers, for counting
    /// what a read of some of them returns.
    lines: Vec<(usize, usize)>,
}

/// One unit: its first and last file line, the state the judge reads of it
/// in a packed request, the state it is sent as alone, whether it carries
/// on a block the unit before it was cut in, and which of the sources judged
/// together it is part of ([`packed`]; 0 for a source judged alone).
struct Part {
    lines: (usize, usize),
    state: Value,
    alone: Value,
    carried: bool,
    owner: usize,
}

/// The units `target`'s captured `state` is judged in for `row`'s questions,
/// or `None` when no answer could name lines: a target that is not a source,
/// a state that is not text, a selection of `ranges` whose text does not
/// hold exactly the lines they name, or no `noul`, `choice` or `score`
/// question.
pub(super) fn scout(
    target: &Target,
    state: &Value,
    row: &Row,
    evaluator: &Evaluator,
) -> Option<Scouted> {
    let Target::Source(source) = target else {
        return None;
    };
    if !row
        .questions
        .iter()
        .any(|question| matches!(question["type"].as_str(), Some("noul" | "choice" | "score")))
    {
        return None;
    }
    let text = state.get(TEXT)?.as_str()?;
    let at = file_lines(source, text)?;
    // The source response gate screened the whole source before this cut.
    let gapped = without_gaps(text, &at);
    let lines: Vec<&str> = gapped.text.split_inclusive('\n').collect();
    if lines.is_empty() {
        return None;
    }
    let path = source_path(source);
    let named = named(&state["source"]);
    let context = scope(&named, row.context.as_deref());
    let ends = edges(&lines, &gapped.text, &path, &gapped.gaps);
    let widths: Vec<usize> = lines
        .iter()
        .map(|line| octocode_engine::json_size::string_body_units(line))
        .collect();
    let total = widths.iter().sum::<usize>();
    // What one unit costs to ask: every question, aimed at it.
    let probe = json!({"lines": format!("{0}-{0}", at.len()), "text": ""});
    let ask = crate::selection::judge::unit_ask_bytes(&row.questions, &probe);
    let long = row.long_context == Some(true);
    // One request's room for the units' text beside one question: a unit
    // larger than it could never be judged, so a block past it is cut.
    let room = evaluator
        .request_fit(row.model.as_deref(), long)
        .bytes
        .saturating_sub(ask)
        .max(1);
    let requests = total.div_ceil(room).max(1);
    let most_units = PACKED_UNITS.saturating_mul(requests);
    // How many units balance what each one costs (its questions in the
    // request, its part in the reply) against what reading one costs (the
    // text over the count): the square root of the text over a unit's cost,
    // as many as the text's requests hold at most.
    let reply = part_reply_chars(row, at.len());
    let balanced = (total / ask.saturating_add(reply).max(1)).isqrt().max(1);
    let mut share = ask.max(total.div_ceil(balanced.min(most_units))).max(1);
    let mut cuts = cut(&widths, &ends, share, room);
    // Blocks end units before their share: gather them into fewer until
    // the text's requests hold them.
    while cuts.len() > most_units && share < total {
        share = share.saturating_add(share.div_ceil(4));
        cuts = cut(&widths, &ends, share, room);
    }
    let units = cuts
        .into_iter()
        .map(|(start, end, carried)| {
            let first = gapped.at[start];
            let last = gapped.at[end];
            let text: String = lines[start..=end].concat();
            part((first, last), text, carried, &context)
        })
        .collect();
    let numbered = lines
        .iter()
        .zip(&gapped.at)
        .map(|(line, &number)| (number, line.chars().count()))
        .collect();
    Some(Scouted {
        units,
        lines: numbered,
        context,
        named,
        ranged: source["query"].get("ranges").is_some(),
    })
}

/// The source the units are parts of, as its capture names it
/// (`captured`: a workspace path, a repository file, a URL; never an
/// absolute local path).
fn named(captured: &Value) -> String {
    let path = captured["path"].as_str();
    match (captured["repository"].as_str(), path) {
        (Some(repository), Some(path)) => format!("{repository}/{path}"),
        _ => path
            .or_else(|| captured["url"].as_str())
            .unwrap_or_default()
            .to_owned(),
    }
}

/// What the judge reads beside every unit: the source the units are parts
/// of ([`named`]), then the row's `context`. Identical texts of two files
/// are then two requests, each judged as its own file.
fn scope(named: &str, context: Option<&str>) -> String {
    match context {
        Some(context) => format!("Source: {named}\n{context}"),
        None => format!("Source: {named}"),
    }
}

/// The characters one unit's part adds to the row: its lines, as wide as
/// the text's last line `lines`, and a probability for each question.
fn part_reply_chars(row: &Row, lines: usize) -> usize {
    let answers = row
        .keys
        .iter()
        .map(|key| (key.clone(), json!({"noul": 0.99})))
        .collect::<serde_json::Map<_, _>>();
    let part = json!({
        "target": {"lines": {"startLine": lines, "endLine": lines}},
        "answers": answers,
    });
    serde_json::to_vec(&part).map_or(0, |bytes| bytes.len())
}

/// A unit of lines `first..=last` holding `text`, judged beside `context`.
fn part((first, last): (usize, usize), text: String, carried: bool, context: &str) -> Part {
    let state = json!({"lines": format!("{first}-{last}"), TEXT: text});
    let alone = super::rows::scoped(super::rows::contextual_state(&state, Some(context)));
    Part {
        lines: (first, last),
        state,
        alone,
        carried,
        owner: 0,
    }
}

/// The path that names `source`'s language: its file's, else its URL's.
fn source_path(source: &Value) -> std::path::PathBuf {
    let named = source["query"]["path"]
        .as_str()
        .or_else(|| source["url"].as_str())
        .unwrap_or_default();
    std::path::PathBuf::from(named.split(['?', '#']).next().unwrap_or_default())
}

/// Where a unit may end after each of `lines` and how strongly
/// ([`block_ends`]), with the edges a file's own structure adds: before a
/// declaration (its doc comment and attributes included) as strongly as
/// before a second-level heading, a top-level one as before a first-level
/// heading; before a patch's file header and each hunk; and before every
/// gap of a range selection, which no unit spans (`gaps`: the line each
/// gap precedes).
fn edges(
    lines: &[&str],
    text: &str,
    path: &std::path::Path,
    gaps: &[(usize, &str)],
) -> Vec<Option<u8>> {
    let mut ends = block_ends(lines);
    let mut raise = |index: usize, rank: u8| {
        if let Some(before) = index.checked_sub(1).and_then(|before| ends.get_mut(before)) {
            *before = Some(before.map_or(rank, |known| known.max(rank)));
        }
    };
    let starts = octocode_engine::text::line_starts(text);
    let declarations = crate::source_sections::declarations(text, path);
    for declaration in &declarations {
        let line =
            octocode_engine::text::line_at(&starts, declaration.bytes.start).saturating_sub(1);
        let nested = declarations.iter().any(|outer| {
            outer.bytes.start < declaration.bytes.start && declaration.bytes.end <= outer.bytes.end
        });
        raise(line, if nested { 5 } else { 6 });
    }
    for (index, line) in lines.iter().enumerate() {
        if line.starts_with("diff --git ") {
            raise(index, 6);
        } else if line.starts_with("@@ ") {
            raise(index, 5);
        }
    }
    for &(before, _) in gaps {
        raise(before, u8::MAX);
    }
    ends
}

/// The units of lines with `widths` and edges `ends`: each first and last
/// line index and whether it carries on a cut block. A unit gathers lines
/// until it holds `share`, then ends at the strongest edge that leaves it at
/// least half its share (the last of equals), else at the first edge past
/// its share. A block longer than `most` is cut at the line that fills it,
/// and the next unit carries it on. What is left once it fits a share is
/// the last unit. An edge of rank [`u8::MAX`] (a selection's gap) always
/// ends a unit.
fn cut(
    widths: &[usize],
    ends: &[Option<u8>],
    share: usize,
    most: usize,
) -> Vec<(usize, usize, bool)> {
    let mut units = Vec::new();
    let (mut start, mut carried) = (0, false);
    while start < widths.len() {
        let gap = (start..widths.len()).find(|&index| ends[index] == Some(u8::MAX));
        let segment_end = gap.unwrap_or(widths.len() - 1);
        if widths[start..=segment_end].iter().sum::<usize>() <= share {
            units.push((start, segment_end, carried));
            start = segment_end + 1;
            carried = false;
            continue;
        }
        let (mut filled, mut last) = (0usize, start);
        let mut best: Option<(bool, u8, usize)> = None;
        let mut chosen = None;
        for index in start..=segment_end {
            if index > start && filled.saturating_add(widths[index]) > most {
                break;
            }
            filled = filled.saturating_add(widths[index]);
            last = index;
            let Some(rank) = ends[index] else {
                continue;
            };
            let found = (filled.saturating_mul(2) >= share, rank, index);
            if filled <= share {
                best = Some(best.map_or(found, |known| known.max(found)));
            } else {
                chosen = Some(match best {
                    Some((true, _, at)) => at,
                    _ => index,
                });
                break;
            }
        }
        let (end, cut) = match (chosen, best) {
            (Some(end), _) => (end, false),
            (None, Some((_, _, end))) => (end, false),
            (None, None) => (last, true),
        };
        units.push((start, end, carried));
        carried = cut;
        start = end + 1;
    }
    units
}

impl Scouted {
    /// How many units the text is judged in.
    #[cfg(test)]
    pub(super) fn units(&self) -> Vec<(usize, usize)> {
        self.units.iter().map(|part| part.lines).collect()
    }

    /// Count actual selected lines, excluding gaps between requested ranges.
    pub(super) fn preview_scope(&self) -> Value {
        json!({"lines": self.lines.len(), "sections": self.units.len()})
    }

    /// The units as the judge takes them.
    fn sent(&self) -> Vec<Option<Sent<'_>>> {
        self.units
            .iter()
            .map(|part| {
                Some(Sent {
                    state: &part.state,
                    alone: part.alone.clone(),
                })
            })
            .collect()
    }

    /// The state a preview shows: every unit in one packed state, as a text
    /// that fits one request is sent.
    pub(super) fn preview_state(&self) -> Value {
        let units = self
            .units
            .iter()
            .enumerate()
            .map(|(index, part)| (format!("u{}", index + 1), part.state.clone()))
            .collect::<serde_json::Map<_, _>>();
        super::rows::scoped(super::rows::contextual_state(
            &json!({"units": units}),
            Some(&self.context),
        ))
    }

    /// The requests judging every unit sends before any is sent
    /// ([`super::admission::Plan`]).
    pub(super) fn plan(&self, evaluator: &Evaluator, row: &Row) -> super::admission::Plan {
        let sent = self.sent();
        let plan = evaluator.plan_units(&call(row, Some(&self.context), &sent, None));
        super::admission::Plan {
            first: u64::try_from(plan.requests).unwrap_or(u64::MAX),
            at_most: plan.requests_at_most,
            bounded: true,
            units: 1,
            tokens: plan.input_tokens_at_most,
            window: Some(evaluator.request_window(row.long_context == Some(true))),
            basis: Some(evaluator.plan_basis(row.model.as_deref(), row.long_context)),
        }
    }
}

fn call<'a>(
    row: &'a Row,
    context: Option<&'a str>,
    sent: &'a [Option<Sent<'a>>],
    cap: Option<&'a RequestCap>,
) -> UnitCall<'a> {
    UnitCall {
        units: sent,
        questions: &row.questions,
        context,
        model: row.model.as_deref(),
        long_context: row.long_context,
        cap,
        isolate: false,
    }
}

/// A unit's first and last file line.
type Lines = (usize, usize);

/// What judging a source's units sends and answers.
struct Judged {
    sections: Vec<JudgedSection>,
    /// Which source each of `sections` is part of ([`Part::owner`]).
    owners: Vec<usize>,
    spends: Vec<super::units::UnitSpend>,
    refused: u64,
    model: Option<String>,
    /// Units the window refused alone, each halved: its source, its lines
    /// and its halves'.
    split: Vec<(usize, Lines, Vec<Lines>)>,
    /// The first error a unit's question failed with, for its hints.
    failure: Option<ClassificationError>,
}

/// Judge every unit of `scouted`, held to `cap`, and answer the row as a
/// sectioned source is answered ([`combined::answered`]): its `captured`
/// read narrowed to the units judged yes.
#[expect(
    clippy::too_many_arguments,
    reason = "one source's units: its runtime, its capture and its bound"
)]
pub(super) fn judge(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    scouted: Scouted,
    captured: Option<Box<Captured>>,
    cap: Option<&RequestCap>,
    price: reply::Price,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    gate: &GateLease,
    can_resume: bool,
) -> RowOutcome {
    let Scouted {
        units,
        lines: numbered,
        context: scope,
        ranged,
        ..
    } = scouted;
    let judged = judge_units(
        evaluator,
        evaluations,
        row,
        Some(&scope),
        &[scope.as_str()],
        units,
        cap,
        price.ceiling,
        context,
        gate,
        dispatcher,
    );
    finish(
        row,
        judged,
        captured,
        &numbered,
        ranged,
        Some(price),
        dispatcher,
        can_resume,
    )
}

/// One source's row from its `judged` units, answered as a sectioned
/// source is ([`combined::answered`]): its `captured` read narrowed to the
/// units judged yes over its `numbered` lines, at its `price` (`None`: its
/// requests are stated on another source judged beside it, [`packed`]).
#[expect(
    clippy::too_many_arguments,
    reason = "one source's answers: its units, its capture and its price"
)]
fn finish(
    row: &Row,
    judged: Judged,
    captured: Option<Box<Captured>>,
    numbered: &[(usize, usize)],
    ranged: bool,
    price: Option<reply::Price>,
    dispatcher: &dyn SourceReader,
    can_resume: bool,
) -> RowOutcome {
    let calls = judged
        .spends
        .iter()
        .map(|spend| spend.calls)
        .fold(0, u64::saturating_add);
    let mut output = match combined::answered(row, judged.sections) {
        Ok(output) => output,
        Err((code, message)) => {
            // Every question failed alike: the row fails as its units did,
            // with the first failure's hints, counting what they sent. A cap
            // that only stopped the splits of what the window refused is no
            // reason of its own: the refusal stays the row's.
            let (code, message) = if code == ErrorCode::ClassificationOverBudget
                && judged.refused > 0
            {
                (
                    ErrorCode::ClassificationStateTooLarge,
                    "The provider's window refused this source's units, and splitting them stopped at the row's ceiling.".to_owned(),
                )
            } else {
                (code, message)
            };
            let mut error = ClassificationError::new(code, message, "");
            let request_id = judged
                .failure
                .as_ref()
                .and_then(|failure| failure.request_id().map(str::to_owned));
            error.hints = judged
                .failure
                .filter(|failure| failure.code == code)
                .map(|failure| failure.hints)
                .unwrap_or_default();
            error.provider_calls = calls;
            error.reported_usage = Some(Box::new(
                octocode_providers::classification::transport::ReportedUsage {
                    input_tokens: judged
                        .spends
                        .iter()
                        .map(|spend| spend.input_tokens)
                        .fold(0, u64::saturating_add),
                    output_tokens: judged
                        .spends
                        .iter()
                        .map(|spend| spend.output_tokens)
                        .fold(0, u64::saturating_add),
                    known_usage_calls: calls,
                    request_id,
                },
            ));
            return RowOutcome::Judgment {
                judged: Err(error),
                captured,
                assets: None,
                identity: None,
                price,
            };
        }
    };
    if let Some(model) = judged.model {
        output["model"] = json!(model);
    }
    if !judged.split.is_empty() {
        let named = judged
            .split
            .iter()
            .map(|(_, (first, last), halves)| {
                let halves = halves
                    .iter()
                    .map(|(start, end)| format!("{start}-{end}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{first}-{last} into {halves}")
            })
            .collect::<Vec<_>>()
            .join("; ");
        octocode_runtime_base::response::paging::push_warnings(
            &mut output,
            [format!(
                "The provider's window refused {} alone; each was split and its parts judged: lines {named}.",
                octocode_engine::text::counted(
                    u64::try_from(judged.split.len()).unwrap_or(u64::MAX),
                    "unit",
                    "units"
                )
            )],
        );
    }
    if choice_without_support(&output) {
        octocode_runtime_base::response::paging::push_warnings(
            &mut output,
            ["A choice comes from a part with no high noul. Check the label in the part that supports your question before relying on it.".to_owned()],
        );
    }
    if let Some(captured) = captured {
        read_bands(
            &mut output,
            &captured,
            numbered,
            !can_resume,
            dispatcher.limits().auto_page_chars,
        );
        if let Some(source) = captured.source {
            output["source"] = source;
        }
    }
    whole_text(&mut output, ranged);
    RowOutcome::Combined(Box::new(Combined {
        output,
        spent: Some(combined::Spent {
            spends: judged.spends,
            refused: judged.refused,
            price,
        }),
    }))
}

/// A choice and its evidence question are independent, so never rewrite
/// a label. Flag a mismatch only when no yes supports its winning part.
fn choice_without_support(output: &Value) -> bool {
    let Some(answers) = output["answers"].as_object() else {
        return false;
    };
    if !answers.values().any(|answer| answer["noul"].is_number()) {
        return false;
    }
    answers.values().any(|answer| {
        answer["choice"].is_string()
            && answer["lines"].is_object()
            && output["sections"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|part| {
                    part["target"]["lines"] == answer["lines"]
                        && combined::top_noul(part) < combined::YES
                })
    })
}

/// A text judged as one unit is answered as a text judged whole: its one
/// part is the text, so the row states no parts, no coverage and no bands,
/// and no lines beside its answers unless the text is a selection of
/// `ranged` lines, whose numbers are the file's; its read opens it.
fn whole_text(output: &mut Value, ranged: bool) {
    if output["sections"]
        .as_array()
        .is_none_or(|parts| parts.len() != 1)
    {
        return;
    }
    let Some(fields) = output.as_object_mut() else {
        return;
    };
    fields.shift_remove("sections");
    fields.shift_remove("coverage");
    fields.shift_remove("hints");
    if ranged {
        return;
    }
    for answer in fields
        .get_mut("answers")
        .and_then(Value::as_object_mut)
        .into_iter()
        .flat_map(|answers| answers.values_mut())
        .filter_map(Value::as_object_mut)
    {
        answer.shift_remove("lines");
    }
}

/// The reads of a judged source by band ([`combined::bands`]): `next.read`
/// opens the parts judged yes, and the unsettled parts are read apart, by
/// `next.readUnsettled`, pinned as `next.read` is; with no yes, `next.read` opens the unsettled
/// parts, and with neither the part each answer names (the nearest miss),
/// so a judged source keeps one read. Warn on an uncertain read. `readChars`
/// counts what `next.read` returns of `lines` (each file line and its
/// characters); `fresh`: the read is a fresh one, which pages past
/// `page_chars`.
fn read_bands(
    output: &mut Value,
    captured: &Captured,
    lines: &[(usize, usize)],
    fresh: bool,
    page_chars: usize,
) {
    let bands = combined::bands(output);
    let (first, apart) = if !bands.yes.is_empty() {
        (
            &bands.yes,
            Some(&bands.unsettled).filter(|ranges| !ranges.is_empty()),
        )
    } else if !bands.unsettled.is_empty() {
        (&bands.unsettled, None)
    } else {
        (&bands.named, None)
    };
    let Some(read) = source_capture::narrowed_read(&captured.read, first) else {
        return;
    };
    let chars = lines
        .iter()
        .filter(|&&(line, _)| {
            let line = u64::try_from(line).unwrap_or(u64::MAX);
            first
                .iter()
                .any(|&(start, end)| start <= line && line <= end)
        })
        .map(|&(_, chars)| chars)
        .sum::<usize>();
    output["readChars"] = json!(chars);
    if fresh && chars > page_chars {
        octocode_runtime_base::response::paging::push_warnings(
            output,
            [super::recovery::PAGED_READ_HINT.to_owned()],
        );
    }
    octocode_runtime_base::response::result::attach_calls(output, json!({"read": read}));
    if let Some(unsettled) = apart
        && let Some(read) = source_capture::narrowed_read(&captured.read, unsettled)
    {
        octocode_runtime_base::response::result::attach_calls(
            output,
            json!({"readUnsettled": read}),
        );
    }
    // A whole-text answer has no bands. For a split source, the read
    // calls already carry the ranges. State only what limits their use.
    if output["sections"]
        .as_array()
        .is_none_or(|parts| parts.len() <= 1)
    {
        return;
    }
    let (yes, unsettled) = (combined::YES, combined::NO);
    let warning = match (bands.yes.is_empty(), bands.unsettled.is_empty()) {
        (false, true) => return,
        (false, false) if output["next"].get("readUnsettled").is_some() => format!(
            "next.read opens parts scoring {yes} or higher. next.readUnsettled opens the unsettled parts."
        ),
        (false, false) => {
            "next.read excludes unsettled parts. Check their section scores.".to_owned()
        }
        (true, false) => {
            format!("No part scored {yes} or higher. next.read opens only unsettled parts.")
        }
        (true, true) => format!(
            "None of the {} parts reached {unsettled}. next.read opens each answer's nearest miss.",
            bands.no
        ),
    };
    octocode_runtime_base::response::paging::push_warnings(output, [warning]);
}

/// Ask every question of every unit, packed beside `context`; a unit the
/// window refuses even alone is halved (at a line) and its halves judged,
/// each sent alone beside its own source's scope (`scopes`, by
/// [`Part::owner`]), until it is answered, holds one line, or the row's
/// requests reach its `ceiling`.
#[expect(
    clippy::too_many_arguments,
    reason = "one source's units: its runtime and its bound"
)]
fn judge_units(
    evaluator: &Evaluator,
    evaluations: &Evaluations,
    row: &Row,
    context_text: Option<&str>,
    scopes: &[&str],
    mut units: Vec<Part>,
    cap: Option<&RequestCap>,
    ceiling: Option<u64>,
    context: &ExecutionContext,
    gate: &GateLease,
    dispatcher: &dyn SourceReader,
) -> Judged {
    let mut judged = Judged {
        sections: Vec::new(),
        owners: Vec::new(),
        spends: Vec::new(),
        refused: 0,
        model: None,
        split: Vec::new(),
        failure: None,
    };
    while !units.is_empty() {
        let sent = units
            .iter()
            .map(|part| {
                Some(Sent {
                    state: &part.state,
                    alone: part.alone.clone(),
                })
            })
            .collect::<Vec<_>>();
        let answered: UnitAnswers = dispatcher.handle().block_on(evaluator.judge_units(
            &call(row, context_text, &sent, cap),
            evaluations,
            gate,
            context,
        ));
        judged.model = judged.model.take().or(answered.model);
        judged.refused = judged.refused.saturating_add(answered.refused);
        judged.spends.extend(
            answered
                .spends
                .into_iter()
                .map(|spend| super::units::UnitSpend {
                    identity: spend.identity,
                    input_tokens: spend.input_tokens,
                    output_tokens: spend.output_tokens,
                    calls: spend.calls,
                    request_ids: spend.request_ids,
                    reused_after: spend.reused_after,
                }),
        );
        // Splitting a refusal never sends past the row's ceiling: what it
        // cannot judge within it stays the window's refusal.
        let spent = judged
            .spends
            .iter()
            .map(|spend| spend.calls)
            .fold(0_u64, u64::saturating_add);
        let room = ceiling.is_none_or(|ceiling| spent < ceiling);
        let mut again = Vec::new();
        for (part, answers) in units.into_iter().zip(answered.answers) {
            let answers = answers.unwrap_or_default();
            let refused = answers.iter().any(|answer| {
                answer
                    .as_ref()
                    .is_err_and(|error| error.code == ErrorCode::ClassificationStateTooLarge)
            });
            if refused
                && room
                && let Some(halves) = halve(&part, scopes.get(part.owner).copied().unwrap_or(""))
            {
                judged.split.push((
                    part.owner,
                    part.lines,
                    halves.iter().map(|half| half.lines).collect(),
                ));
                again.extend(halves);
                continue;
            }
            if judged.failure.is_none() {
                judged.failure = answers
                    .iter()
                    .find_map(|answer| answer.as_ref().err().cloned());
            }
            judged.owners.push(part.owner);
            judged.sections.push(section(&part, answers));
        }
        units = again;
    }
    judged
}

/// `part` cut at its middle line, each half its own unit: `None` for a unit
/// of one line.
fn halve(whole: &Part, scope: &str) -> Option<[Part; 2]> {
    let text = whole.state[TEXT].as_str()?;
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let (first, last) = whole.lines;
    if lines.len() < 2 || last <= first {
        return None;
    }
    let middle = lines.len() / 2;
    // A unit spans no gap, so its lines are numbered on from its first.
    let split = first + middle;
    // A half is part of the same source, and names it where the whole did
    // ([`packed`]).
    let of_whole = |mut half: Part| {
        half.owner = whole.owner;
        if let Some(source) = whole.state.get(packed::SOURCE) {
            half.state[packed::SOURCE] = source.clone();
        }
        half
    };
    Some([
        of_whole(part(
            (first, split - 1),
            lines[..middle].concat(),
            whole.carried,
            scope,
        )),
        of_whole(part((split, last), lines[middle..].concat(), true, scope)),
    ])
}

/// A judged unit as a sectioned source states one: its lines, and each
/// question's outcome.
fn section(part: &Part, answers: Vec<Result<Value, ClassificationError>>) -> JudgedSection {
    JudgedSection {
        target: json!({"lines": {"startLine": part.lines.0, "endLine": part.lines.1}}),
        // A unit that carries on a cut block is a fragment of it, as a
        // section of a block cut at its size is.
        kind: part.carried.then(|| "fragment".to_owned()),
        cells: answers
            .into_iter()
            .map(|answer| {
                Some(match answer {
                    Ok(answer) => super::sections::answered_cell(answer),
                    Err(error)
                        if matches!(error.code, ErrorCode::Timeout | ErrorCode::Cancelled) =>
                    {
                        json!({"status":"unassessed","reason":error.message})
                    }
                    Err(error) => {
                        json!({"status":"error","error":{"errorCode":error.code,"error":error.message}})
                    }
                })
            })
            .collect(),
    }
}

pub(super) mod packed;

#[cfg(test)]
mod tests;
