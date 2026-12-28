use super::holds_regex_syntax;

#[test]
fn a_bare_quantifier_or_dot_after_text_stays_text() {
    for prose in [
        "export *",
        "a+b",
        "what?",
        "console.log",
        "export * from",
        "x ?",
    ] {
        assert!(!holds_regex_syntax(prose), "{prose}");
    }
}

#[test]
fn clear_regex_syntax_widens() {
    for regex in [
        r"^\+",
        r"\d+",
        r"\bfoo\b",
        "^import",
        "foo$",
        "[a-z]+",
        "a|b",
        "(ab)+",
        "import.*from",
        r"a\.b",
        ".+",
    ] {
        assert!(holds_regex_syntax(regex), "{regex}");
    }
}
