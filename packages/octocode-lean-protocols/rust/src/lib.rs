//! Make JSON Schemas and `rmcp` MCP servers lean for AI agents while preserving full Rust
//! `serde` runtime validation.

mod options;
mod preserve;
mod references;
#[cfg(feature = "rmcp")]
mod rmcp_ext;
mod signature;
mod simplify;
mod strict;
mod wire;
pub use strict::strip_strict_nulls;
pub use wire::stringify_schema;

pub use options::{
    LeanSchemaOptions, LeanSchemaResult, LeanSchemaStats, SignatureOptions, SimplifyMode,
    SimplifyOptions,
};
#[cfg(feature = "rmcp")]
pub use rmcp_ext::{LeanRmcpOptions, LeanServer, lean_tool};
pub use signature::render_signature;
pub use simplify::simplify_json_schema;

use serde_json::Value;

/// Compact 1-line legend explaining the TypeScript-like `signature` notation to an LLM.
pub const SIGNATURE_LEGEND: &str = "key?: optional · = v default · str<email> format · str</re/,len:2..20> regex and length · int[1..50] range, (0..1) exclusive · T[] array, T[1..5 items] its size · \"a\" | \"b\" choices · A & B: meets both · @switch(k) | \"tag\" => {...}: set k to the tag and put that variant's fields beside it · type Name = ...: shared shape · /* @rule: ... */ cross-field rule · /* */ description";

fn reduction_pct(raw: usize, next: usize) -> f64 {
    if raw == 0 {
        return 0.0;
    }
    (((raw as f64 - next as f64) / raw as f64) * 1000.0).round() / 10.0
}

/// Compiles a JSON Schema into both views an agent needs:
/// - `json`: protocol-valid Lean (or Strict) JSON Schema
/// - `signature`: compact TypeScript-like signature for prompts
///
/// Also returns exact UTF-8 byte reduction stats.
pub fn to_lean_schema(schema: &Value, options: &LeanSchemaOptions) -> LeanSchemaResult {
    let json = simplify_json_schema(schema, &options.json);
    // Render `signature` from the raw schema so `options.json` flags (`Strict`, `shorten_def_names`,
    // `fold_bounds_into_description`) never strip formats, rename types, or alter optionality.
    let signature = render_signature(schema, &options.signature);

    let raw_bytes = stringify_schema(schema).len();
    let json_bytes = stringify_schema(&json).len();
    let signature_bytes = signature.len();

    LeanSchemaResult {
        json,
        signature,
        stats: LeanSchemaStats {
            raw_bytes,
            json_bytes,
            signature_bytes,
            json_reduction_pct: reduction_pct(raw_bytes, json_bytes),
            signature_reduction_pct: reduction_pct(raw_bytes, signature_bytes),
        },
    }
}
