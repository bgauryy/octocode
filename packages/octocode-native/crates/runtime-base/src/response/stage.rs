//! Public response stage: the one boundary between executed rows and the
//! envelope a caller receives. Execution (dispatch, selection inference)
//! finishes first; this stage owns the order of output-row isolation,
//! continuation shaping, paging, and final contract validation. It returns
//! JSON only, identically for every surface: MCP, CLI JSON, and the CLI's
//! views, which print from the same envelope.

use super::page_model::ResponsePageOptions;
use super::pager::{ResponseError, ResponseInput, SavedPages};
use crate::contracts::{self, ContractValidationError};
use crate::execution::{ExecutionContext, ExecutionError};
use crate::id::ToolId;
use crate::response::outcome::ToolOutcome;
use crate::response::result::ErrorClass;
use crate::security::Sanitized;
use serde_json::Value;

pub struct StageInput {
    pub tool: ToolId,
    /// The `{results}` envelope after evidence selection, sealed by the
    /// output gate; the stage reshapes it only through [`Sanitized::edit`]
    /// and [`Sanitized::cut`].
    pub structured: Sanitized,
    pub options: ResponsePageOptions,
    pub failure: Option<ErrorClass>,
    pub auto_page_chars: usize,
    /// False only when saved-result storage failed and the complete result
    /// must be returned without an unusable display continuation.
    pub allow_auto_paging: bool,
}

pub struct Staged {
    pub result: Result<ToolOutcome, ContractValidationError>,
    pub next: Option<super::cursor::Cursor>,
    /// Whether preparation enabled text windowing, even on a complete single page.
    pub paging: bool,
}

/// The page-independent half of the stage: selection receipts, line
/// numbers, one key order per list, output validation (row violations isolated, marking `failure`)
/// and continuation shaping.
/// A settled envelope is what a page replay stores, so its later pages are
/// neither validated nor shaped again. The notes it returns are facts of this
/// call alone, for its own response ([`state_call_notes`]).
pub fn settle(
    tool: ToolId,
    structured: &mut Sanitized,
    response_query: &Value,
    failure: &mut Option<ErrorClass>,
) -> Result<Vec<String>, ContractValidationError> {
    structured.edit(|structured| settle_value(tool, structured, response_query, failure))
}

/// States the `notes` of the call that executed the rows ([`settle`]) on its
/// response. They ride that page outside the plan and the measure, and no
/// page read later through a cursor carries them: a replayed page is cut
/// from the settled envelope, by a call that waited for none of it.
pub fn state_call_notes(outcome: &mut ToolOutcome, notes: &[String]) {
    outcome
        .structured_content
        .edit(|envelope| super::notices::state_call_notes(envelope, notes));
}

/// Gives the result rows of `structured` their public shape: the guidance
/// their type keeps, then [`publish_rows`], then what each repeats stated
/// once, as the contract plans it, only beside a value that is served (a
/// complete page's `total` is not). Validation checks this shape and paging
/// cuts it, so [`super::read_share::published_row_chars`] sizes a row with
/// it. Only [`settle`] also groups a listing's folders and drops the
/// `outOfRange` flag: a row is priced with both, never short.
pub(super) fn shape_rows(tool: ToolId, structured: &mut Value, response_query: &Value) {
    super::workflow_lead::retain_guidance(tool, structured, response_query);
    publish_rows(structured, |rows| {
        super::numbered::number_read_rows(tool, rows);
    });
    super::hoist::apply(tool, structured);
}

/// The part of [`shape_rows`] a source read's page is cut by
/// ([`super::read_share::published_chars`]): notices placed, source lines
/// numbered (`number`) and page blocks in their public shape. Hosts show agents this
/// JSON, so source reads carry their line numbers in `content` itself.
pub(super) fn publish_rows(structured: &mut Value, number: impl FnOnce(&mut Value)) {
    super::notices::place(structured, "results");
    number(structured);
    super::pages::publish_rows(structured);
}

fn settle_value(
    tool: ToolId,
    structured: &mut Value,
    response_query: &Value,
    failure: &mut Option<ErrorClass>,
) -> Result<Vec<String>, ContractValidationError> {
    super::pages::state_out_of_range(structured);
    // A listing publishes each directory's entries as one folder group.
    super::hoist::folder_groups(tool, structured);
    shape_rows(tool, structured, response_query);
    super::key_order::order_rows(tool, structured);
    // Validate the complete, sanitized rows before deriving error state or a
    // pagination snapshot from them.
    if isolate_output_rows(tool.as_str(), structured)? && failure.is_none() {
        *failure = Some(ErrorClass::Unservable);
    }
    Ok(Vec::new())
}

