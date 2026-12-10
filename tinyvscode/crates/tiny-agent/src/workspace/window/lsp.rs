//! Query arguments for the read-only `diagnostics` and `lsp` tools.

/// Query arguments for the read-only `diagnostics` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticsQuery {
    pub path: Option<String>,
    pub severity: Option<String>,
    pub offset: usize,
    pub limit: usize,
    pub wait_for_diagnostics_ms: u64,
}

/// Sub-operation of the read-only `lsp` tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LspAction {
    Symbols,
    Definition,
    TypeDefinition,
    Implementation,
    Declaration,
    Hover,
    References,
    DocumentSymbols,
    InlayHints,
    Rename,
    Formatting,
    CodeActions,
}

/// Query arguments for the read-only `lsp` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspQuery {
    pub action: LspAction,
    pub query: Option<String>,
    pub path: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub limit: usize,
    pub refactor: RefactorQuery,
}

/// Inputs for read-only refactoring previews. Formatting options must be explicit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefactorQuery {
    pub new_name: Option<String>,
    pub tab_size: Option<u32>,
    pub insert_spaces: Option<bool>,
}
