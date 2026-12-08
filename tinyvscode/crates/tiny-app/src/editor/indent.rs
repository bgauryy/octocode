//! A file's indentation: how deep each line is, the step between levels, and whether the
//! file indents with tabs or spaces. The indent guides and the editing operations read it.

/// The width of a tab in columns: the monospace font's tab is four spaces (`epaint`'s
/// `FontTweak::tab_size` default).
pub(crate) const TAB_COLUMNS: u16 = 4;
/// The indent unit when a file shows none (no line indents deeper than the one above it).
pub(crate) const DEFAULT_UNIT: u16 = 4;

/// The leading columns of a line, or `None` when it holds only whitespace.
pub(crate) fn leading_columns(line: &str) -> Option<u16> {
    let mut columns = 0u16;
    for ch in line.chars() {
        match ch {
            ' ' => columns = columns.saturating_add(1),
            '\t' => columns = columns.saturating_add(TAB_COLUMNS),
            '\r' => {}
            _ => return Some(columns),
        }
    }
    None
}

/// The most common step by which a line indents deeper than the one above it (2, 3, 4 or
/// 8 columns; a one-column step is alignment, not an indent).
pub(crate) fn indent_unit(columns: &[Option<u16>]) -> u16 {
    let mut counts = [0usize; 9];
    let mut above = 0u16;
    for &cols in columns.iter().flatten() {
        if let Some(step) = cols.checked_sub(above)
            && let Some(count) = counts.get_mut(usize::from(step))
        {
            *count += 1;
        }
        above = cols;
    }
    [4u16, 2, 8, 3]
        .into_iter()
        .max_by_key(|&step| counts[usize::from(step)])
        .filter(|&step| counts[usize::from(step)] > 0)
        .unwrap_or(DEFAULT_UNIT)
}

/// How a file indents: with tabs, or with this many spaces per level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Indent {
    Tabs,
    Spaces(u16),
}

impl Indent {
    /// The file's style from its first indented lines: tabs when more lines start with a tab
    /// than with a space, else spaces in the most common step ([`indent_unit`]); four spaces
    /// when nothing is indented.
    pub(crate) fn detect(text: &str) -> Self {
        const SAMPLE_LINES: usize = 2_000;
        let (mut tabs, mut spaces) = (0usize, 0usize);
        let mut columns = Vec::new();
        for line in text.split('\n').take(SAMPLE_LINES) {
            match line.as_bytes().first() {
                Some(b'\t') => tabs += 1,
                Some(b' ') => spaces += 1,
                _ => {}
            }
            columns.push(leading_columns(line));
        }
        if tabs > spaces {
            Self::Tabs
        } else {
            Self::Spaces(indent_unit(&columns))
        }
    }

    /// The text of one level.
    pub(crate) fn unit(self) -> String {
        match self {
            Self::Tabs => "\t".to_owned(),
            Self::Spaces(n) => " ".repeat(usize::from(n)),
        }
    }

    /// The columns of one level (a tab is [`TAB_COLUMNS`] wide).
    pub(crate) fn columns(self) -> u16 {
        match self {
            Self::Tabs => TAB_COLUMNS,
            Self::Spaces(n) => n,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_style_follows_the_file_and_an_unindented_file_gets_four_spaces() {
        assert_eq!(
            Indent::detect("a {\n  b {\n    c\n  }\n}\n"),
            Indent::Spaces(2)
        );
        assert_eq!(Indent::detect("a {\n\tb\n\t\tc\n}\n"), Indent::Tabs);
        assert_eq!(
            Indent::detect("plain\ntext\n"),
            Indent::Spaces(DEFAULT_UNIT)
        );
        assert_eq!(Indent::Spaces(2).unit(), "  ");
        assert_eq!(Indent::Tabs.unit(), "\t");
    }
}
