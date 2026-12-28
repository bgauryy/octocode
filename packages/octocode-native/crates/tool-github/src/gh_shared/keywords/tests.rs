use super::*;

const TOOL: ToolId = ToolId::GhSearchRepo;

/// The terms a search reads out of `keywords`: all, one group's
/// alternatives, none.
#[track_caller]
fn reads(keywords: &[&str], all: &[&str], any: &[&str], none: &[&str]) {
    let owned = |words: &[&str]| -> Vec<String> { words.iter().map(|w| (*w).to_owned()).collect() };
    let group: Vec<Vec<String>> = any.iter().map(|term| vec![(*term).to_owned()]).collect();
    assert_eq!(
        parse(keywords, Dash::Excludes),
        Ok(Keywords {
            all: owned(all),
            any: if any.is_empty() {
                Vec::new()
            } else {
                vec![group]
            },
            none: owned(none),
        }),
        "{keywords:?}"
    );
}

/// Entries are ANDed phrases; an operator is a whole word in capitals
/// outside quotes, inside an entry or an entry of its own.
#[test]
fn keywords_read_as_terms_alternatives_and_exclusions() {
    reads(&["http client", "rust"], &["http client", "rust"], &[], &[]);
    reads(&["http AND client"], &["http", "client"], &[], &[]);
    reads(&["http OR grpc"], &[], &["http", "grpc"], &[]);
    reads(&["http", "OR", "grpc"], &[], &["http", "grpc"], &[]);
    reads(&["http OR", "grpc"], &[], &["http", "grpc"], &[]);
    reads(
        &[r#""http client" OR grpc client OR quic"#],
        &[],
        &[r#""http client""#, "grpc client", "quic"],
        &[],
    );
    reads(&["http", "NOT client"], &["http"], &[], &["client"]);
    reads(
        &["http NOT client NOT web server"],
        &["http"],
        &[],
        &["client", "web server"],
    );
    reads(&["http OR grpc", "NOT c"], &[], &["http", "grpc"], &["c"]);
    reads(
        &["http", "-client", r#"-"a b""#],
        &["http"],
        &[],
        &["client", r#""a b""#],
    );
    // Literal text: lower case, quotes, an inner or a doubled dash, an
    // unpaired quote.
    reads(&["this or that"], &["this or that"], &[], &[]);
    reads(&[r#""this OR that""#], &[r#""this OR that""#], &[], &[]);
    reads(
        &["claude -p", "--release", "-"],
        &["claude -p", "--release", "-"],
        &[],
        &[],
    );
    reads(&[r#"5" OR 7"#], &[], &[r#"5""#, "7"], &[]);
}

/// An operator without the term it needs, and a term of quotes alone, ask
/// nothing GitHub could answer.
#[test]
fn an_operator_without_its_term_is_refused() {
    for keywords in [
        &["OR"][..],
        &["http OR"],
        &["OR http"],
        &["http", "NOT"],
        &["http OR OR grpc"],
        &["http AND OR grpc"],
        &["NOT NOT http"],
        &["NOT http OR grpc"],
        &["http OR NOT grpc"],
        &[r#""""#],
    ] {
        parse(keywords, Dash::Excludes).expect_err("refused");
    }
}

/// In code a lone `-word` is text: a flag, not an exclusion.
#[test]
fn a_dash_is_text_where_the_tool_searches_code() {
    let read = parse(&["gcc", "-Wall", "NOT clang"], Dash::Text).expect("reads");
    assert_eq!(read.all, ["gcc", "-Wall"]);
    assert_eq!(read.none, ["clang"]);
}

/// Each search form asks exactly what the keywords do, or says it cannot.
#[test]
fn each_form_asks_what_the_keywords_do() {
    let read = |keywords: &[&str]| parse(keywords, Dash::Excludes).expect("reads");
    for (keywords, classic, advanced) in [
        (&["a", "b c"][..], Some(r#"a "b c""#), r#"a "b c""#),
        (&["a", "-b"], Some("a NOT b"), "a NOT b"),
        (&["NOT b"], Some("NOT b"), "NOT b"),
        (
            &["a OR b c", "NOT d"],
            Some(r#"a OR "b c" NOT d"#),
            r#"(a OR "b c") NOT d"#,
        ),
        (&["a", "b OR c"], None, "a (b OR c)"),
        (&["a OR b", "c OR d"], None, "(a OR b) (c OR d)"),
        (&["a AND b OR c"], None, "((a AND b) OR c)"),
    ] {
        let read = read(keywords);
        assert_eq!(read.classic().as_deref(), classic, "{keywords:?}");
        assert_eq!(read.advanced(None), advanced, "{keywords:?}");
    }
    assert_eq!(
        read(&["a", "b OR c AND d"]).advanced(Some("in:title")),
        "a (in:title b OR (in:title c AND d))"
    );
}

/// A combination no single search answers splits into the searches that do,
/// one per combination, while one call holds them.
#[test]
fn alternatives_beside_another_term_split_into_their_searches() {
    let split = |keywords: &[&str]| parse(keywords, Dash::Excludes).expect("reads").split(TOOL);
    assert_eq!(
        split(&["client", "http OR grpc", "NOT web"]).searches,
        [["client", "http", "NOT web"], ["client", "grpc", "NOT web"]]
    );
    assert_eq!(
        split(&["http AND client OR grpc"]).searches,
        [vec!["http", "client"], vec!["grpc"]]
    );
    assert_eq!(split(&["a OR b", "c OR d"]).searches.len(), 4);
    let most = rows_per_call(TOOL);
    let many = (0..=most)
        .map(|n| format!("w{n}"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let refusal = split(&["client", &many]);
    assert!(refusal.searches.is_empty(), "{refusal:?}");
    assert!(refusal.message.contains(&most.to_string()), "{refusal:?}");
    // Every search of a refusal is one the classic form asks.
    for search in split(&["client", "http OR grpc", "NOT web"]).searches {
        let read = parse(&search, Dash::Excludes).expect("reads");
        assert!(read.classic().is_some(), "{search:?}");
    }
}
