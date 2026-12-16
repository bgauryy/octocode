//! structureSearch runs two engines: a listing (tree, files) walks names in
//! `tool-local`; a code-shape operation (match, syntaxTree, symbols) parses
//! source in `tool-ast`. The row splits here, once, so each engine takes only
//! its own operations and neither needs an arm for the other's.
//!
//! Both halves read and write the generated [`StructureSearchQuery`]: a row
//! that names the other engine's operation fails to parse as this one's.

use octocode_contract_types::{
    StructureSearchQuery, StructureSearchQueryFiles, StructureSearchQueryMatch,
    StructureSearchQueryMatchPaths, StructureSearchQuerySymbols,
    StructureSearchQuerySyntaxTreeFile, StructureSearchQuerySyntaxTreeSnippet,
    StructureSearchQueryTree,
};

/// A listing row: names, sizes and dates of a walk.
#[expect(
    clippy::large_enum_variant,
    reason = "one query row, moved by value to its one engine; never stored or collected"
)]
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "StructureSearchQuery", into = "StructureSearchQuery")]
pub enum ListingRow {
    Tree(StructureSearchQueryTree),
    Files(StructureSearchQueryFiles),
}

/// A code-shape row: matches of a rule, a syntax tree or declarations.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "StructureSearchQuery", into = "StructureSearchQuery")]
pub enum CodeShape {
    Match(StructureSearchQueryMatch),
    MatchPaths(StructureSearchQueryMatchPaths),
    SyntaxTreeFile(StructureSearchQuerySyntaxTreeFile),
    SyntaxTreeSnippet(StructureSearchQuerySyntaxTreeSnippet),
    Symbols(StructureSearchQuerySymbols),
}

/// One structureSearch row, by the engine that runs it.
#[expect(
    clippy::large_enum_variant,
    reason = "one query row, matched once by dispatch and moved to its engine; never stored or collected"
)]
#[derive(Clone, Debug, PartialEq)]
pub enum Engine {
    Listing(ListingRow),
    CodeShape(CodeShape),
}

impl From<StructureSearchQuery> for Engine {
    fn from(row: StructureSearchQuery) -> Self {
        match row {
            StructureSearchQuery::Tree(row) => Self::Listing(ListingRow::Tree(row)),
            StructureSearchQuery::Files(row) => Self::Listing(ListingRow::Files(row)),
            StructureSearchQuery::Match(row) => Self::CodeShape(CodeShape::Match(row)),
            StructureSearchQuery::MatchPaths(row) => Self::CodeShape(CodeShape::MatchPaths(row)),
            StructureSearchQuery::SyntaxTreeFile(row) => {
                Self::CodeShape(CodeShape::SyntaxTreeFile(row))
            }
            StructureSearchQuery::SyntaxTreeSnippet(row) => {
                Self::CodeShape(CodeShape::SyntaxTreeSnippet(row))
            }
            StructureSearchQuery::Symbols(row) => Self::CodeShape(CodeShape::Symbols(row)),
        }
    }
}

/// A row parsed for one engine names the other engine's operation.
#[derive(Clone, Debug, PartialEq)]
pub struct OtherEngine(pub &'static str);

impl std::fmt::Display for OtherEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a structureSearch {} row", self.0)
    }
}

impl std::error::Error for OtherEngine {}

impl TryFrom<StructureSearchQuery> for ListingRow {
    type Error = OtherEngine;
    fn try_from(row: StructureSearchQuery) -> Result<Self, Self::Error> {
        match Engine::from(row) {
            Engine::Listing(row) => Ok(row),
            Engine::CodeShape(_) => Err(OtherEngine("match, syntaxTree or symbols")),
        }
    }
}

impl TryFrom<StructureSearchQuery> for CodeShape {
    type Error = OtherEngine;
    fn try_from(row: StructureSearchQuery) -> Result<Self, Self::Error> {
        match Engine::from(row) {
            Engine::CodeShape(row) => Ok(row),
            Engine::Listing(_) => Err(OtherEngine("tree or files")),
        }
    }
}

impl From<ListingRow> for StructureSearchQuery {
    fn from(row: ListingRow) -> Self {
        match row {
            ListingRow::Tree(row) => Self::Tree(row),
            ListingRow::Files(row) => Self::Files(row),
        }
    }
}

impl From<CodeShape> for StructureSearchQuery {
    fn from(row: CodeShape) -> Self {
        match row {
            CodeShape::Match(row) => Self::Match(row),
            CodeShape::MatchPaths(row) => Self::MatchPaths(row),
            CodeShape::SyntaxTreeFile(row) => Self::SyntaxTreeFile(row),
            CodeShape::SyntaxTreeSnippet(row) => Self::SyntaxTreeSnippet(row),
            CodeShape::Symbols(row) => Self::Symbols(row),
        }
    }
}

#[cfg(test)]
mod tests;
