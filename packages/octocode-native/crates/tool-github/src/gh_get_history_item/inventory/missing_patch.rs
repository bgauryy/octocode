//! Why a changed file has no provider patch, and the inventory flag that
//! says so.
use crate::gh_get_history_item::util::str_at;
use serde_json::{Value, json};

/// Extensions GitHub never diffs as text.
const BINARY_EXTENSIONS: &[&str] = &[
    "7z", "a", "avi", "bin", "bmp", "bz2", "class", "db", "dll", "dylib", "eot", "exe", "flac",
    "gif", "gz", "ico", "jar", "jpeg", "jpg", "lib", "mov", "mp3", "mp4", "node", "o", "ogg",
    "otf", "pdf", "png", "psd", "pyc", "rlib", "so", "sqlite", "tgz", "tiff", "ttf", "war", "wasm",
    "wav", "webm", "webp", "woff", "woff2", "xz", "zip",
];

/// Git's object ids of the empty blob (SHA-1 and SHA-256 repositories).
const EMPTY_BLOB_IDS: [&str; 2] = [
    "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391",
    "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813",
];

/// Why a changed file has no patch, or `None` when there is nothing to
/// diff: a pure rename, or an empty file (its blob is git's empty blob, so
/// its 0/0 is the whole change). `withheld`: a credential file whose text
/// the path policy keeps out of every response (the source marked it
/// `withheld`; GitHub did send its patch). `tooLarge`: GitHub omits a
/// single oversized diff but still counts its lines. `binary`: a binary
/// extension. `omitted`: GitHub sent neither patch nor line counts — binary
/// or past the PR's total diff budget — so `additions`/`deletions` of 0 are
/// not evidence of an unchanged file; read the file at `headCommitSha`
/// instead.
pub(in crate::gh_get_history_item) fn missing_patch_reason(file: &Value) -> Option<&'static str> {
    if is_withheld(file) {
        return Some(WITHHELD);
    }
    if ["changes", "additions", "deletions"].iter().any(|key| {
        file.get(*key)
            .and_then(Value::as_u64)
            .is_some_and(|n| n > 0)
    }) {
        return Some("tooLarge");
    }
    if str_at(file, "/status") == Some("renamed")
        || str_at(file, "/sha").is_some_and(|sha| EMPTY_BLOB_IDS.contains(&sha))
    {
        return None;
    }
    let name = str_at(file, "/filename").unwrap_or("");
    Some(if is_binary_name(name) {
        "binary"
    } else {
        "omitted"
    })
}

const TRUNCATED: &str = "truncated";
pub(super) const UNVERIFIED: &str = "unverified";

/// Check raw text before filtering or windowing. Unconsumed spans prove
/// a cut inside a hunk. Only independent totals can rule out a cut between
/// hunks. A missing count is never a zero.
pub(in crate::gh_get_history_item) fn patch_gap(file: &Value) -> Option<&'static str> {
    let patch = file.get("patch")?.as_str()?;
    let mut remaining: Option<(usize, usize)> = None;
    let (mut added, mut deleted) = (0u64, 0u64);
    for line in patch.lines() {
        if line.starts_with("@@ ") {
            if remaining.is_some_and(|(old, new)| old > 0 || new > 0) {
                return Some(TRUNCATED);
            }
            let old = super::super::patch::hunks::hunk_side(line, '-');
            let new = super::super::patch::hunks::hunk_side(line, '+');
            let ((_, old), (_, new)) = old.zip(new)?;
            remaining = Some((old, new));
        } else if let Some((old, new)) = remaining.as_mut() {
            match line.as_bytes().first() {
                Some(b'-') => {
                    deleted += 1;
                    *old = old.saturating_sub(1);
                }
                Some(b'+') => {
                    added += 1;
                    *new = new.saturating_sub(1);
                }
                Some(b' ') => {
                    *old = old.saturating_sub(1);
                    *new = new.saturating_sub(1);
                }
                Some(b'\\') => {}
                _ => return None,
            }
        }
    }
    let (old, new) = remaining?;
    let count = |key: &str| file.get(key).and_then(Value::as_u64);
    let (adds, dels, total) = (count("additions"), count("deletions"), count("changes"));
    let pairs = [(adds, added), (dels, deleted), (total, added + deleted)];
    if old > 0
        || new > 0
        || pairs
            .iter()
            .any(|(expected, seen)| expected.is_some_and(|n| n > *seen))
    {
        return Some(TRUNCATED);
    }
    let incomplete_counts = total.is_none() && (adds.is_none() || dels.is_none());
    let inconsistent = pairs
        .iter()
        .any(|(expected, seen)| expected.is_some_and(|n| n < *seen));
    ((incomplete_counts || inconsistent) && str_at(file, "/sha").is_some()).then_some(UNVERIFIED)
}

