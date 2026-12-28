use octocode_engine::text::analysis::{
    BoundSource, MapBudget, ObservedSpan, SourceDescriptors, UnitHandle,
};
use octocode_runtime_base::execution::cancel::CancellationCheck;
use octocode_runtime_base::response::result::ToolError;
use octocode_runtime_base::response::source_evidence::{self, ProjectionBudget, ProjectionLimits};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) struct FileEvidence<'source, 'budget, 'cancel> {
    source: &'source BoundSource<'source>,
    maps: &'budget mut MapBudget<'cancel>,
    projection: ProjectionBudget,
    cancel: &'cancel dyn CancellationCheck,
    units: BTreeSet<UnitHandle>,
}

impl<'source, 'budget, 'cancel> FileEvidence<'source, 'budget, 'cancel> {
    pub(super) fn new(
        source: &'source BoundSource<'source>,
        maps: &'budget mut MapBudget<'cancel>,
        cancel: &'cancel dyn CancellationCheck,
    ) -> Self {
        Self {
            source,
            maps,
            projection: ProjectionBudget::new(ProjectionLimits::default()),
            cancel,
            units: BTreeSet::new(),
        }
    }

    pub(super) fn span(
        &mut self,
        row: &mut Value,
        span: ObservedSpan,
        range_key: &str,
        origin_key: &str,
        digest: bool,
    ) -> Result<(), ToolError> {
        let origin = self
            .source
            .project(span, self.maps)
            .map_err(ToolError::source)?;
        let origin = source_evidence::project_origin(&origin, &mut self.projection, self.cancel)?;
        let range = source_evidence::project_range(span.range)?;
        row[range_key] = serde_json::to_value(range).map_err(encoding_error)?;
        row[origin_key] = serde_json::to_value(origin).map_err(encoding_error)?;
        if digest {
            row["sourceDigest"] = Value::String(
                self.source
                    .representation_for_unit(span.unit)
                    .map_err(ToolError::source)?
                    .source_digest
                    .clone(),
            );
        }
        self.units.insert(span.unit);
        Ok(())
    }

    pub(super) fn finish(self) -> Result<SourceDescriptors, ToolError> {
        self.source
            .descriptors_for_units(&self.units.into_iter().collect::<Vec<_>>(), self.maps)
            .map_err(ToolError::source)
    }
}

fn encoding_error(error: serde_json::Error) -> ToolError {
    ToolError::new(
        octocode_contract_types::ErrorCode::ExecutionFailed,
        format!("Could not encode source correspondence: {error}"),
    )
}

pub(super) fn attach_page(
    row: &mut Value,
    descriptors: &SourceDescriptors,
    cancel: &dyn CancellationCheck,
) -> Result<(), ToolError> {
    let mut budget = ProjectionBudget::new(ProjectionLimits::default());
    let ids = budget.admit_json_evidence(row, cancel)?;
    if ids.is_empty() {
        return Ok(());
    }
    let projected = source_evidence::project_descriptors(
        descriptors,
        ids.iter().map(String::as_str),
        &mut budget,
        cancel,
    )?;
    let mut evidence = serde_json::to_value(projected).map_err(encoding_error)?;
    whole_byte_counts(&mut evidence);
    row["sourceEvidence"] = evidence;
    Ok(())
}

/// Each snapshot's `bomBytes` as the integer it is: the wire type reads the
/// contract's closed set of byte counts as floats (`0.0`).
fn whole_byte_counts(evidence: &mut Value) {
    for snapshot in evidence["snapshots"].as_array_mut().into_iter().flatten() {
        // A whole float prints without a fraction (`0`), which reads back
        // as the integer.
        if let Some(count) = snapshot["bomBytes"]
            .as_f64()
            .and_then(|count| count.to_string().parse::<u64>().ok())
        {
            snapshot["bomBytes"] = Value::from(count);
        }
    }
}
