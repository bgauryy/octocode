use super::{INDEX, filters, narrows, request_narrows};
use crate::id::ToolId;

/// The index is readable, and a field it does not hold is never one a call
/// may go without.
#[test]
fn an_unlisted_field_narrows() {
    assert!(INDEX["tools"]["structureSearch"]["fields"]["include"].is_array());
    assert!(narrows(ToolId::StructureSearch, "zzUnlisted"));
    assert!(narrows(ToolId::StructureSearch, "include"));
    assert!(narrows(ToolId::GhSearchHistory, "filters"));
    assert!(!narrows(ToolId::StructureSearch, "sort"));
    assert!(!request_narrows("responseChars"));
    assert!(request_narrows("cursor"), "it picks the page that answers");
    assert!(request_narrows("zzUnlisted"));
}

/// A filter keeps some rows of its source; a field that says what to read, one
/// that shapes the answer and one the index does not hold are no filter, though
/// the first and the last narrow. Every filter narrows.
#[test]
fn a_filter_is_a_condition_on_the_rows_of_a_source() {
    assert!(filters(ToolId::StructureSearch, "nameRegex"));
    assert!(filters(ToolId::GhGetFileContent, "matchString"));
    for (tool, source) in [
        (ToolId::ArtifactSearch, "version"),
        (ToolId::LspSearch, "symbolName"),
        (ToolId::StructureSearch, "zzUnlisted"),
    ] {
        assert!(!filters(tool, source) && narrows(tool, source), "{source}");
    }
    assert!(!filters(ToolId::StructureSearch, "sort"));
    for tool in ToolId::ALL {
        let fields = INDEX["tools"][tool.as_str()]["fields"].as_object();
        for field in fields.into_iter().flatten().map(|(field, _)| field) {
            assert!(!filters(tool, field) || narrows(tool, field), "{field}");
        }
    }
}
