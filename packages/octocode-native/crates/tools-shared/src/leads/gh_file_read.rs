//! Typed ghGetFileContent reads one tool offers into GitHub file content:
//! the file, and an optional match, line window or plain start. A value the
//! contract rejects (an empty path, a zero line) yields no read.
use octocode_contract_types::{
    CaseMode, ContextLines, GhGetFileContentQuery, GhGetFileContentQueryContent0,
    GhGetFileContentQueryContentMatchString, RegexEngine,
};

/// The file a read names: `ref` unset reads the default branch.
pub struct Target<'a> {
    pub owner: &'a str,
    pub repo: &'a str,
    pub path: &'a str,
    pub reference: Option<&'a str>,
}

/// How a read matches text: the terms, and how they are read.
pub struct Terms {
    pub terms: Vec<String>,
    pub case_mode: CaseMode,
    pub regex_engine: RegexEngine,
}

impl Terms {
    /// `terms` as plain, smart-case literals.
    pub fn literal(terms: Vec<String>) -> Self {
        Self {
            terms,
            case_mode: CaseMode::Smart,
            regex_engine: RegexEngine::Literal,
        }
    }
}

/// Omit the default literal engine for localSearch leads.
pub fn named_engine(engine: RegexEngine) -> Option<RegexEngine> {
    (engine != RegexEngine::Literal).then_some(engine)
}

/// A ghGetFileContent read of `target` for `terms`, `context` lines around
/// each match (unset: the contract's), whole declarations with `block`.
pub fn match_read(
    target: &Target<'_>,
    terms: Terms,
    context: Option<(i64, i64)>,
    block: bool,
) -> Option<GhGetFileContentQuery> {
    let terms_list = terms
        .terms
        .iter()
        .map(|term| term.as_str().try_into().ok())
        .collect::<Option<Vec<_>>>()?;
    Some(
        GhGetFileContentQueryContentMatchString {
            block: block.then_some(true),
            case_mode: terms.case_mode,
            context_lines: context.map(|(before, after)| ContextLines { after, before }),
            match_string: terms_list.into(),
            owner: target.owner.try_into().ok()?,
            path: target.path.try_into().ok()?,
            ranges: Vec::new(),
            read_progress: None,
            ref_: target.reference.map(TryInto::try_into).transpose().ok()?,
            // An omitted engine lets the file reader retry literal misses as regexes.
            regex_engine: Some(terms.regex_engine),
            repo: target.repo.try_into().ok()?,
            view: None,
        }
        .into(),
    )
}

/// A ghGetFileContent read of `target`'s start, in the view the minify
/// setting gives an omitted one.
pub fn plain_read(target: &Target<'_>) -> Option<GhGetFileContentQuery> {
    Some(
        GhGetFileContentQueryContent0 {
            owner: target.owner.try_into().ok()?,
            path: target.path.try_into().ok()?,
            read_progress: None,
            ref_: target.reference.map(TryInto::try_into).transpose().ok()?,
            repo: target.repo.try_into().ok()?,
            view: None,
        }
        .into(),
    )
}
