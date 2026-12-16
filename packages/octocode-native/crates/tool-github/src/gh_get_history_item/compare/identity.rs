//! A comparison's two ends as full SHAs, in the form the caller wrote.
use serde_json::Value;

/// The two ends GitHub's permalink names (`owner:abbrev`), as written.
fn permalink_pair(raw: &Value) -> Option<(&str, &str)> {
    raw.get("permalink_url")
        .and_then(Value::as_str)?
        .rsplit('/')
        .next()
        .and_then(|tail| tail.split_once("..."))
}

/// Whether the comparison `raw` ended at `commit` (a full SHA): its
/// permalink names the head by an abbreviation of that commit. A missing or
/// malformed permalink proves nothing.
pub(super) fn ends_at(raw: &Value, commit: &str) -> bool {
    permalink_pair(raw)
        .map(|(_, head)| head.rsplit(':').next().unwrap_or(head))
        .is_some_and(|abbrev| {
            !abbrev.is_empty()
                && abbrev.bytes().all(|byte| byte.is_ascii_hexdigit())
                && commit
                    .get(..abbrev.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(abbrev))
        })
}

pub(super) fn compare_identity(
    raw: &Value,
    requested_base: &str,
    requested_head: &str,
) -> (String, String) {
    let pair = permalink_pair(raw);
    // The permalink spells both sides `owner:abbrev`; the echo keeps the
    // requested form (an `owner:` prefix only when the caller wrote one) and
    // expands an abbreviation to the full SHA it uniquely names.
    let expand = |requested: &str, parsed: Option<&str>| {
        let candidate = parsed.unwrap_or(requested);
        let abbrev = candidate.rsplit(':').next().unwrap_or(candidate);
        let prefix = requested
            .rsplit_once(':')
            .map_or(String::new(), |(owner, _)| format!("{owner}:"));
        if abbrev.len() == 40 {
            return format!("{prefix}{abbrev}");
        }
        let mut known = Vec::new();
        if let Some(sha) = raw.pointer("/base_commit/sha").and_then(Value::as_str) {
            known.push(sha);
        }
        if let Some(sha) = raw
            .pointer("/merge_base_commit/sha")
            .and_then(Value::as_str)
        {
            known.push(sha);
        }
        for commit in raw
            .get("commits")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(sha) = commit.get("sha").and_then(Value::as_str) {
                known.push(sha);
            }
        }
        // base_commit and merge_base_commit are often the same commit.
        known.sort_unstable();
        known.dedup();
        let matches: Vec<_> = known
            .into_iter()
            .filter(|sha| {
                sha.to_ascii_lowercase()
                    .starts_with(&abbrev.to_ascii_lowercase())
            })
            .collect();
        if matches.len() == 1 {
            format!("{prefix}{}", matches[0])
        } else {
            requested.to_owned()
        }
    };
    (
        expand(requested_base, pair.map(|(base, _)| base)),
        expand(requested_head, pair.map(|(_, head)| head)),
    )
}
