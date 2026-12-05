//! Where a whole-window answer sits. The provider answers typed values
//! (`noul`, `choice`, `score`, `box`) and never a span of the text it
//! judged, so a text judged whole in one request is sent with each of its
//! parts between an opening and a closing marker line that name the lines
//! it holds (`<lines 1-167>` … `</lines 1-167>`), and every question that
//! can name lines takes one companion `choice` in the same request: which
//! part holds the text that decides it. Its labels are those spans, so the
//! judge answers in lines; they are the answer's `lines`, and the row's
//! `next.read` reads only them.
//!
//! Both ends of a part carry its label so ownership reads the same from
//! either side: a bare label before each part leaves the lines above it
//! open to reading as the next label's, and a judge then names the next part
//! for a fact near the end of its own.
//!
//! A part is the share of the text's lines that balances the two costs a
//! cut sets ([`part_count`]), counted as a read renders them (JSON text and
//! `N:` gutter): every part adds a label to each companion, which the
//! provider answers with a probability per label, and the deciding part is
//! what the agent then reads. Finer parts shrink that read and lengthen the
//! request, so the count is the square root of the text over what one part
//! adds to it (its marker lines, its label and its probability), never fewer
//! than the line pages of the automatic response page
//! ([`RuntimeLimits::auto_page_chars`], `DEFAULT_RESPONSE_CHARS` unless
//! configured, less the row around its lines:
//! [`octocode_runtime_base::response::page_windows::page_budget`]), so a part
//! is at most one read; at least two parts, at most the labels one choice may
//! list.
//!
//! A part ends at a block edge within its share ([`block_ends`]), before the
//! highest heading that leaves it at least half its share, else at the last
//! edge, so a section, a paragraph, a table, a fenced block or an indented
//! body stays in one part with the text around it, and a fact is judged with
//! its context: a method's errors sit in the part that names the method. A
//! block larger than a share is cut at a line, and the next part opens
//! saying it carries that block on (`<lines 168-313 continues>`).
//!
//! No request is added for it: a companion rides only in a grouped request
//! and is dropped when the provider's window splits the questions into
//! single requests ([`EvaluationInput::companions`]); then the answers name
//! no lines, as before. Its cost is the marker lines and each companion's
//! labels, in the same request's tokens.
//!
//! An answer names the part its companion chose, as a sectioned one names
//! its section ([`super::combined`]), except that a `noul` below a yes keeps
//! that part too: it is the judge's own pick. `next.read` reads, for each
//! answer that decides, every part its companion rated likely, each its own
//! range: their union, never the hull from the first to the last (a review
//! fixture of 1,749 lines read lines 1-1313 for two likely parts). With no
//! yes it reads the parts the answers chose, so a negative is checked where
//! it came nearest. An `unknown` `choice` (a label the caller offered)
//! names none, and neither does an answer whose companion chose no part.
//!
//! [`EvaluationInput::companions`]: crate::judgment::EvaluationInput::companions
//! [`RuntimeLimits::auto_page_chars`]: octocode_runtime_base::execution::RuntimeLimits::auto_page_chars
use super::Target;
use super::combined::{abstains, read_lines};
use crate::source_capture::{self, Captured};
use lines::{file_lines, without_gaps};
use serde_json::{Map, Value, json};

/// Labels one choice question may list: the provider's limit, which bounds
/// the parts. A companion lists the parts and nothing else: a choice always
/// picks one of its labels, and a "none" label competes with the real ones
/// for probability (docs.typesafe.ai, choice questions), so whether the text
/// holds the fact at all is the asked question's own answer.
const LABELS: usize = octocode_runtime_base::id::clasify_policy::CHOICE_LABELS;

/// A text cut into parts for one request, and the companion questions that
/// point into it.
pub(super) struct Located {
    /// The state to send: the judged text with each part between its
    /// opening and closing marker lines.
    pub state: Value,
    /// One companion per question that can name lines, in question order.
    pub companions: Vec<Value>,
    /// Each part's first and last line of the judged text.
    parts: Vec<(usize, usize)>,
    /// The question index each companion serves.
    serves: Vec<usize>,
}