/// Whether a changed file entry carries non-empty unified diff text.
pub(in crate::gh_get_history_item) fn has_patch_text(file: &Value) -> bool {
    file.get("patch")
        .and_then(Value::as_str)
        .is_some_and(|patch| !patch.is_empty())
}

/// Whether a changed file GitHub sent without a patch has source a read
/// reaches: a REST entry (it carries a blob `sha`) whose patch was too large
/// or omitted. A binary file has no text to read, a withheld file's text is
/// kept out by the path policy, and a GraphQL node says nothing about its
/// patch.
pub(in crate::gh_get_history_item) fn source_readable_without_patch(file: &Value) -> bool {
    if is_withheld(file) || file.get("sha").and_then(Value::as_str).is_none() {
        return false;
    }
    patch_gap(file).is_some()
        || (!has_patch_text(file)
            && matches!(missing_patch_reason(file), Some("tooLarge" | "omitted")))
}

/// The reason a credential file's patch is absent: the path policy, not
/// GitHub, kept it out, so the row is whole as served (no limit, nothing
/// partial).
pub(in crate::gh_get_history_item) const WITHHELD: &str = "withheld";

/// Whether the source withheld a changed file's patch as a credential
/// file's text.
fn is_withheld(file: &Value) -> bool {
    file.get("withheld").and_then(Value::as_bool) == Some(true)
}

/// Whether a changed file's name has a binary extension (its basename's,
/// never a dotted directory's).
pub(super) fn is_binary_name(path: &str) -> bool {
    BINARY_EXTENSIONS.contains(&octocode_engine::text::extension_of(path, true, "").as_str())
}

/// Inventory rows flag files shown without a patch. REST entries (which
/// carry a blob `sha`) say why; GraphQL file nodes never include a patch,
/// so only their binary files are flagged (by name: a binary change has no
/// line counts either). A withheld credential file says so wherever it was
/// read.
pub(super) fn inventory_patch_flag(row: &mut Value, file: &Value) {
    if has_patch_text(file) {
        return;
    }
    let reason = missing_patch_reason(file)
        .filter(|reason| file.get("sha").is_some() || matches!(*reason, "binary" | WITHHELD));
    if let Some(reason) = reason {
        row["patchUnavailable"] = json!(reason);
    }
}

#[cfg(test)]
mod incomplete_tests {
    use super::*;

    #[test]
    fn provider_totals_distinguish_missing_from_unverifiable_changes() {
        let mut file = json!({"sha":"blob","patch":"@@ -1 +1 @@\n-old\n+new\n"});
        assert_eq!(patch_gap(&file), Some(UNVERIFIED));
        file["additions"] = json!(1);
        assert_eq!(patch_gap(&file), Some(UNVERIFIED));
        file["changes"] = json!(2);
        assert_eq!(patch_gap(&file), None);
        file["deletions"] = json!(0);
        assert_eq!(patch_gap(&file), Some(UNVERIFIED));
        file["changes"] = json!(3);
        assert_eq!(patch_gap(&file), Some(TRUNCATED));
        assert_eq!(
            missing_patch_reason(&json!({"changes":3})),
            Some("tooLarge")
        );
    }

    #[test]
    fn provider_cut_between_complete_hunks_still_loses_changes() {
        let first = "@@ -1 +1 @@\n-old\n+new\n";
        let mut file = json!({"additions": 2, "deletions": 1, "patch": first});
        assert_eq!(patch_gap(&file), Some(TRUNCATED));
        file["patch"] = json!(format!("{first}@@ -5,0 +6 @@\n+last\n"));
        assert_eq!(patch_gap(&file), None);
        // A replacement does not add a second line. Context never counts as a change.
        file["patch"] = json!("@@ -1,2 +1,2 @@\n same\n-old\n+new\n");
        assert_eq!(patch_gap(&file), Some(TRUNCATED));
        file["additions"] = json!(1);
        assert_eq!(patch_gap(&file), None);
    }

    #[test]
    fn incomplete_hunks_distinguish_complete_and_unknown_diffs() {
        for patch in [
            "@@ -1 +1 @@\n-old\n+new\n\\ No newline at end of file\n",
            "@@ -0,0 +1,2 @@\n+one\n+two\n",
            "@@ -4,2 +4,2 @@\n context\n-old\n+new\n",
            "not a unified diff",
        ] {
            assert_eq!(patch_gap(&json!({"patch":patch})), None, "{patch}");
        }
        for patch in ["@@ -1,2 +1,2 @@\n-old\n+new\n", "@@ -1 +1 @@\n-old\n"] {
            assert_eq!(
                patch_gap(&json!({"patch":patch})),
                Some(TRUNCATED),
                "{patch}"
            );
        }
    }
}
