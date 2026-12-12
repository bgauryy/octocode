use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Output mode for Lean JSON Schema normalization.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SimplifyMode {
    /// Maximum boilerplate reduction for standard MCP and agent tool APIs.
    #[default]
    Lean,
    /// Provider-oriented object rewriting (`additionalProperties: false`,
    /// every key required, optional keys nullable).
    Strict,
    /// Retain JSON Schema validation keywords and annotations.
    Preserve,
}

/// Options controlling JSON Schema simplification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimplifyOptions {
    pub mode: SimplifyMode,
    /// Keep `additionalProperties: false` in `Lean` mode. Always true in `Strict` mode.
    pub preserve_strict: bool,
    /// Opt-in flattening of discriminated unions (`oneOf`/`anyOf` sharing a `const` discriminator)
    /// into a single flat object with a dispatch description. Ignored in `Strict` mode.
    pub flatten_discriminated_unions: bool,
    /// Fold constraint keywords (`format`, `pattern`, `minimum`, `minLength`, `default`, …)
    /// into compact `description` micro-tags. Default: `true`.
    pub fold_bounds_into_description: bool,
    /// Rename shared `$defs` / `definitions` keys to `d0`, `d1`, … in `Lean` mode.
    pub shorten_def_names: bool,
}

impl Default for SimplifyOptions {
    fn default() -> Self {
        Self {
            mode: SimplifyMode::Lean,
            preserve_strict: false,
            flatten_discriminated_unions: false,
            fold_bounds_into_description: true,
            shorten_def_names: false,
        }
    }
}

/// Options controlling TypeScript-like compact signature rendering.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SignatureOptions {
    /// Include field `/* description */` comments. Default: `true`.
    pub include_descriptions: bool,
    pub multiline: bool,
    pub include_rules: bool,
    pub show_strict: bool,
}

impl Default for SignatureOptions {
    fn default() -> Self {
        Self {
            include_descriptions: true,
            multiline: false,
            include_rules: true,
            show_strict: false,
        }
    }
}

/// Combined options for [`crate::to_lean_schema`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeanSchemaOptions {
    pub json: SimplifyOptions,
    pub signature: SignatureOptions,
}

/// UTF-8 byte reduction measurements relative to the input JSON Schema.
#[derive(Debug, Clone, PartialEq)]
pub struct LeanSchemaStats {
    pub raw_bytes: usize,
    pub json_bytes: usize,
    pub signature_bytes: usize,
    pub json_reduction_pct: f64,
    pub signature_reduction_pct: f64,
}

/// Result of [`crate::to_lean_schema`].
#[derive(Debug, Clone, PartialEq)]
pub struct LeanSchemaResult {
    pub json: Value,
    pub signature: String,
    pub stats: LeanSchemaStats,
}