/// The parts of `target`'s judged `state` for `questions`, or `None` when no
/// answer could name lines: a text of one line, a selection of `ranges`
/// whose text does not hold exactly the lines they name, a state that is not
/// text, or no `noul`, `choice` or `score` question. A URL capture's lines
/// are its saved file's, which its read reads.
pub(super) fn locate(
    target: &Target,
    state: &Value,
    questions: &[Value],
    page_chars: usize,
) -> Option<Located> {
    let serves: Vec<usize> = questions
        .iter()
        .enumerate()
        .filter(|(_, question)| {
            matches!(question["type"].as_str(), Some("noul" | "choice" | "score"))
        })
        .map(|(index, _)| index)
        .collect();
    if serves.is_empty() {
        return None;
    }
    let (text, at) = match target {
        Target::Source(source) => {
            let text = state.get("text")?.as_str()?;
            (text, file_lines(source, text)?)
        }
        Target::Content(Value::String(text)) => (
            text.as_str(),
            (1..=text.split_inclusive('\n').count()).map(Some).collect(),
        ),
        _ => return None,
    };
    // The provider boundary sanitizes what it sends; a secret spread over
    // lines must be found before markers come between them. The text is
    // screened whole here, by the rules the request would apply to it, and
    // cut only when the screen kept every line in place.
    let mut screened = state.clone();
    octocode_runtime_base::security::ContentSecurity::new().sanitize_data(&mut screened);
    let clean = match &screened {
        Value::String(clean) => clean.as_str(),
        other => other.get("text")?.as_str()?,
    };
    if clean.split_inclusive('\n').count() != text.split_inclusive('\n').count() {
        return None;
    }
    let gapped = without_gaps(clean, &at);
    let (marked, parts) = mark_with_gaps(
        &gapped.text,
        page_chars,
        Some(&gapped.at),
        serves.len(),
        &gapped.gaps,
    )?;
    match &mut screened {
        Value::String(text) => *text = marked,
        other => other["text"] = json!(marked),
    }
    let continued = parts.continues.contains(&true);
    let companions = serves
        .iter()
        .map(|&index| companion(&questions[index], &parts.spans, continued))
        .collect();
    Some(Located {
        state: screened,
        companions,
        parts: parts.spans,
        serves,
    })
}

/// The questions one request sends: the asked ones, then the companions.
pub(super) fn questions<'a>(
    located: Option<&Located>,
    asked: &'a [Value],
) -> std::borrow::Cow<'a, [Value]> {
    match located {
        Some(located) => asked
            .iter()
            .chain(&located.companions)
            .cloned()
            .collect::<Vec<_>>()
            .into(),
        None => asked.into(),
    }
}

/// A part's first and last line.
type Span = (usize, usize);

/// The label of the part holding lines `start..=end`, as its marker lines
/// and its companion's criteria name it: the span itself.
fn label((start, end): (usize, usize)) -> String {
    format!("lines {start}-{end}")
}

/// The response characters a line read takes as it renders: its JSON text
/// and its gutter, as the reader counts a page
/// (`octocode_tools_shared::source_view::pagination::LineBudget`).
fn rendered(line: &str, gutter: usize) -> usize {
    octocode_engine::json_size::string_body_units(line) + gutter
}

/// A text cut into parts: each part's first and last line, and whether it
/// carries on a block the part before it ends in.
struct Parts {
    spans: Vec<(usize, usize)>,
    continues: Vec<bool>,
}

/// Where a part may end after each of `lines` (`None`: inside a block), and
/// how strongly: before a heading of level `n` (`#` to `######` and a space,
/// [`heading`]) the edge ranks `7 - n`, so a higher heading is a stronger
/// edge; any other edge ranks 0. A heading opens a block wherever it stands,
/// so a section stays whole with its own heading and subheadings (a rendered
/// page or Markdown file with no blank lines between its paragraphs included).
/// Otherwise, in a text with blank lines outside fenced blocks
/// (```` ``` ```` or `~~~`) a block runs from one such blank line to the
/// next, so a part may end on a blank line whose next line is neither blank
/// nor indented, outside a fenced block: tables, paragraphs, fenced code,
/// and declarations whose bodies are indented stay whole. A text without
/// such blank lines (a log, a listing, a page whose only blank lines sit in
/// its code blocks) is made of its lines; one indented under another (a
/// stack trace, a wrapped record) stays with it. A lead-in stays with what
/// it introduces: no part ends on a block whose last line is a heading or
/// ends with `:` ([`leads_in`]). The last line always ends a part.
pub(super) fn block_ends(lines: &[&str]) -> Vec<Option<u8>> {
    let blank = |line: &str| line.trim().is_empty();
    let indented = |line: &str| line.starts_with([' ', '\t']);
    // Whether a fenced block is open after each line: one it opens or
    // stays in, not one it closes.
    let mut fence: Option<&str> = None;
    let fenced: Vec<bool> = lines
        .iter()
        .map(|line| {
            let opened = line.trim_start();
            match fence {
                Some(open) if opened.starts_with(open) => fence = None,
                Some(_) => {}
                None => {
                    fence = ["```", "~~~"]
                        .into_iter()
                        .find(|open| opened.starts_with(open));
                }
            }
            fence.is_some()
        })
        .collect();
    let separated = lines
        .iter()
        .zip(&fenced)
        .any(|(line, &inside)| !inside && blank(line));
    let mut last_text = "";
    let mut ends = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        if !blank(line) {
            last_text = line;
        }
        ends.push(match lines.get(index + 1) {
            None => Some(0),
            Some(next) => {
                let opens = heading(next);
                let edge = !fenced[index]
                    && !blank(next)
                    && !indented(next)
                    && (!separated || blank(line) || opens.is_some())
                    && !leads_in(last_text);
                edge.then(|| opens.map_or(0, |level| 7 - level))
            }
        });
    }
    ends
}