/// The page-dependent half of the stage over a [`settle`]d envelope: paging
/// and the paged shape's contract check. `keep` (a first execution's replay
/// seed) receives the settled envelope only when the response pages, so a
/// response that fits one page is never copied.
pub fn respond(
    input: StageInput,
    keep: Option<&mut Option<Sanitized>>,
    context: &ExecutionContext,
) -> Result<Staged, ExecutionError> {
    let StageInput {
        tool,
        structured,
        mut options,
        failure,
        auto_page_chars,
        allow_auto_paging,
        ..
    } = input;
    let all_failed = response_all_failed(&structured);
    if allow_auto_paging {
        options.auto_paginate(&structured, auto_page_chars);
    }
    if options.paging
        && let Some(slot) = keep
    {
        *slot = Some(structured.clone());
    }
    context.check()?;
    let reshaped = options.paging;
    let mut structured_content = structured;
    let mut next = None;
    structured_content
        .edit(|structured| {
            let prepared = super::pager::prepare(
                ResponseInput {
                    tool,
                    structured: std::mem::take(structured),
                    options,
                },
                &context.cancellation,
            )?;
            *structured = prepared.value;
            next = prepared.next;
            Ok(())
        })
        .map_err(response_failure)?;
    context.check()?;
    Ok(Staged {
        result: finish(tool, structured_content, reshaped, failure, all_failed),
        next,
        paging: reshaped,
    })
}

/// A later page of a saved response: cut from `pages`, the memo built from
/// its settled `envelope` on the first read, so the envelope is neither
/// copied nor re-planned per page. `input.structured` is unused.
pub fn respond_saved(
    input: StageInput,
    envelope: &Sanitized,
    pages: &SavedPages,
    context: &ExecutionContext,
) -> Result<Staged, SavedPageError> {
    let StageInput {
        tool,
        options,
        failure,
        ..
    } = input;
    let all_failed = response_all_failed(envelope);
    context.check()?;
    let reshaped = options.paging;
    let mut next = None;
    let structured_content = envelope
        .cut(|envelope| {
            let prepared = super::pager::prepare_saved(
                &ResponseInput {
                    tool,
                    structured: Value::Null,
                    options,
                },
                envelope,
                pages,
                &context.cancellation,
            )?;
            next = prepared.next;
            Ok(prepared.value)
        })
        .map_err(|error| match error {
            ResponseError::InvalidPage => SavedPageError::Changed,
            other => SavedPageError::Failed(response_failure(other)),
        })?;
    context.check()?;
    Ok(Staged {
        result: finish(tool, structured_content, reshaped, failure, all_failed),
        next,
        paging: reshaped,
    })
}

/// Why a page could not be cut from a saved response.
#[derive(Debug, Eq, PartialEq)]
pub enum SavedPageError {
    /// The cursor's snapshot is not the saved response's (it changed under
    /// the cursor), or the page is past its end: the walk restarts.
    Changed,
    Failed(ExecutionError),
}

impl From<ExecutionError> for SavedPageError {
    fn from(error: ExecutionError) -> Self {
        Self::Failed(error)
    }
}

/// The paged shape's contract check, then the outcome. Page shaping crosses
/// the public contract as well; rows validated before paging and left
/// unpaged are not validated twice.
fn finish(
    tool: ToolId,
    mut structured_content: Sanitized,
    reshaped: bool,
    failure: Option<ErrorClass>,
    all_failed: bool,
) -> Result<ToolOutcome, ContractValidationError> {
    structured_content.edit(super::page_receipts::drop_later_page_receipts);
    let paged = reshaped
        || structured_content
            .get(super::continuations::RESPONSE_NEXT)
            .is_some();
    if paged {
        structured_content
            .edit(|structured| contracts::validate_output_in_place(tool.as_str(), structured))?;
    }
    Ok(ToolOutcome {
        structured_content,
        failure,
        all_failed,
        continued: None,
    })
}

fn response_failure(error: ResponseError) -> ExecutionError {
    match error {
        ResponseError::Cancelled => ExecutionError::Cancelled,
        ResponseError::StructuredContentMustBeObject
        | ResponseError::Unserializable
        | ResponseError::InvalidPage
        | ResponseError::InvalidEvidence(_) => ExecutionError::WorkerFailed,
    }
}

/// Repair malformed result rows before the response is paged.
/// Envelope violations remain fatal so pagination never snapshots invalid data.
pub fn isolate_output_rows(
    tool: &str,
    structured: &mut Value,
) -> Result<bool, ContractValidationError> {
    let Err(error) = contracts::validate_output_in_place(tool, structured) else {
        return Ok(false);
    };
    // Attach recovery guidance before schema validation so isolated rows
    // are always schema-verified in their final published shape.
    let Some(patched) = contracts::isolate_row_violations_with(tool, structured, &error, |data| {
        if crate::id::ToolId::from_name(tool).is_some() {
            super::rows::attach_error_hint(&super::output::SharedOutput, data, &Value::Null);
        }
    }) else {
        return Err(error);
    };
    *structured = patched;
    Ok(true)
}

pub fn response_all_failed(structured: &Value) -> bool {
    structured
        .get("results")
        .and_then(Value::as_array)
        .is_some_and(|rows| !rows.is_empty() && rows.iter().all(|row| row["status"] == "error"))
}

#[cfg(test)]
mod tests;
