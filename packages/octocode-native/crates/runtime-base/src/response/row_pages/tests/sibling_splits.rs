//! A pull request whose sections split beside each other: an item too large
//! for its page, planned beside a section the row lists before it, and a
//! large section the row lists after the split one, each join back to the
//! row exactly once at every page size, whatever element the walk's parts
//! continue.
use super::nested_continuation::{Join, continued_elements, declared_collections, merge};
use super::part_metadata::parts;
use super::required_text::walk_and_join;
use crate::id::ToolId;
use serde_json::{Value, json};

/// Join `parts` as a client does (`rowPart.continues`, `rowPart.text` and
/// the declared collections of `data`, the unsplit row). A part's marker
/// names elements the parts before it delivered: each is the last element
/// of its array so far.
fn joined(data: &Value, parts: &[Value]) -> Value {
    let collections = declared_collections(ToolId::GhGetHistoryItem, data);
    let mut joined: Option<Value> = None;
    for part in parts {
        let continued = continued_elements(&part["rowPart"]["continues"]);
        for (array, index) in &continued {
            let pointer = array.strip_prefix("/data").expect("a data pointer");
            let delivered = joined
                .as_ref()
                .and_then(|joined| joined.pointer(pointer))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            assert_eq!(
                delivered,
                index + 1,
                "{array}/{index}: a part continues an element an earlier part delivered: {}",
                part["rowPart"]
            );
        }
        match joined.as_mut() {
            None => joined = Some(part["data"].clone()),
            Some(joined) => merge(
                joined,
                part["data"].clone(),
                "/data",
                &Join {
                    continued: &continued,
                    text: part["rowPart"]["text"].as_str(),
                    collections: &collections,
                },
            ),
        }
    }
    joined.expect("a row has a part")
}

/// The ids of `section`'s items over every part, in part order.
fn ids(parts: &[Value], section: &str, key: &str) -> Vec<String> {
    parts
        .iter()
        .filter_map(|part| part["data"]["pullRequests"][0][section].as_array())
        .flatten()
        .filter_map(|item| item[key].as_str().map(str::to_owned))
        .collect()
}

fn comment(id: usize, body: String) -> Value {
    json!({"id": id.to_string(), "author": "reviewer", "body": body, "createdAt": "2026-07-01T00:00:00Z",
        "path": "packages/runtime-core/src/hydration.ts", "line": 40 + id})
}

/// Each budget's parts join back to `data`, and every item of `section`
/// starts on exactly one part (an id shown again belongs to a later part
/// that continues it).
fn assert_walks(data: &Value, section: &str, key: &str, budgets: impl Iterator<Item = usize>) {
    let expected = data["pullRequests"][0][section]
        .as_array()
        .expect("section")
        .iter()
        .map(|item| item[key].as_str().expect("id").to_owned())
        .collect::<Vec<_>>();
    let mut split = false;
    for budget in budgets {
        let parts = parts(ToolId::GhGetHistoryItem, data, budget);
        split |= parts.len() > 2;
        assert_eq!(joined(data, &parts), *data, "budget {budget}");
        let mut shown = ids(&parts, section, key);
        shown.dedup();
        assert_eq!(shown, expected, "budget {budget}: each item once, in order");
    }
    assert!(split, "some budget splits the row into several parts");
}

/// A review comment longer than the page, first, between short ones or
/// last, beside a changed-file list the row lists before the comments: the
/// comment's own parts start it and continue it, and the files ride their
/// first part.
#[test]
fn an_oversized_item_beside_an_earlier_section_starts_on_its_own_part() {
    let body = |id: usize, chars: usize| {
        format!("comment {id} 🧩 `code` \"quoted\"\n").repeat(chars / 32 + 1)
    };
    let sizes = [900, 300, 700, 200];
    for at in 0..=sizes.len() {
        let mut lengths = sizes.to_vec();
        lengths.insert(at, 6_000);
        let comments = lengths
            .iter()
            .enumerate()
            .map(|(id, chars)| comment(id + 1, body(id + 1, *chars)))
            .collect::<Vec<_>>();
        let data = json!({"pullRequests": [{
            "number": 15035, "state": "merged", "headCommitSha": "2c2b92d5f2018959d9c54050119132b21e72d392",
            "body": "Fixes hydration of async components.\n".repeat(12),
            "files": ["M +137 -0 packages/runtime-core/__tests__/hydration.spec.ts",
                {"packages/runtime-core/src/": ["M +24 -21 hydration.ts", "M +4 -0 renderer.ts"]},
                {"packages/runtime-vapor/src/": ["M +3 -2 component.ts", "M +9 -1 teleport.ts"]}],
            "comments": [],
            "reviewComments": comments,
            "reviews": []
        }]});
        assert_walks(&data, "reviewComments", "id", (1_500..=8_000).step_by(250));
    }
}