/// The level of the heading `line` is (`#` to `######` and a space, as
/// Markdown and comment banners write one), if it is one.
pub(super) fn heading(line: &str) -> Option<u8> {
    let line = line.trim_end();
    let text = line.trim_start_matches('#');
    let hashes = line.len() - text.len();
    ((1..=6).contains(&hashes) && text.starts_with(' ')).then(|| u8::try_from(hashes).unwrap_or(6))
}

/// Whether `line` introduces what follows it: a heading (`#` to `######`
/// and a space, as Markdown and comment banners write one) or a line that
/// ends with `:`.
fn leads_in(line: &str) -> bool {
    let line = line.trim();
    line.ends_with(':') || heading(line).is_some()
}

/// What one part adds to the request that judges the text: its two marker
/// lines once, and for each of `companions` its label among the criteria and
/// the probability the provider answers for it (`"lines 120-131": null, `,
/// `"lines 120-131": 0.04, `), its numbers as wide as the text's last line.
fn part_chars(lines: usize, companions: usize) -> usize {
    let label = label((lines, lines));
    let markers = format!("<{label}>\n</{label}>\n").len();
    let entries = format!("\"{label}\": null, \"{label}\": 0.00, ").len();
    markers.saturating_add(entries.saturating_mul(companions.max(1)))
}

/// How many parts a text of `total` rendered characters over `lines` lines
/// is cut into for `companions` companion questions: the count that balances
/// what its parts add to the request ([`part_chars`] each) against what the
/// read of one part costs (the text over the count), √(total ÷ part); never
/// fewer than the line pages of `page_chars`, so a part is at most one read,
/// nor than two; at most the labels one choice may list and the lines there
/// are.
fn part_count(total: usize, lines: usize, page_chars: usize, companions: usize) -> usize {
    (total / part_chars(lines, companions))
        .isqrt()
        .max(total.div_ceil(page_chars.max(1)))
        .clamp(2, LABELS)
        .min(lines)
}

/// The parts of whole `lines`: each at most one share of the text as a read
/// renders it (the text over [`part_count`]), ending at the strongest block
/// edge ([`block_ends`]) that leaves the part at least half its share, the
/// last of equal ones; with none that far, the strongest edge within the
/// share. A section then ends a part before its heading rather than in its
/// middle, and a text of equal edges ends each part at its last one. A block
/// larger than a share is cut at the line that fills it, and the next part
/// carries it on. A part holds at least one line; past the label limit the
/// last part holds the rest.
fn spans(lines: &[&str], page_chars: usize, companions: usize) -> Parts {
    let gutter = octocode_tools_shared::source_view::pagination::gutter_chars(lines.len());
    let widths: Vec<usize> = lines.iter().map(|line| rendered(line, gutter)).collect();
    let total: usize = widths.iter().sum();
    let pages = part_count(total, lines.len(), page_chars, companions);
    let share = total.div_ceil(pages);
    let ends = block_ends(lines);
    let mut parts = Parts {
        spans: Vec::with_capacity(pages),
        continues: Vec::with_capacity(pages),
    };
    let (mut start, mut left, mut carried) = (0, total, false);
    while start < lines.len() {
        if left <= share || parts.spans.len() == LABELS - 1 {
            parts.spans.push((start + 1, lines.len()));
            parts.continues.push(carried);
            break;
        }
        // The best edge reached: (whether the part is then at least half
        // its share, its rank, the line), compared in that order.
        let (mut filled, mut fits, mut edge) = (0, start, None::<(bool, u8, usize)>);
        for (index, width) in widths.iter().enumerate().skip(start) {
            filled += width;
            if filled > share && index > start {
                break;
            }
            fits = index;
            if let Some(rank) = ends[index] {
                let found = (filled.saturating_mul(2) >= share, rank, index);
                edge = Some(edge.map_or(found, |best| best.max(found)));
            }
        }
        let edge = edge.map(|(_, _, index)| index);
        let end = edge.unwrap_or(fits);
        parts.spans.push((start + 1, end + 1));
        parts.continues.push(carried);
        carried = edge.is_none();
        left -= widths[start..=end].iter().sum::<usize>();
        start = end + 1;
    }
    parts
}

