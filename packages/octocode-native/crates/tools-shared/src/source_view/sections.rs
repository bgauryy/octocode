//! A Markdown file's sections: the one outline a block read widens to
//! ([`super::block`]) and a search hit names its section by, so the range
//! a hit states is the range `block:true` reads.

/// One section of a Markdown file, 1-based lines: its heading through the
/// line before the next heading of the same or a higher level, else the
/// file's last line, so a section holds its subsections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// The heading's text.
    pub name: String,
    /// The heading's level, 1 to 6.
    pub level: usize,
    /// The heading's line: the section's first.
    pub line: usize,
    /// The section's last line.
    pub end: usize,
}

/// The sections of the Markdown file at `path`, in line order, from the
/// headings `view:"symbols"` lists
/// ([`octocode_runtime_base::content::markdown_headings`]); `None` for a
/// path that is no Markdown file.
pub fn sections(content: &str, path: &str) -> Option<Vec<Section>> {
    let headings = octocode_runtime_base::content::markdown_headings(content, path)?;
    let last = content.lines().count();
    let sections = headings
        .iter()
        .enumerate()
        .map(|(at, heading)| Section {
            name: heading.text.clone(),
            level: heading.level,
            line: heading.line,
            end: headings[at + 1..]
                .iter()
                .find(|next| next.level <= heading.level)
                .map_or(last, |next| next.line - 1),
        })
        .collect();
    Some(sections)
}

/// Whether the file at `path` has sections ([`sections`] reads it as
/// Markdown), whatever it holds.
pub fn sectioned(path: &str) -> bool {
    octocode_runtime_base::content::markdown_headings("", path).is_some()
}

/// The innermost of `sections` holding `line`: the last one that starts at
/// or before it and ends at or after it.
pub fn innermost(sections: &[Section], line: usize) -> Option<&Section> {
    sections
        .iter()
        .rev()
        .find(|section| section.line <= line && line <= section.end)
}

#[cfg(test)]
mod tests;