/// A section the row lists after the split one, too large to ride a part
/// beside it and too short to split itself (one commit with a long message),
/// arrives on the parts after the split's, inside its pull request.
#[test]
fn a_large_trailing_section_keeps_the_element_it_lies_in() {
    let data = json!({"pullRequests": [{
        "number": 16471, "state": "merged", "headCommitSha": "9d421b9f57affb6fe526c5609397054273faf50e",
        "reviews": (0..12).map(|at| json!({"id": (2_013_197_887 + at).to_string(), "author": "reviewer",
            "state": "COMMENTED", "submittedAt": "2024-04-21T00:40:27Z"})).collect::<Vec<_>>(),
        "commits": [{"commitSha": "5e429bed79271694625ce2717982b5a5b4e3a1f2", "author": "dev",
            "message": "fix(hydration): keep teleport targets\n".repeat(40)}]
    }]});
    let commits = |parts: &[Value]| ids(parts, "commits", "commitSha");
    for budget in (1_200..=4_000).step_by(200) {
        let parts = parts(ToolId::GhGetHistoryItem, &data, budget);
        assert_eq!(joined(&data, &parts), data, "budget {budget}");
        let mut shown = commits(&parts);
        shown.dedup();
        assert_eq!(shown.len(), 1, "budget {budget}: the commit arrives");
    }
}

/// An advisory whose `references` split opens under a crowded head, so
/// planning `references[0]` beside `contexts[0]` splits the sibling `credits`
/// collection first: the second part of `credits` continues the enclosing
/// advisory (`advisories[index]`), never `references[0]`, and subsequent
/// `references` items packed into its tail append cleanly without colliding
/// with `references[0]`.
#[test]
fn a_sibling_collection_split_under_a_crowded_head_keeps_the_enclosing_marker() {
    let make_advisory = |id: usize, credits_len: usize, refs_len: usize| {
        let credits: Vec<Value> = (0..credits_len)
            .map(|n| json!({"login": format!("researcher-{id}-{n}"), "type": "FINDER"}))
            .collect();
        let references: Vec<Value> = (0..refs_len)
            .map(|n| {
                json!({
                    "type": if n == 0 { "ADVISORY" } else { "WEB" },
                    "url": format!("https://example.test/advisories/GHSA-0000-0000-{id:04}/ref/{n}")
                })
            })
            .collect();
        json!({
            "id": format!("GHSA-0000-0000-{id:04}"),
            "cves": [format!("CVE-2026-{id:04}")],
            "database": "OSV",
            "severity": "high",
            "summary": format!("Prototype pollution in helper {id}"),
            "details": "Affected versions allow property injection via path helpers. ".repeat(6),
            "publishedAt": "2022-01-06T20:30:46Z",
            "modifiedAt": "2025-09-29T21:12:31Z",
            "affected": [{
                "packageName": "lodash",
                "ecosystem": "npm",
                "ranges": [{"type": "SEMVER", "events": [{"introduced": "0"}, {"fixed": "4.17.21"}]}]
            }],
            "credits": credits,
            "references": references,
        })
    };
    let mut advisories: Vec<Value> = (0..7).map(|id| make_advisory(id, 1, 8)).collect();
    advisories.push(make_advisory(7, 6, 30));
    let data = json!({
        "answer": "lodash@4.17.20 is affected: 8 known advisories.",
        "affected": true,
        "upgradeTo": "4.17.21",
        "sources": [{"source": "osv", "status": "found"}, {"source": "github", "status": "found"}],
        "advisories": advisories,
    });
    for budget in (1_200..=2_600).step_by(100) {
        let (_parts, rebuilt) = walk_and_join(ToolId::SecurityCheck, &data, budget);
        assert_eq!(rebuilt, data, "budget {budget}");
    }
}
