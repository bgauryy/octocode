use super::{Resource, Row, Session, Unit, error_value, new_id};
use crate::judgment::{ClassificationError, LongContext};
use crate::source_capture::SourceReader;
use crate::{source_capture::resource, source_sections};
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::execution::ExecutionContext;
use octocode_runtime_base::security::scan::ContentScan as _;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// A `sections` plan's target text in the default window.
const SECTION_CHARS: usize = 8_000;
/// A `sections` plan's target text with `longContext:true`.
const LONG_CONTEXT_SECTION_CHARS: usize = 64_000;

type RawCapture = Result<Arc<resource::TextResource>, ClassificationError>;

#[derive(Default)]
pub(super) struct Pool {
    raw: Mutex<HashMap<String, Arc<OnceLock<RawCapture>>>>,
    inner: Mutex<Captures>,
}

#[derive(Default)]
struct Captures {
    sources: HashMap<String, RawCapture>,
    bytes: usize,
}

impl Pool {
    fn fetch_raw(
        &self,
        key: &str,
        source: &Value,
        dispatcher: &dyn SourceReader,
        context: &ExecutionContext,
    ) -> RawCapture {
        {
            let captures = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(saved) = captures.sources.get(key) {
                return saved.clone();
            }
        }
        let cell = {
            let mut raw = self
                .raw
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Arc::clone(raw.entry(key.to_owned()).or_default())
        };
        cell.get_or_init(|| resource::capture(source, dispatcher, context).map(Arc::new))
            .clone()
    }

    fn admit(&self, key: String, raw: RawCapture, max_bytes: usize) -> RawCapture {
        let mut captures = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(saved) = captures.sources.get(&key) {
            return saved.clone();
        }
        let admitted = raw.and_then(|captured| {
            if captures.bytes.saturating_add(captured.text.len()) > max_bytes {
                return Err(ClassificationError::new(
                    ErrorCode::ClassificationContextTooLarge,
                    "The complete source would exceed the aggregate capture budget; no source was truncated.",
                    "Use raw readers or a smaller resource set.",
                ));
            }
            captures.bytes += captured.text.len();
            Ok(captured)
        });
        captures.sources.insert(key, admitted.clone());
        admitted
    }
}

fn worker_width(dispatcher: &dyn SourceReader, items: usize) -> usize {
    let gate_cap =
        octocode_providers::classification::gate::call_cap(dispatcher.evaluator().max_concurrency);
    // The host's cores, read once per process ([`octocode_engine::cpu::host_cores`]).
    let cpu = octocode_engine::cpu::host_cores();
    gate_cap.max(cpu.min(8)).min(items.max(1))
}

enum CaptureStep<T> {
    Stopped(ClassificationError),
    Done(T),
}

