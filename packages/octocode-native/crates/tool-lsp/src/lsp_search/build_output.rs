//! TypeScript build-output mapping and declaration identifier helpers for
//! `lspSearch`. [`BuildOutput`] and [`is_declaration_file`] live in
//! [`octocode_tools_shared::import_resolution::build_output`] so `lspSearch`
//! and graph import resolution share one JSONC parser, cycle-safe `extends`
//! resolver, and `SourceStamp`-memoized config cache.

pub(super) use octocode_tools_shared::import_resolution::build_output::{
    BuildOutput, is_declaration_file,
};

/// The identifier that starts at zero-based `line` and UTF-16 `character` of
/// `text`, as a server's location names it.
pub(super) fn identifier_at(text: &str, line: u32, character: u32) -> Option<String> {
    let text = text.lines().nth(line as usize)?;
    let mut units = 0u32;
    let start = text.char_indices().find_map(|(at, c)| {
        let here = (units == character).then_some(at);
        units += u32::try_from(c.len_utf16()).unwrap_or(1);
        here
    })?;
    let name = text
        .get(start..)?
        .chars()
        .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$'))
        .collect::<String>();
    (!name.is_empty()).then_some(name)
}

/// The one-based first and last lines of the declaration of `name` in
/// `content`, the source of `file`: a module-scope one first (what a
/// package exports), else the first of that name.
pub(super) fn declaration_lines(content: &str, file: &str, name: &str) -> Option<(u64, u64)> {
    let facts = octocode_tools_shared::declarations::graph_facts(content, file)?;
    let named = || facts.declarations.iter().filter(|found| found.name == name);
    let found = named()
        .find(|found| found.parent.is_none())
        .or_else(|| named().next())?;
    Some((
        u64::from(found.range.start.line) + 1,
        u64::from(found.range.end.line.max(found.range.start.line)) + 1,
    ))
}

#[cfg(test)]
mod tests;
