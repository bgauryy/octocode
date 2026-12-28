use super::{LineIndex, resolve_position_in_file_content};
use crate::types::LspFuzzyPosition;

fn fuzzy(name: &str, line_hint: Option<u32>) -> LspFuzzyPosition {
    LspFuzzyPosition {
        symbol_name: name.to_owned(),
        line_hint,
        order_hint: None,
    }
}

mod anchors;
mod declarations;
mod declared_lines;
mod escaped_identifiers;
mod line_arithmetic;
mod line_scan_comments;
mod lines_and_budget;
mod local_binding_oxc;
mod local_bindings;
mod named_heritage;
mod raw_identifiers;
