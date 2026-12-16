use super::*;

#[test]
fn keywords_never_carry_operators_or_qualifiers_out_of_their_term() {
    assert_eq!(quote_search_keyword("fix login"), "\"fix login\"");
    assert_eq!(quote_search_keyword("already"), "already");
    assert_eq!(quote_search_keyword("\"exact phrase\""), "\"exact phrase\"");
    assert_eq!(quote_search_keyword("\"hello\" NOT"), r#""\"hello\" NOT""#);
    assert_eq!(
        quote_search_keyword("x\" OR is:public"),
        r#""x\" OR is:public""#
    );
    // JSON text keeps its quotes: GitHub matches `"name": "ws"` only so.
    assert_eq!(
        quote_search_keyword("\"name\": \"ws\""),
        r#""\"name\": \"ws\"""#
    );
    assert_eq!(quote_search_keyword("repo:other/x"), "\"repo:other/x\"");
    assert_eq!(quote_search_keyword("-excluded"), "\"-excluded\"");
    assert_eq!(quote_search_keyword("NOT"), "\"NOT\"");
    assert_eq!(quote_search_keyword("trail\\"), r#""trail\\""#);
    assert_eq!(quote_search_keyword("\"\""), "");
}

#[test]
fn qualifier_values_stay_one_term() {
    assert_eq!(qualifier_value("rust"), "rust");
    assert_eq!(qualifier_value("Common Lisp"), "\"Common Lisp\"");
    assert_eq!(qualifier_value("\"a b\""), "\"a b\"");
    assert_eq!(qualifier_value("\"a\" OR b"), r#""\"a\" OR b""#);
    assert_eq!(qualifier_value("x)"), "\"x)\"");
}

#[test]
fn person_names_reject_syntax() {
    for bad in ["octocat OR is:public", "a:b", "a\"b", "", "-x", "a b"] {
        assert!(validate_person_name("author", bad).is_err(), "{bad}");
    }
    for good in [
        "octocat",
        "under_score",
        "dependabot[bot]",
        "app/dependabot",
        "dev+x@example.com",
    ] {
        assert!(validate_person_name("author", good).is_ok(), "{good}");
    }
}

#[test]
fn unquoted_search_keyword_strips_outer_closed_phrase_quotes_and_whitespace() {
    assert_eq!(
        unquoted_search_keyword("  \"exact phrase\"  "),
        "exact phrase"
    );
    assert_eq!(unquoted_search_keyword("  plain  "), "plain");
    assert_eq!(
        unquoted_search_keyword("\"name\": \"ws\""),
        "\"name\": \"ws\""
    );
    assert_eq!(unquoted_search_keyword("\"\""), "\"\"");
}

/// ANDed terms in any order are one search: one spelling, so one request.
/// A query whose meaning hangs on order (an operator, a group) or that
/// does not parse into whole terms is sent as written.
#[test]
fn anded_terms_are_sent_in_one_order() {
    let terms = [
        "alpha",
        "\"beta \\\"gamma\\\" delta\"",
        "path:\"a b\"",
        "-skip",
        "repo:o/r",
    ];
    let spellings = [
        [0, 1, 2, 3, 4],
        [4, 3, 2, 1, 0],
        [2, 0, 4, 1, 3],
        [1, 4, 0, 3, 2],
    ]
    .map(|order| order.map(|at| terms[at]).join(" "));
    let canonical = canonical_terms(&spellings[0]);
    for spelling in &spellings {
        assert_eq!(canonical_terms(spelling), canonical, "{spelling}");
        assert_eq!(canonical_terms(&format!("  {spelling}  ")), canonical);
    }
    let second = respelled_terms(&spellings[0]).expect("a second spelling");
    assert_ne!(second, canonical);
    assert_eq!(canonical_terms(&second), canonical, "the same search");
    for term in terms {
        for spelled in [&canonical, &second] {
            assert!(spelled.contains(term), "{term} stays whole in {spelled}");
        }
    }
    for as_written in ["b OR a", "b NOT", "b and a", "(b a) c", "b \"open a"] {
        assert_eq!(canonical_terms(as_written), as_written);
        assert_eq!(respelled_terms(as_written), None);
    }
    // An exclusion keeps its term in either order.
    let excluding = r#"b NOT "a c" repo:o/r"#;
    assert_eq!(canonical_terms(excluding), excluding);
    assert_eq!(
        respelled_terms(excluding).as_deref(),
        Some(r#"repo:o/r NOT "a c" b"#)
    );
    assert_eq!(respelled_terms("alone"), None);
}
