//! The engine's tree-sitter parse: one worker-local parser, bounded by its
//! caller's deadline or stop signal and by the linear work bound.

pub(crate) use crate::grammar::parse::{
    ParseFailure, is_stopped, parse_ranges_before, parse_ranges_ending, parse_until_stopped,
    parse_with_deadline,
};
pub use crate::grammar::parse::{parse_before, whole_file_deadline};
