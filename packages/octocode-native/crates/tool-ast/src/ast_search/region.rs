use octocode_contract_types::ErrorCode;
use octocode_contract_types::{AstMatchScope, AstMatchScopeMode, AstScopePoint};
use octocode_engine::text::LineIndex;
use octocode_runtime_base::response::result::ToolError;
use octocode_syntax::structural::StructuralDetailedMatch;

pub(super) fn select(
    scope: &AstMatchScope,
    source: &str,
    matches: &mut Vec<StructuralDetailedMatch>,
) -> Result<(), ToolError> {
    let index = LineIndex::tree_sitter(source);
    let point = |point: &AstScopePoint, line_end: bool| {
        let invalid = || {
            ToolError::new(
                ErrorCode::InvalidInput,
                "scope positions must lie in the file's shown text, after redaction, as match rows count them (1-based UTF-16 columns).",
            )
        };
        let row = u32::try_from(point.line.get() - 1).map_err(|_| invalid())?;
        let start = index.line_start(row as usize).ok_or_else(invalid)?;
        // No column: the start of the line, or for an end the end of its text.
        let column = match point.column {
            Some(column) => u32::try_from(column.get() - 1).map_err(|_| invalid())?,
            None if line_end => {
                let next = index.line_start(row as usize + 1).unwrap_or(source.len());
                let text = source
                    .get(start..next)
                    .ok_or_else(invalid)?
                    .trim_end_matches(['\n', '\r']);
                let text = if row == 0 {
                    text.strip_prefix('\u{feff}').unwrap_or(text)
                } else {
                    text
                };
                u32::try_from(text.encode_utf16().count()).map_err(|_| invalid())?
            }
            None => 0,
        };
        let byte = index.position_to_byte(source, row, column) as usize;
        let prefix = source.get(start..byte).ok_or_else(invalid)?;
        let prefix = if row == 0 {
            prefix.strip_prefix('\u{feff}').unwrap_or(prefix)
        } else {
            prefix
        };
        if prefix.encode_utf16().count() != column as usize {
            return Err(invalid());
        }
        Ok((point.line.get(), u64::from(column) + 1))
    };
    let start = point(&scope.start, false)?;
    let end = point(&scope.end, true)?;
    if start >= end {
        return Err(ToolError::new(
            ErrorCode::InvalidInput,
            "scope start must precede its end",
        ));
    }
    matches.retain(|matched| {
        let a = (
            u64::from(matched.start_line),
            u64::from(matched.start_col) + 1,
        );
        let b = (u64::from(matched.end_line), u64::from(matched.end_col) + 1);
        match scope.mode {
            AstMatchScopeMode::Contained => start <= a && b <= end,
            AstMatchScopeMode::Overlap => a < end && start < b,
        }
    });
    Ok(())
}
