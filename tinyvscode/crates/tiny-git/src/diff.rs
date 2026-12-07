//! Unified diff parsing, and patches rebuilt from part of a hunk.

use std::fmt::Write as _;

use anyhow::{Result, bail};

/// The diff of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileDiff {
    /// Everything before the first hunk (`diff --git`, mode lines, `---`, `+++`), newline
    /// terminated. A patch for `git apply` is this header plus hunks.
    pub header: String,
    pub hunks: Vec<Hunk>,
    /// Git reported the file as binary: there are no hunks to show or to stage.
    pub binary: bool,
}

impl FileDiff {
    pub fn is_empty(&self) -> bool {
        self.hunks.is_empty() && !self.binary
    }

    /// Builds a patch that carries only the selected changed lines. `selection` lists, per
    /// hunk index, the indexes into that hunk's `lines`; context lines in it are ignored and
    /// a hunk with no selected change is left out. `reverse` says the patch will be applied
    /// with `git apply -R`.
    ///
    /// A change that is left out must still match the file the patch is applied to. Applied
    /// forward the patch is checked against the old side, so a skipped removal stays as
    /// context and a skipped addition disappears. Applied in reverse it is checked against
    /// the new side, so the roles swap. Hunk positions on the other side are shifted by the
    /// lines the earlier hunks of the patch add or remove.
    ///
    /// Returns `Ok(None)` when no changed line is selected, and an error when the selection
    /// cannot be written as a patch (see [`Hunk::partial`]).
    pub fn patch(
        &self,
        selection: &[(usize, Vec<usize>)],
        reverse: bool,
    ) -> Result<Option<String>> {
        let mut picked: Vec<&(usize, Vec<usize>)> = selection.iter().collect();
        picked.sort_by_key(|(hunk, _)| *hunk);
        let mut patch = String::new();
        let mut shift = 0i64;
        for (index, lines) in picked {
            let Some(hunk) = self.hunks.get(*index) else {
                bail!("the diff has no hunk {index}");
            };
            let Some((body, old_count, new_count)) = hunk.partial(lines, reverse)? else {
                continue;
            };
            let (old_start, new_start) = if reverse {
                (i64::from(hunk.new_start) - shift, i64::from(hunk.new_start))
            } else {
                (i64::from(hunk.old_start), i64::from(hunk.old_start) + shift)
            };
            shift += i64::from(new_count) - i64::from(old_count);
            write!(
                patch,
                "@@ -{},{} +{},{} @@{}\n{}",
                old_start.max(0),
                old_count,
                new_start.max(0),
                new_count,
                hunk.section,
                body
            )
            .expect("invariant: writing to a String cannot fail");
        }
        Ok((!patch.is_empty()).then(|| format!("{}{}", self.header, patch)))
    }
}

/// One `@@` block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    /// The text git puts after the second `@@` (usually the enclosing function).
    pub section: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

/// One line of a hunk, without its `+`, `-` or space prefix and without its newline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub text: String,
    /// Line number in the old file; `None` for an added line.
    pub old_no: Option<u32>,
    /// Line number in the new file; `None` for a removed line.
    pub new_no: Option<u32>,
    /// The file has no newline after this line (git's `\ No newline at end of file`).
    pub no_newline: bool,
}

impl Hunk {
    /// The `@@ -a,b +c,d @@ section` line.
    pub fn title(&self) -> String {
        format!(
            "@@ -{},{} +{},{} @@{}",
            self.old_start, self.old_count, self.new_start, self.new_count, self.section
        )
    }