/// `text` with each part ([`spans`]) between an opening and a closing
/// marker line naming its lines (`<lines 1-40>` … `</lines 1-40>`), and its
/// parts; `None` for a text of one line. A part that carries on the block
/// the part before it ends in opens saying so: `<lines 41-80 continues>`.
/// `at` gives the file line of each text line (`None`: the text's own
/// numbers); parts and markers name file lines. `gaps` are the gap marker
/// lines of a selection of ranges, each with the index of the text line it
/// precedes: they are no part's line, so a part never opens or ends on one,
/// and each stands in the part that holds the line after it. `companions` is
/// how many companion questions list the parts ([`part_count`]).
fn mark_with_gaps(
    text: &str,
    page_chars: usize,
    at: Option<&[usize]>,
    companions: usize,
    gaps: &[(usize, &str)],
) -> Option<(String, Parts)> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if lines.len() < 2 {
        return None;
    }
    let mut parts = spans(&lines, page_chars, companions);
    let local = parts.spans.clone();
    if let Some(at) = at {
        for (start, end) in &mut parts.spans {
            (*start, *end) = (at[*start - 1], at[*end - 1]);
        }
    }
    let mut marked = String::with_capacity(text.len() + parts.spans.len() * 24);
    let mut pending = gaps.iter().copied().peekable();
    for ((&(start, end), &(first, last)), &continues) in
        local.iter().zip(&parts.spans).zip(&parts.continues)
    {
        let name = label((first, last));
        if continues {
            marked.push_str(&format!("<{name} continues>\n"));
        } else {
            marked.push_str(&format!("<{name}>\n"));
        }
        for (index, line) in lines.iter().enumerate().take(end).skip(start - 1) {
            while let Some((_, gap)) = pending.next_if(|(before, _)| *before == index) {
                marked.push_str(gap);
            }
            marked.push_str(line);
        }
        if !marked.ends_with('\n') {
            marked.push('\n');
        }
        marked.push_str(&format!("</{name}>\n"));
    }
    Some((marked, parts))
}

/// The companion of `question`: a choice of the part whose text decides it.
/// When a block was cut (`continued`), it says how a carried-on part opens.
fn companion(question: &Value, parts: &[(usize, usize)], continued: bool) -> Value {
    let asked = match &question["instructions"] {
        Value::String(text) => text.clone(),
        _ => question.to_string(),
    };
    let criteria: Map<String, Value> = parts
        .iter()
        .map(|&span| (label(span), Value::Null))
        .collect();
    let first = parts.first().map(|&span| label(span)).unwrap_or_default();
    json!({
        "type": "choice",
        "instructions": format!(
            "The text is cut into parts, each between an opening and a closing marker line naming the lines it holds (<{first}> … </{first}>).{} Which part holds the text that decides this question, or comes nearest to deciding it: {asked}",
            if continued {
                " A part opening <lines A-B continues> carries on the block the part before it ends in."
            } else {
                ""
            }
        ),
        "criteria": criteria,
    })
}

impl Located {
    /// Split the companions' answers off `answers` (the first `asked` are the
    /// asked questions') and put the deciding lines on the rest
    /// ([`Self::attach`]); returns, per asked answer, the parts its read
    /// cites. Answers judged without their companions (the window split the
    /// request) stay as they are and cite nothing.
    pub(super) fn settle(&self, answers: &mut Vec<Value>, asked: usize) -> Vec<Vec<(u64, u64)>> {
        let companions = answers.split_off(asked.min(answers.len()));
        self.attach(answers, &companions)
    }

    /// Put the deciding lines on `answers` (the asked questions' answers, in
    /// question order) from `companions`, the companions' answers: the part
    /// each chose. Returns, per answer, every part its read cites
    /// ([`Self::cited`]); a companion that was dropped or failed (`null`)
    /// names none.
    pub(super) fn attach(
        &self,
        answers: &mut [Value],
        companions: &[Value],
    ) -> Vec<Vec<(u64, u64)>> {
        let mut likely = vec![Vec::new(); answers.len()];
        for (&index, choice) in self.serves.iter().zip(companions) {
            let Some((chosen, parts)) = self.cited(choice) else {
                continue;
            };
            let Some(answer) = answers.get_mut(index) else {
                continue;
            };
            if names_lines(answer) {
                answer["lines"] = json!({"startLine": chosen.0, "endLine": chosen.1});
                likely[index] = parts
                    .into_iter()
                    .map(|(start, end)| (wide(start), wide(end)))
                    .collect();
            }
        }
        likely
    }

