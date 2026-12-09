//! Merge conflicts in a file's text: finding the blocks git marked and resolving one.
//!
//! Git writes a conflict as
//!
//! ```text
//! <<<<<<< HEAD
//! the current side
//! ||||||| base          (only with the diff3 conflict style)
//! the common ancestor
//! =======
//! the incoming side
//! >>>>>>> other-branch
//! ```
//!
//! with each marker at the start of a line.

use std::ops::Range;

/// One conflict in a text. All ranges are byte ranges into that text and cover whole lines,
/// newlines included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// From the `<<<<<<<` line to the end of the `>>>>>>>` line.
    pub whole: Range<usize>,
    /// The lines of the current side (the branch being merged into).
    pub current: Range<usize>,
    /// The lines of the incoming side (the branch being merged).
    pub incoming: Range<usize>,
}

/// Which side of a conflict to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Current,
    Incoming,
    /// The current side, then the incoming side.
    Both,
}

/// The conflicts of `text`, in order. A block that is not closed (a marker without the ones
/// that must follow it) is not a conflict and is left alone.
pub fn blocks(text: &str) -> Vec<Block> {
    /// Where in a block the scan is, with the offsets found so far.
    enum At {
        Outside,
        Current {
            start: usize,
            body: usize,
        },
        Base {
            start: usize,
            current: Range<usize>,
        },
        Incoming {
            start: usize,
            current: Range<usize>,
            body: usize,
        },
    }
    let mut found = Vec::new();
    let mut at = At::Outside;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let next = offset + line.len();
        // A marker is seven of its character, then the end of the line or a space.
        let marker = |c: char| {
            line.strip_prefix(&c.to_string().repeat(7))
                .is_some_and(|rest| rest.starts_with([' ', '\n', '\r']) || rest.is_empty())
        };
        at = match at {
            _ if marker('<') => At::Current {
                start: offset,
                body: next,
            },
            At::Current { start, body } if marker('|') => At::Base {
                start,
                current: body..offset,
            },
            At::Current { start, body } if marker('=') => At::Incoming {
                start,
                current: body..offset,
                body: next,
            },
            At::Base { start, current } if marker('=') => At::Incoming {
                start,
                current,
                body: next,
            },
            At::Incoming {
                start,
                current,
                body,
            } if marker('>') => {
                found.push(Block {
                    whole: start..next,
                    current,
                    incoming: body..offset,
                });
                At::Outside
            }
            other => other,
        };
        offset = next;
    }
    found
}

/// `text` with one conflict replaced by the side to keep.
pub fn resolve(text: &str, block: &Block, keep: Keep) -> String {
    let mut resolved = String::with_capacity(text.len());
    resolved.push_str(&text[..block.whole.start]);
    if keep != Keep::Incoming {
        resolved.push_str(&text[block.current.clone()]);
    }
    if keep != Keep::Current {
        resolved.push_str(&text[block.incoming.clone()]);
    }
    resolved.push_str(&text[block.whole.end..]);
    resolved
}

/// The 1-based line a block starts on, for scrolling to it.
pub fn line_of(text: &str, block: &Block) -> u32 {
    let breaks = text[..block.whole.start].matches('\n').count();
    u32::try_from(breaks).map_or(u32::MAX, |breaks| breaks.saturating_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "\
before
<<<<<<< HEAD
ours 1
ours 2
=======
theirs
>>>>>>> feature
between
<<<<<<< HEAD
mine
||||||| base
old
=======
>>>>>>> feature
after
";

    #[test]
    fn finds_blocks_with_and_without_a_base_section() {
        let found = blocks(TEXT);
        assert_eq!(found.len(), 2);
        assert_eq!(&TEXT[found[0].current.clone()], "ours 1\nours 2\n");
        assert_eq!(&TEXT[found[0].incoming.clone()], "theirs\n");
        assert!(TEXT[found[0].whole.clone()].starts_with("<<<<<<< HEAD\n"));
        assert!(TEXT[found[0].whole.clone()].ends_with(">>>>>>> feature\n"));
        // The base section belongs to neither side; an empty side is an empty range.
        assert_eq!(&TEXT[found[1].current.clone()], "mine\n");
        assert_eq!(&TEXT[found[1].incoming.clone()], "");
        assert_eq!((line_of(TEXT, &found[0]), line_of(TEXT, &found[1])), (2, 9));
    }

    #[test]
    fn resolving_keeps_the_chosen_side_and_removes_the_markers() {
        let first = &blocks(TEXT)[0];
        let current = resolve(TEXT, first, Keep::Current);
        assert!(current.starts_with("before\nours 1\nours 2\nbetween\n"));
        let incoming = resolve(TEXT, first, Keep::Incoming);
        assert!(incoming.starts_with("before\ntheirs\nbetween\n"));
        let both = resolve(TEXT, first, Keep::Both);
        assert!(both.starts_with("before\nours 1\nours 2\ntheirs\nbetween\n"));

        // Resolving every block, one at a time, leaves no marker.
        let mut text = TEXT.to_owned();
        while let Some(block) = blocks(&text).first().cloned() {
            text = resolve(&text, &block, Keep::Incoming);
        }
        assert_eq!(text, "before\ntheirs\nbetween\nafter\n");
    }

    #[test]
    fn text_that_only_looks_like_a_conflict_is_left_alone() {
        // No closing marker; a separator alone; markers not at the line start; too short.
        for text in [
            "<<<<<<< HEAD\nours\n=======\ntheirs\n",
            "title\n=======\nbody\n",
            " <<<<<<< HEAD\nx\n =======\ny\n >>>>>>> b\n",
            "<<<<<< HEAD\nx\n======\ny\n>>>>>> b\n",
            "",
        ] {
            assert!(blocks(text).is_empty(), "{text:?}");
        }
        // Windows line ends, and a last line without a newline.
        let crlf = "<<<<<<< HEAD\r\na\r\n=======\r\nb\r\n>>>>>>> x";
        let found = blocks(crlf);
        assert_eq!(found.len(), 1);
        assert_eq!(resolve(crlf, &found[0], Keep::Both), "a\r\nb\r\n");
    }
}