    /// The body of this hunk with only the `selected` changed lines, and its old and new
    /// line counts. See [`FileDiff::patch`].
    ///
    /// A line that has no newline after it must stay the last line of its side. A selection
    /// that would put another line after it (for example only the second of two lines
    /// appended to a file that did not end in a newline) is refused: git would join the two
    /// lines into one that exists in neither version.
    fn partial(&self, selected: &[usize], reverse: bool) -> Result<Option<(String, u32, u32)>> {
        let mut body = String::new();
        // The prefix of each written line that has no newline after it, with its position.
        let mut written = Vec::new();
        let mut unterminated = Vec::new();
        let (mut old_count, mut new_count) = (0u32, 0u32);
        let mut changed = false;
        for (index, line) in self.lines.iter().enumerate() {
            let keep = selected.contains(&index);
            let prefix = match (line.kind, keep) {
                (LineKind::Context, _) => ' ',
                (LineKind::Added, true) => '+',
                (LineKind::Removed, true) => '-',
                (LineKind::Added, false) if reverse => ' ',
                (LineKind::Removed, false) if !reverse => ' ',
                (LineKind::Added | LineKind::Removed, false) => continue,
            };
            match prefix {
                '+' => new_count += 1,
                '-' => old_count += 1,
                _ => {
                    old_count += 1;
                    new_count += 1;
                }
            }
            changed |= prefix != ' ';
            if line.no_newline {
                unterminated.push((written.len(), prefix));
            }
            written.push(prefix);
            body.push(prefix);
            body.push_str(&line.text);
            body.push('\n');
            if line.no_newline {
                body.push_str("\\ No newline at end of file\n");
            }
        }
        for (at, prefix) in unterminated {
            // A removed line is followed only by additions, an added line only by removals.
            let allowed_after = match prefix {
                '-' => Some('+'),
                '+' => Some('-'),
                _ => None,
            };
            if written[at + 1..]
                .iter()
                .any(|later| Some(*later) != allowed_after)
            {
                bail!(
                    "the file's last line has no newline at its end: select the line that \
                     changes it together with the lines after it, or use the whole hunk"
                );
            }
        }
        Ok(changed.then_some((body, old_count, new_count)))
    }
}

/// Parses the output of `git diff` for a single file.
pub fn parse_diff(text: &str) -> FileDiff {
    let mut diff = FileDiff::default();
    let (mut old_no, mut new_no) = (0u32, 0u32);
    for raw in text.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        let line = line
            .strip_suffix('\r')
            .filter(|_| diff.hunks.is_empty())
            .unwrap_or(line);
        if let Some(hunk) = parse_hunk_header(line) {
            old_no = hunk.old_start;
            new_no = hunk.new_start;
            diff.hunks.push(hunk);
            continue;
        }
        let Some(hunk) = diff.hunks.last_mut() else {
            if line.starts_with("Binary files ") || line == "GIT binary patch" {
                diff.binary = true;
            }
            diff.header.push_str(line);
            diff.header.push('\n');
            continue;
        };
        let mut chars = line.chars();
        let kind = match chars.next() {
            Some('+') => LineKind::Added,
            Some('-') => LineKind::Removed,
            Some('\\') => {
                if let Some(last) = hunk.lines.last_mut() {
                    last.no_newline = true;
                }
                continue;
            }
            // A context line; git may write an empty context line with no leading space.
            Some(' ') | None => LineKind::Context,
            // Anything else ends the hunks (for example the next file's header).
            Some(_) => break,
        };
        let (old, new) = match kind {
            LineKind::Context => (Some(old_no), Some(new_no)),
            LineKind::Added => (None, Some(new_no)),
            LineKind::Removed => (Some(old_no), None),
        };
        old_no += u32::from(old.is_some());
        new_no += u32::from(new.is_some());
        hunk.lines.push(DiffLine {
            kind,
            text: chars.as_str().to_owned(),
            old_no: old,
            new_no: new,
            no_newline: false,
        });
    }
    diff
}

fn parse_hunk_header(line: &str) -> Option<Hunk> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, section) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let (old_start, old_count) = parse_range(old)?;
    let (new_start, new_count) = parse_range(new)?;
    Some(Hunk {
        old_start,
        old_count,
        new_start,
        new_count,
        section: section.to_owned(),
        lines: Vec::new(),
    })
}