pub(super) fn create(
    row: &Row,
    input: &Value,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    max_bytes: usize,
    pool: &Pool,
) -> Result<(Session, Vec<String>, Vec<Value>), ClassificationError> {
    let mut resources = Vec::new();
    let mut retained = 0usize;
    let mut notices = Vec::new();
    let mut related = Vec::new();
    if let Some(requested) = input["resources"].as_object() {
        // A glob is one resource per matching file; one that cannot be
        // expanded is its resource's error.
        let expanded = crate::source_capture::glob::expand(requested, dispatcher, context);
        notices = expanded.notices;
        related = expanded.related;
        let width = worker_width(dispatcher, expanded.resources.len());
        let raw_step = |(key, expanded_source): (String, Result<Value, ClassificationError>)| {
            let _enter = dispatcher.handle().enter();
            if context.check().is_err() {
                return CaptureStep::Stopped(super::unavailable(
                    "The call stopped while acquiring resource identities; no inference ran.",
                ));
            }
            let outcome = match expanded_source {
                Ok(source) => {
                    let raw = resource::acquisition_key(&source, dispatcher).map(|acq_key| {
                        let raw = pool.fetch_raw(&acq_key, &source, dispatcher, context);
                        (acq_key, raw)
                    });
                    (key, source, raw, true)
                }
                Err(error) => {
                    let fallback = requested.get(&key).cloned().unwrap_or(Value::Null);
                    (key, fallback, Err(error), false)
                }
            };
            CaptureStep::Done(outcome)
        };
        let raw_items = if expanded.resources.len() <= 1 {
            expanded.resources.into_iter().map(raw_step).collect()
        } else {
            super::super::evaluate::each(expanded.resources, width, raw_step)
        };

        let mut admitted_items = Vec::with_capacity(raw_items.len());
        for step in raw_items {
            let (key, source, raw, was_expanded) = match step {
                CaptureStep::Stopped(err) => return Err(err),
                CaptureStep::Done(done) => done,
            };
            let acquired = if was_expanded {
                raw.and_then(|(acq_key, raw_res)| pool.admit(acq_key, raw_res, max_bytes))
            } else {
                Err(raw.err().unwrap_or_else(|| {
                    super::unavailable("Resource expansion failed without error detail.")
                }))
            };
            admitted_items.push((key, source, acquired));
        }

        let prep_step = |(key, source, acquired): (
            String,
            Value,
            Result<Arc<resource::TextResource>, ClassificationError>,
        )| {
            let _enter = dispatcher.handle().enter();
            let prepared = acquired.and_then(|captured| {
                prepare(&captured, &source, row, dispatcher, context, max_bytes)
            });
            if matches!(
                &prepared,
                Err(err) if err.code == ErrorCode::ClassificationContextUnavailable && context.check().is_err()
            ) {
                return CaptureStep::Stopped(prepared.err().unwrap_or_else(|| {
                    super::unavailable(
                        "The call stopped while planning sections; no inference ran.",
                    )
                }));
            }
            CaptureStep::Done((key, source, prepared))
        };
        let prepared_items = if admitted_items.len() <= 1 {
            admitted_items.into_iter().map(prep_step).collect()
        } else {
            super::super::evaluate::each(admitted_items, width, prep_step)
        };

        for step in prepared_items {
            let (key, source, acquired) = match step {
                CaptureStep::Stopped(err) => return Err(err),
                CaptureStep::Done(done) => done,
            };
            let source = &source;
            let (metadata, units, local_check) = match acquired {
                Ok(capture) => {
                    let bytes = octocode_engine::json_size::bytes(&capture.0)
                        .unwrap_or(usize::MAX)
                        .saturating_add(capture.1.iter().map(unit_weight).sum::<usize>());
                    if retained.saturating_add(bytes) > max_bytes {
                        let mut metadata = capture.0;
                        metadata["status"] = json!("unsupported");
                        metadata["error"] = error_value(&ClassificationError::new(
                            ErrorCode::ClassificationContextTooLarge,
                            "The complete section/question plan exceeds the remaining retained-plan budget; its sections were not assessed.",
                            "Use the pinned raw reader or a smaller resource selection.",
                        ));
                        (metadata, Vec::new(), None)
                    } else {
                        retained += bytes;
                        capture
                    }
                }
                Err(error) => {
                    let mut metadata = json!({"status":if matches!(error.code, ErrorCode::FileTooLarge | ErrorCode::ClassificationContextTooLarge | ErrorCode::CapabilityUnavailable) {"unsupported"} else {"error"},"source":source,"error":error_value(&error)});
                    // The requested read is offered only when repeating it
                    // can succeed (not for a missing path or a refusal). A
                    // glob that did not expand never gets one: it fails only
                    // so, or by a stop, which the check above already turned
                    // into the row's failure.
                    if let Some(tool) = source["tool"]
                        .as_str()
                        .and_then(octocode_runtime_base::id::ToolId::from_name)
                        .filter(|_| super::super::recovery::rereadable(&metadata["error"]))
                    {
                        metadata["read"] =
                            crate::source_capture::read_lead(tool, &source["query"], None);
                    }
                    (metadata, Vec::new(), None)
                }
            };
            resources.push(Resource {
                key,
                metadata,
                units,
                local_check,
                shown: None,
            });
        }
    }
    let session = Session {
        id: new_id(input),
        context: row.context.clone(),
        questions: input["questions"].clone(),
        keys: row.keys.clone(),
        model: Some(
            row.model
                .clone()
                .unwrap_or_else(|| dispatcher.evaluator().model.clone()),
        ),
        resolved_model: None,
        long_context: LongContext::from_field(row.long_context),
        resources,
        github_identity: None,
        batches: Vec::new(),
        active: Vec::new(),
        request: Value::Null,
        source_disclosures: None,
        max_requests: None,
    };
    Ok((session, notices, related))
}

