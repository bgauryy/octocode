//! A search row's `body` is the body ghGetHistoryItem shows: hidden HTML
//! comments left out, comments in code kept, secrets redacted from the raw
//! text first.
use super::*;
use crate::gh_shared::shown_body as shown;
use octocode_runtime_base::security::scan::ContentScan;

/// Redacts the literal `SECRET`, a value the scanner knows.
struct Secret;

impl ContentScan for Secret {
    fn sanitize(
        &self,
        text: &str,
        _: &std::path::Path,
    ) -> Result<(String, Vec<String>), (octocode_contract_types::ErrorCode, String)> {
        Ok((text.replace("SECRET", "[REDACTED]"), Vec::new()))
    }
}

fn bodies(operation: &str, collection: &str, raw: &[&str]) -> Value {
    let mut items: Vec<Value> = raw
        .iter()
        .zip(1..)
        .map(|(body, number)| json!({"number": number, "title": "t", "body": body}))
        .collect();
    rows::sanitize_items(&mut items, &Secret).unwrap();
    rows::show_bodies(&mut items);
    let value = shaped_page(
        json!({"operation": operation, "owner": "o", "repo": "r", "fields": ["body"]}),
        items,
    );
    assert!(value[collection].is_array(), "{value}");
    value
}

#[test]
fn a_search_body_equals_the_body_a_read_shows() {
    let fenced = "```html\n<!-- kept -->\n```";
    let raw = [
        "before <!-- hidden --> after",
        fenced,
        "text\n\n<!-- prompt -->\n\nmore",
    ];
    for (operation, collection) in [("issue", "issues"), ("pullRequest", "pullRequests")] {
        let value = bodies(operation, collection, &raw);
        for (index, raw) in raw.iter().enumerate() {
            assert_eq!(
                value[collection][index]["body"],
                shown::render(raw).0.as_ref(),
                "{value}"
            );
        }
        assert!(
            value[collection][1]["body"]
                .as_str()
                .unwrap()
                .contains("<!-- kept -->")
        );
        assert!(!value.to_string().contains("<!-- hidden"), "{value}");
        assert!(
            value["notices"].to_string().contains(shown::OMITTED_NOTICE),
            "{value}"
        );
    }
}

/// A `<details>` block that repeats the body is folded as a read folds it,
/// whether or not a comment was hidden, and folding alone gives no notice.
#[test]
fn a_repeated_details_block_is_folded_as_a_read_folds_it() {
    let said = "The cache key ignores the locale, so two locales share one entry.";
    let raw = format!(
        "{said}\n\n<details>\n<summary>Prompt for AI agents</summary>\n\n```\n{said}\n```\n\n</details>\n"
    );
    let shown = shown::render(&raw).0;
    assert_ne!(shown, raw, "the fixture folds");
    let value = bodies("issue", "issues", &[&raw]);
    assert_eq!(value["issues"][0]["body"], shown.as_ref(), "{value}");
    assert!(
        !value.to_string().contains(shown::OMITTED_NOTICE),
        "{value}"
    );
}

#[test]
fn a_body_that_is_only_a_comment_is_an_empty_body() {
    let value = bodies("issue", "issues", &["<!-- template prompt -->\n"]);
    assert!(value["issues"][0].get("body").is_none(), "{value}");
}

#[test]
fn no_notice_without_a_hidden_comment() {
    let value = bodies("issue", "issues", &["plain", "```\n<!-- code -->\n```"]);
    assert!(
        !value.to_string().contains(shown::OMITTED_NOTICE),
        "{value}"
    );
}

#[test]
fn a_secret_beside_or_inside_a_comment_is_never_shown() {
    let value = bodies(
        "pullRequest",
        "pullRequests",
        &["SECRET <!-- c --> tail", "head <!-- SECRET --> tail"],
    );
    assert!(!value.to_string().contains("SECRET"), "{value}");
}

/// A comment that splits a credential joins it when cut. Redaction read the
/// raw text, where it was not whole; the output gate that seals every reply
/// reads the shown text, as it does for a ghGetHistoryItem body.
#[test]
fn a_secret_split_by_a_comment_is_caught_by_the_output_gate() {
    let token = format!("ghp_{}", "Zq7".repeat(12));
    let (head, tail) = token.split_at(10);
    let raw = format!("token {head}<!-- c -->{tail} end");
    let security = octocode_runtime_base::security::ContentSecurity::new();
    let mut items = vec![json!({"number": 1, "title": "t", "body": raw})];
    rows::sanitize_items(&mut items, &security).unwrap();
    rows::show_bodies(&mut items);
    assert!(items[0]["body"].as_str().unwrap().contains(&token));
    let value = shaped_page(
        json!({"operation": "issue", "owner": "o", "repo": "r", "fields": ["body"]}),
        items,
    );
    let sealed = security
        .seal_output(value, false, || Ok::<_, std::convert::Infallible>(()))
        .unwrap_or_else(|never| match never {});
    assert!(!sealed.to_string().contains(&token), "{sealed}");
    assert!(!sealed.to_string().contains(head), "{sealed}");
}
