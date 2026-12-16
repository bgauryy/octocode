use super::{INDEX, narrows, request_narrows};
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