fn prepare(
    captured: &resource::TextResource,
    source: &Value,
    row: &Row,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
    remaining_bytes: usize,
) -> Result<(Value, Vec<Unit>, Option<Value>), ClassificationError> {
    let selected = resource::selected_ranges(&captured.text, &source["query"])?;
    let mut metadata = resource::selection_metadata(captured, source);
    // How much text a section holds: its grain, not a limit. Every original
    // byte remains in a target even when it needs a fragment. A plan's
    // section sits well inside the provider's 32k-token (262k long-context)
    // window, leaving room for its context and questions; a section is
    // read one at a time, so it keeps its supporting context.
    let target_chars = if LongContext::from_field(row.long_context) == LongContext::Always {
        LONG_CONTEXT_SECTION_CHARS
    } else {
        SECTION_CHARS
    };
    let safe = SafeSource::new(&captured.text, &captured.path, dispatcher)?;
    // A local source is named by the text a read shows of it: a digest of
    // its own bytes would test a guess of a value the read hides. The pin a
    // later cursor checks the file against stays in `local_check`.
    if captured.local_check.is_some() {
        metadata["sourceDigest"] = json!(safe.digest());
    }
    let mut units = Vec::new();
    let mut retained_bytes = octocode_engine::json_size::bytes(&metadata).unwrap_or(usize::MAX);
    let line_starts = octocode_engine::text::line_starts(&captured.text);
    // Lines are the source's (redaction keeps them); bytes count the text a
    // read shows, as every shown coordinate does.
    let location = |range: &std::ops::Range<usize>| {
        let line = |byte| octocode_engine::text::line_at(&line_starts, byte);
        json!({"bytes":[safe.shown_start(range.start),safe.shown_end(range.end)],"lines":{"startLine":line(range.start),"endLine":line(range.end.saturating_sub(1).max(range.start))}})
    };
    let complete = source_sections::visit_grouped(
        &captured.text,
        outline_path(source, &captured.path),
        &selected,
        target_chars,
        |section| -> Result<bool, ClassificationError> {
            let ordinal = units.len();
            context.check().map_err(|_| {
                super::unavailable("The call stopped while planning sections; no inference ran.")
            })?;
            let target = location(&section.target);
            let supporting: &[std::ops::Range<usize>] = &section.context;
            let context_ranges = supporting.iter().map(&location).collect::<Vec<_>>();
            let context_text = supporting
                .iter()
                .map(|range| {
                    safe.slice(range)
                        .map(|text| json!({"range":location(range),"text":text}))
                })
                .collect::<Result<Vec<_>, _>>();
            let state = safe.slice(&section.target).and_then(|text| {
                context_text
                    .map(|context| json!({"target":{"range":target,"text":text},"context":context}))
            });
            let mut metadata = json!({"id":format!("s{ordinal}"),"kind":section.kind,"target":target,"context":context_ranges});
            if let Some(name) = section.name {
                let (name, _) = dispatcher
                    .security()
                    .sanitize(&name, &captured.path)
                    .map_err(|_| super::unavailable("A section name could not be sanitized."))?;
                metadata["name"] = json!(name);
            }
            let cells = row.questions.iter().map(|question| {
            if let Err(error) = &state {
                Some(json!({"status":"unsupported","error":error_value(error)}))
            } else {
                (question["type"] == "box").then(|| json!({"status":"unsupported","error":{"errorCode":ErrorCode::CapabilityUnavailable,"error":"Box questions require an explicit image asset; this operation assesses text sections."}}))
            }
        }).collect();
            let state = state.unwrap_or(Value::Null);
            let unit = Unit {
                metadata,
                source_target: [section.target.start, section.target.end],
                chars: crate::row_units::serialized_chars(&state),
                state,
                cells,
                emitted: false,
                emitted_in: 0,
                deferred: std::collections::BTreeSet::new(),
            };
            let bytes = unit_weight(&unit);
            if retained_bytes.saturating_add(bytes) > remaining_bytes {
                return Ok(false);
            }
            retained_bytes += bytes;
            units.push(unit);
            Ok(true)
        },
    )?;
    if !complete {
        metadata["status"] = json!("unsupported");
        metadata["error"] = error_value(&ClassificationError::new(
            ErrorCode::ClassificationContextTooLarge,
            "The complete section/question plan exceeds the remaining retained-plan budget; its sections were not assessed.",
            "Use the pinned raw reader or a smaller resource selection.",
        ));
        return Ok((metadata, Vec::new(), None));
    }
    let mut local_check = captured.local_check.clone();
    if let Some(check) = &mut local_check {
        check["query"]["path"] = source["query"]["path"].clone();
    }
    Ok((metadata, units, local_check))
}