    /// The part a companion's answer chose, and the parts the deciding text
    /// may sit in: that part and every part its probabilities rate at or
    /// above an even share of its labels, each its own span (adjacent ones
    /// merged), in source order. An answer that rests on text in two parts
    /// (a key set in one, its value in another) cites both, and the parts
    /// between them stay unread. `None` when it chose no part.
    fn cited(&self, choice: &Value) -> Option<(Span, Vec<Span>)> {
        let chosen = choice["choice"].as_str()?;
        let picked = *self.parts.iter().find(|&&span| label(span) == chosen)?;
        let probabilities = choice["probabilities"].as_object();
        // Every part's label.
        let labels = self.parts.len();
        let even = 1.0 / f64::from(u32::try_from(labels).unwrap_or(u32::MAX));
        let mut cited: Vec<(usize, usize)> = Vec::new();
        for &span in &self.parts {
            let likely = span == picked
                || probabilities
                    .and_then(|probabilities| probabilities.get(&label(span)))
                    .and_then(Value::as_f64)
                    .is_some_and(|probability| probability >= even);
            if !likely {
                continue;
            }
            match cited.last_mut() {
                Some(last) if span.0 <= last.1 + 1 => last.1 = last.1.max(span.1),
                _ => cited.push(span),
            }
        }
        Some((picked, cited))
    }
}

/// `captured`'s read narrowed to the lines of `answers` a read cites
/// ([`read_lines`]: the deciding ones, else the nearest miss), pinned as the
/// capture was ([`source_capture::narrowed_read`]): `readChars` counts what
/// that read returns. A deciding answer is read at every part its companion
/// rated likely (`likely`, per answer, from [`Located::settle`]), each part
/// its own range; a nearest miss at the part it chose. `state` is the
/// captured `{source, text}`. A row whose answers name no lines keeps the
/// read of the whole source.
pub(super) fn narrow_read(
    captured: &mut Captured,
    source: &Value,
    state: &Value,
    answers: &[Value],
    likely: &[Vec<(u64, u64)>],
    can_resume: bool,
    auto_page_chars: usize,
) {
    // Each deciding answer once per part it cites, so the read is their
    // union and never the hull around them.
    let cited: Vec<Value> = answers
        .iter()
        .enumerate()
        .flat_map(
            |(index, answer)| match likely.get(index).filter(|parts| !parts.is_empty()) {
                Some(parts) if super::combined::decides_read(answer) => parts
                    .iter()
                    .map(|&(start, end)| {
                        let mut part = answer.clone();
                        part["lines"] = json!({"startLine": start, "endLine": end});
                        part
                    })
                    .collect(),
                _ => vec![answer.clone()],
            },
        )
        .collect();
    let lines = read_lines(&cited);
    let Some(read) = source_capture::narrowed_read(&captured.read, &lines) else {
        return;
    };
    let whole = state["text"].as_str().unwrap_or_default();
    let text: Vec<&str> = whole.split_inclusive('\n').collect();
    // The deciding lines are file lines; a selection of `ranges` holds
    // only some of them, in order.
    let at = file_lines(source, whole).unwrap_or_default();
    let chars = text
        .iter()
        .zip(&at)
        .filter(|&(_, &line)| {
            lines.iter().any(|&(start, end)| {
                line.and_then(|line| u64::try_from(line).ok())
                    .is_some_and(|line| start <= line && line <= end)
            })
        })
        .map(|(line, _)| line.chars().count())
        .sum();
    captured.read = read;
    captured.read_chars = chars;
    captured.read_pages = !can_resume && chars > auto_page_chars;
}

/// A line number as a read names it.
fn wide(line: usize) -> u64 {
    u64::try_from(line).unwrap_or(u64::MAX)
}

/// Whether `answer` has a part to show: a `noul` of any value (the part is
/// the judge's own pick, a low answer's included: the read cites it when no
/// answer is a yes), a `choice` other than `unknown`, a `score`.
fn names_lines(answer: &Value) -> bool {
    match answer["type"].as_str() {
        Some("noul") => true,
        Some("choice") => answer["choice"]
            .as_str()
            .is_some_and(|label| !abstains(label)),
        Some("score") => true,
        _ => false,
    }
}

pub(super) mod lines;
#[cfg(test)]
mod tests;
