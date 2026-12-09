//! Input guards, secret screening, and live confined `path[:line]` citation verification.

use std::path::Path;

use anyhow::{Result, ensure};

use crate::paths::read_confined;

pub(super) fn validate_chunk_id(id: &str) -> Result<String> {
    let trimmed = id.trim();
    ensure!(
        !trimmed.is_empty()
            && trimmed.len() <= 80
            && trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')),
        "Memory `id` must be 1..=80 ASCII slug characters (`a-z`, `0-9`, `-`, `_`, `.`)"
    );
    Ok(trimmed.to_ascii_lowercase())
}

pub(crate) fn looks_like_secret(text: &str, bound_secret: Option<&str>) -> bool {
    if bound_secret
        .filter(|k| !k.is_empty())
        .is_some_and(|k| text.contains(k))
    {
        return true;
    }
    [
        "-----BEGIN ",
        "sk-ant-",
        "sk-proj-",
        "ghp_",
        "github_pat_",
        "AKIA",
        "xoxb-",
    ]
    .iter()
    .any(|marker| text.contains(marker))
}

pub(super) fn parse_citation(cite: &str) -> (&str, Option<usize>) {
    let Some((path, rest)) = cite.rsplit_once(':') else {
        return (cite, None);
    };
    let line_part = rest
        .strip_prefix('L')
        .unwrap_or(rest)
        .split(['-', '–'])
        .next()
        .unwrap_or_default();
    if let Ok(line) = line_part.parse::<usize>()
        && line >= 1
    {
        return (path, Some(line));
    }
    (cite, None)
}

pub(super) fn verify_citations(
    workspace: &Path,
    citations: &[String],
) -> (&'static str, Vec<String>) {
    if citations.is_empty() {
        return ("uncited", Vec::new());
    }
    let mut broken = Vec::new();
    for cite in citations {
        let (rel, line) = parse_citation(cite);
        let valid = read_confined(workspace, Path::new(rel)).is_ok_and(|bytes| {
            line.is_none_or(|n| {
                let count = bytes.split(|&b| b == b'\n').count().max(1);
                n <= count
            })
        });
        if !valid {
            broken.push(cite.clone());
        }
    }
    if broken.is_empty() {
        ("verified", broken)
    } else {
        ("stale", broken)
    }
}