/// The path `source`'s text is outlined by: a URL's capture is its page
/// rendered as Markdown, headings as `#` marks, so it is cut at its headings
/// ([`source_sections::PAGE_OUTLINE`]); a file is outlined by its own path.
fn outline_path<'a>(source: &Value, path: &'a std::path::Path) -> &'a std::path::Path {
    if source["url"].is_string() {
        std::path::Path::new(source_sections::PAGE_OUTLINE)
    } else {
        path
    }
}

fn unit_weight(unit: &Unit) -> usize {
    octocode_engine::json_size::bytes(unit)
        .unwrap_or(usize::MAX)
        .saturating_add(std::mem::size_of::<Unit>())
        .saturating_add(
            unit.cells
                .len()
                .saturating_mul(std::mem::size_of::<Option<Value>>()),
        )
}

pub(super) fn validate_local(
    source: &Value,
    dispatcher: &dyn SourceReader,
    context: &ExecutionContext,
) -> Result<(), ClassificationError> {
    resource::validate_local(source, dispatcher, context)
}

/// A full-source scan happens before slicing. Changed lines are mapped only as
/// complete records; an interior byte boundary cannot be relabeled after a
/// variable-length redaction, so that target fails closed instead of leaking.
struct SafeSource<'a> {
    raw: &'a str,
    changed: Vec<(std::ops::Range<usize>, String)>,
}

impl<'a> SafeSource<'a> {
    fn new(
        raw: &'a str,
        path: &std::path::Path,
        dispatcher: &dyn SourceReader,
    ) -> Result<Self, ClassificationError> {
        let (blocks, _) = dispatcher.security().redact_key_blocks(raw);
        let (safe, _) = dispatcher
            .security()
            .redact_source_lines(&blocks, path)
            .map_err(|_| {
                super::unavailable(
                    "The complete source could not be sanitized before section planning.",
                )
            })?;
        let output = &dispatcher.config().resolved.output;
        let pii = octocode_runtime_base::security::Pii {
            emails: output.redact_emails,
            uuids: output.redact_uuid,
        };
        let safe = match dispatcher.security().redact_pii(&safe, pii) {
            Some(masked) => std::borrow::Cow::Owned(masked),
            None => safe,
        };
        Self::from_redacted(raw, &safe)
    }

