//! structureSearch `match`: file and match pages, clipped values, captures,
//! scan windows and the reads a match offers.
use super::test_rows::*;
use octocode_contract_types::ErrorCode;
use octocode_runtime_base::test_support::Fixture;
use serde_json::json;

mod absence;
mod extensions;
mod grammars;
mod huge;
mod key_blocks;
mod listed;
mod pages;
mod rows;
mod source_limit;
mod stream;
mod values;