/// `start,count`, where a missing count means one line.
fn parse_range(range: &str) -> Option<(u32, u32)> {
    match range.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((range.parse().ok()?, 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
diff --git a/f.txt b/f.txt
index 111..222 100644
--- a/f.txt
+++ b/f.txt
@@ -1,4 +1,4 @@ fn main()
 one
-two
+TWO
 three
-four
\\ No newline at end of file
+four
";

    #[test]
    fn parses_header_hunks_line_numbers_and_missing_newline() {
        let diff = parse_diff(SAMPLE);
        assert!(diff.header.ends_with("+++ b/f.txt\n"));
        assert!(!diff.binary);
        let hunk = &diff.hunks[0];
        assert_eq!(hunk.title(), "@@ -1,4 +1,4 @@ fn main()");
        let numbers: Vec<_> = hunk.lines.iter().map(|l| (l.old_no, l.new_no)).collect();
        assert_eq!(
            numbers,
            [
                (Some(1), Some(1)),
                (Some(2), None),
                (None, Some(2)),
                (Some(3), Some(3)),
                (Some(4), None),
                (None, Some(4)),
            ]
        );
        assert!(hunk.lines[4].no_newline);
        assert!(!hunk.lines[5].no_newline);
    }

    #[test]
    fn whole_hunk_round_trips() {
        let diff = parse_diff(SAMPLE);
        let all: Vec<usize> = (0..diff.hunks[0].lines.len()).collect();
        assert_eq!(diff.patch(&[(0, all)], false).unwrap().unwrap(), SAMPLE);
    }

    #[test]
    fn skipped_changes_match_the_side_the_patch_is_checked_against() {
        let diff = parse_diff(SAMPLE);
        // Only "-two/+TWO" (lines 1 and 2).
        let forward = diff.patch(&[(0, vec![1, 2])], false).unwrap().unwrap();
        assert!(forward.contains("@@ -1,4 +1,4 @@"));
        assert!(
            forward.contains(" four\n\\ No newline"),
            "skipped removal stays as context"
        );
        assert!(!forward.contains("+four"), "skipped addition is dropped");

        let reverse = diff.patch(&[(0, vec![1, 2])], true).unwrap().unwrap();
        assert!(
            reverse.ends_with(" four\n"),
            "skipped addition stays as context"
        );
        assert!(
            !reverse.contains("No newline"),
            "skipped removal is dropped"
        );
    }

    #[test]
    fn later_hunks_shift_by_what_earlier_hunks_change() {
        let text = "--- a/f\n+++ b/f\n@@ -1,2 +1,3 @@\n a\n+b\n c\n@@ -10,2 +11,1 @@\n x\n-y\n";
        let diff = parse_diff(text);
        // Both hunks whole: positions are the original ones.
        assert_eq!(
            diff.patch(&[(1, vec![1]), (0, vec![1])], false)
                .unwrap()
                .unwrap(),
            text
        );
        // Only the second hunk: nothing before it changes, so both sides start at line 10.
        let second = diff.patch(&[(1, vec![1])], false).unwrap().unwrap();
        assert!(second.contains("@@ -10,2 +10,1 @@"), "{second}");
        // In reverse the new side is the fixed one.
        let second = diff.patch(&[(1, vec![1])], true).unwrap().unwrap();
        assert!(second.contains("@@ -11,2 +11,1 @@"), "{second}");
    }

    #[test]
    fn no_selected_change_gives_no_patch() {
        let diff = parse_diff(SAMPLE);
        assert_eq!(diff.patch(&[(0, vec![0, 3])], false).unwrap(), None);
        assert_eq!(diff.patch(&[], true).unwrap(), None);
    }

    #[test]
    fn a_line_cannot_follow_one_that_has_no_newline() {
        // "two" had no newline; the new file adds one and appends "three".
        let text = "--- a/f\n+++ b/f\n@@ -1,2 +1,3 @@\n one\n-two\n\\ No newline at end of file\n+two\n+three\n";
        let diff = parse_diff(text);
        // Only "+three": "two" would stay unterminated and be joined with it.
        assert!(diff.patch(&[(0, vec![3])], false).is_err());
        assert!(diff.patch(&[(0, vec![1, 2])], true).is_err());
        // The newline change alone, and the whole hunk, are fine.
        assert!(diff.patch(&[(0, vec![1, 2])], false).unwrap().is_some());
        assert_eq!(
            diff.patch(&[(0, vec![1, 2, 3])], false).unwrap().unwrap(),
            text
        );
    }

    #[test]
    fn binary_diff_is_flagged() {
        let diff =
            parse_diff("diff --git a/x.png b/x.png\nBinary files a/x.png and b/x.png differ\n");
        assert!(diff.binary);
        assert!(diff.hunks.is_empty());
    }
}