    fn from_redacted(raw: &'a str, safe: &str) -> Result<Self, ClassificationError> {
        if raw.split_inclusive('\n').count() != safe.split_inclusive('\n').count() {
            return Err(super::unavailable(
                "Source redaction changed line geometry; exact section coordinates cannot be retained.",
            ));
        }
        let mut offset = 0;
        let mut changed = Vec::new();
        for (original, clean) in raw.split_inclusive('\n').zip(safe.split_inclusive('\n')) {
            let range = offset..offset + original.len();
            offset = range.end;
            if original != clean {
                changed.push((range, clean.to_owned()));
            }
        }
        Ok(Self { raw, changed })
    }

    /// SHA-256 of the whole text this source shows: each changed line as
    /// it shows, every other byte as it is.
    fn digest(&self) -> String {
        let mut hash = octocode_engine::digest::HashWriter::default();
        let mut offset = 0;
        for (line, clean) in &self.changed {
            hash.update(&self.raw.as_bytes()[offset..line.start]);
            hash.update(clean);
            offset = line.end;
        }
        hash.update(&self.raw.as_bytes()[offset..]);
        hex::encode(hash.finalize())
    }

    /// Where source byte `at` falls in the shown text: shifted by what every
    /// changed line before it grew or shrank. A byte inside a changed line
    /// has no counterpart there; `inside` places it in that line as shown.
    fn shown(&self, at: usize, inside: impl Fn(usize) -> usize) -> usize {
        let before = self.changed.partition_point(|(line, _)| line.end <= at);
        // The changed lines before `at` lie wholly below it.
        let (source, shown) = self.changed[..before]
            .iter()
            .fold((0, 0), |(source, shown), (line, clean)| {
                (source + line.len(), shown + clean.len())
            });
        let place = |at: usize| at - source + shown;
        match self.changed.get(before) {
            Some((line, clean)) if line.start < at => place(line.start) + inside(clean.len()),
            _ => place(at),
        }
    }

    /// [`Self::shown`] of a range's first byte: one inside a changed line
    /// starts at that line.
    fn shown_start(&self, at: usize) -> usize {
        self.shown(at, |_| 0)
    }

    /// [`Self::shown`] of a range's end: one inside a changed line ends with
    /// it, so the range covers what the line shows.
    fn shown_end(&self, at: usize) -> usize {
        self.shown(at, |shown| shown)
    }

    fn slice(&self, range: &std::ops::Range<usize>) -> Result<String, ClassificationError> {
        let mut output = String::new();
        let first = self
            .changed
            .partition_point(|(line, _)| line.end <= range.start);
        let mut offset = range.start;
        for (line, clean) in self.changed[first..]
            .iter()
            .take_while(|(line, _)| line.start < range.end)
        {
            if line.start < range.start || line.end > range.end {
                return Err(ClassificationError::new(
                    ErrorCode::ClassificationContextUnavailable,
                    "This section's target or supporting context crosses an interior byte boundary of a redacted line. Its original coordinates remain available, but no partial secret-bearing text was submitted.",
                    "Use the resource's read call to inspect the sanitized source; for a new evaluation, select complete lines.",
                ));
            }
            let Some(prefix) = self.raw.get(offset..line.start) else {
                return Err(ClassificationError::new(
                    ErrorCode::ClassificationContextUnavailable,
                    "This section's target or supporting context crosses an interior UTF-8 boundary of a redacted line. Its original coordinates remain available, but no partial secret-bearing text was submitted.",
                    "Use the resource's read call to inspect the sanitized source; for a new evaluation, select complete lines.",
                ));
            };
            output.push_str(prefix);
            output.push_str(clean);
            offset = line.end;
        }
        let Some(tail) = self.raw.get(offset..range.end) else {
            return Err(ClassificationError::new(
                ErrorCode::ClassificationContextUnavailable,
                "This section's target or supporting context crosses an interior UTF-8 boundary. Its original coordinates remain available, but no partial text was submitted.",
                "Use the resource's read call to inspect the sanitized source; for a new evaluation, select complete lines.",
            ));
        };
        output.push_str(tail);
        Ok(output)
    }
}

#[cfg(test)]
mod tests;
