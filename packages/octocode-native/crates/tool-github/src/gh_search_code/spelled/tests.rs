use super::*;

fn of(row: serde_json::Value) -> Option<Spelled> {
    let mut query = json!({"owner": "o", "repo": "r"});
    for (field, value) in row.as_object().expect("row") {
        query[field] = value.clone();
    }
    read(&serde_json::from_value(query).expect("query"))
}

#[track_caller]
fn reads(keywords: &[&str], all: &[&str], any: &[&str], alone: bool) {
    let spelled = of(json!({ "keywords": keywords })).expect("read");
    let row = serde_json::to_value(&spelled.query).expect("row");
    let listed = |field: &str| row.get(field).cloned().unwrap_or_else(|| json!([]));
    assert_eq!(listed("keywords"), json!(all), "{keywords:?}");
    assert_eq!(listed("matchString"), json!(any), "{keywords:?}");
    assert_eq!(spelled.alone, alone, "{keywords:?}");
}

/// Alternatives are `matchString` entries and ANDed terms keywords, whether
/// the operator stands inside a keyword or as one.
#[test]
fn operators_become_the_fields_that_combine_terms() {
    reads(&["a OR b c"], &[], &["a", "b c"], false);
    reads(&[r#""b c" OR a"#, "d"], &["d"], &["b c", "a"], false);
    reads(&["a", "OR", "b"], &[], &["a", "b"], true);
    reads(&["a AND b"], &["a", "b"], &[], false);
}

/// Text without operators, and what the fields cannot hold, stay as written.
#[test]
fn other_keywords_stay_text() {
    for row in [
        json!({"keywords": ["a or b", "ORDER", r#""a OR b""#]}),
        json!({"keywords": ["IS NOT NULL"]}),
        json!({"keywords": ["a", "NOT", "b"]}),
        json!({"keywords": ["a OR b"], "matchString": ["c"]}),
        json!({"keywords": ["a OR b", "c OR d"]}),
        json!({"keywords": ["a AND b OR c"]}),
        json!({"keywords": ["a OR"]}),
    ] {
        assert!(of(row.clone()).is_none(), "{row}");
    }
}

/// An excluded term follows a `NOT` of its own. `NOT x` is read so at once;
/// in capitals (SQL's `NOT NULL`) or inside a keyword it may be text, which is
/// searched first. The row the reading makes is read no further.
#[test]
fn an_exclusion_is_a_not_before_its_term() {
    reads(&["a", "NOT b"], &["a", "NOT", "b"], &[], true);
    reads(&["a", r#"NOT "b c""#], &["a", "NOT", "b c"], &[], true);
    reads(&["a", r#"NOT "NULL""#], &["a", "NOT", "NULL"], &[], true);
    reads(&["a", "NOT NULL"], &["a", "NOT", "NULL"], &[], false);
    reads(&["a NOT b"], &["a", "NOT", "b"], &[], false);
    reads(&["a OR b", "NOT c"], &["NOT", "c"], &["a", "b"], false);
    let spelled = of(json!({"keywords": ["a", "NOT b"]})).expect("read");
    assert!(
        spelled
            .warning
            .contains(r#"leaving out files that hold ["b"]"#),
        "{}",
        spelled.warning
    );
    assert!(read(&spelled.query).is_none());
}

/// A term is excluded in one keyword that is read so at once.
#[test]
fn an_excluding_keyword_is_read_at_once() {
    for term in ["osc8", "use client", "NULL"] {
        let spelled = of(json!({"keywords": ["a", excluding(term)]})).expect("read");
        assert!(spelled.alone, "{term}");
        assert_eq!(
            crate::gh_search_code::query::terms(&spelled.query).1,
            [term]
        );
    }
}
