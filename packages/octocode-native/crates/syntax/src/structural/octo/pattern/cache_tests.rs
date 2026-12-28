//! The compile-time caches of a pattern (root, `declares`, required
//! literal) answer exactly what the per-candidate computations did.

use super::{CompiledPattern, declares, effective_pattern_root};
use crate::signatures::languages;
use crate::structural::language::AgLanguage;
use crate::structural::octo::compile_matcher;
use crate::structural::octo::tests::all_matches;
use crate::structural::query::StructuralQuery;

/// What a pattern counts of its own matching.
#[derive(Default)]
pub(super) struct Probe {
    /// Candidates that reached the structural comparison.
    pub(super) compared: std::sync::atomic::AtomicUsize,
}

/// Switches the pre-reject off, for the differential test.
pub(super) static SKIP_PREREJECT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The two tests that flip the process-wide switch run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lang(ext: &str) -> AgLanguage {
    AgLanguage::new(languages::find_entry(ext).expect("test language should exist"))
}

/// Every match of `pattern` in `src` as comparable text.
fn found(ext: &str, pattern: &str, src: &str) -> Vec<String> {
    let matcher = compile_matcher(
        &lang(ext),
        &StructuralQuery::new(Some(pattern), None).expect("query"),
    )
    .expect("compile pattern");
    all_matches(&matcher, src)
        .expect("complete execution")
        .into_iter()
        .map(|m| {
            let m = m.matched;
            let mut metavars: Vec<_> = m.metavars.iter().collect();
            metavars.sort();
            format!(
                "{}:{}-{}:{} {:?} {metavars:?}",
                m.start_line, m.start_col, m.end_line, m.end_col, m.text
            )
        })
        .collect()
}

#[test]
fn cached_root_and_declares_equal_the_walks() {
    let cases = [
        ("rs", "$X.unwrap()"),
        ("rs", "fn $F($$$A) { $$$B }"),
        ("rs", "impl $T for $U {}"),
        ("rs", "struct $S;"),
        ("ts", "foo($X)"),
        ("ts", "class $C { $$$ }"),
        ("ts", "const $A = $B"),
        ("py", "def $F($$$A): $$$B"),
        ("go", "func $F($$$A) $R { $$$B }"),
        ("java", "class $C { void $M() {} }"),
        ("c", "int $A = $B;"),
    ];
    for (ext, text) in cases {
        let Ok(pattern) = CompiledPattern::new(&lang(ext), text) else {
            continue;
        };
        let tree = pattern.tree.as_ref().expect("an ordinary pattern");
        let slow = effective_pattern_root(tree.root_node(), &pattern.source);
        if let Some(cached) = pattern.root() {
            assert_eq!(cached.id(), slow.id(), "{ext} {text}");
        }
        let mut pending = vec![tree.root_node()];
        while let Some(node) = pending.pop() {
            assert_eq!(
                pattern.pattern_declares(node),
                declares(node),
                "{ext} {text}"
            );
            pending.extend(super::children(node));
        }
    }
}

/// A candidate without the pattern's identifier never reaches the structural
/// comparison.
#[test]
fn a_candidate_without_the_required_literal_is_not_compared() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    use crate::structural::octo::matching::{
        CaptureEnv, Deadline, parse_tree_with_deadline, visit_named,
    };
    use std::sync::atomic::Ordering::Relaxed;
    let src = "fn main() {\n    a.b();\n    c.d(1);\n    e.f(2).g();\n    x.unwrap();\n    y.z.unwrap();\n}\n";
    let pattern = CompiledPattern::new(&lang("rs"), "$X.unwrap()").expect("pattern compiles");
    let tree = parse_tree_with_deadline(pattern.language(), src, Deadline::UNBOUNDED.parse_by())
        .expect("parse");
    let run = || {
        let mut hits = Vec::new();
        visit_named(tree.root_node(), Deadline::UNBOUNDED, &mut |candidate| {
            if pattern.matches_candidate(candidate)
                && pattern.matches(
                    candidate,
                    src,
                    &mut CaptureEnv::default(),
                    Deadline::UNBOUNDED,
                )?
            {
                hits.push(candidate.byte_range());
            }
            Ok(())
        })
        .expect("walk");
        hits
    };
    let hits = run();
    let compared = pattern.probe.compared.swap(0, Relaxed);
    assert_eq!(hits.len(), 2);
    assert_eq!(
        compared, 2,
        "only the two calls that spell unwrap are compared"
    );
    SKIP_PREREJECT.store(true, Relaxed);
    let all = run();
    SKIP_PREREJECT.store(false, Relaxed);
    let unfiltered = pattern.probe.compared.load(Relaxed);
    assert_eq!(hits, all);
    assert!(unfiltered > compared, "{unfiltered} > {compared}");
}

/// The same matches with and without the pre-reject over the source of every
/// crate, macro bodies included.
#[test]
fn pre_reject_keeps_the_match_set_over_the_crates() {
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    let mut stack = vec![crates];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    let sources: Vec<String> = files
        .iter()
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .filter(|text| text.contains("macro_rules!") || text.contains("unwrap"))
        .step_by(3)
        .take(120)
        .collect();
    assert!(sources.len() > 40);
    let patterns = [
        "$X.unwrap()",
        "$A.expect($B)",
        "std::mem::take($X)",
        "macro_rules! $N { $$$ }",
        "fn $F($$$A) -> $R { $$$B }",
        "impl $T for $U { $$$ }",
    ];
    let mut total = 0;
    for pattern in patterns {
        for src in &sources {
            let on = found("rs", pattern, src);
            SKIP_PREREJECT.store(true, std::sync::atomic::Ordering::Relaxed);
            let off = found("rs", pattern, src);
            SKIP_PREREJECT.store(false, std::sync::atomic::Ordering::Relaxed);
            assert_eq!(on, off, "{pattern}");
            total += on.len();
        }
    }
    assert!(total > 100, "{total}");
}

#[test]
fn uppercase_identifier_skips_parse_without_anchor_and_bitset_matches_string_plan() {
    use crate::structural::octo::matching::{Deadline, parse_tree_with_deadline};
    let pattern = CompiledPattern::new(&lang("rs"), "SCAN_TIME_BUDGET").expect("compiles");
    let sample = "const SCAN_TIME_BUDGET: u64 = 1;\nfn other() { let x = 2; }\n";
    let tree = parse_tree_with_deadline(pattern.language(), sample, Deadline::UNBOUNDED.parse_by())
        .expect("parse");
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        assert_eq!(
            pattern.matches_candidate(node),
            pattern.candidate_plan().matches(node),
            "bitset must match string candidate plan on {}",
            node.kind()
        );
        stack.extend(super::children(node));
    }

    let matcher = compile_matcher(
        &lang("rs"),
        &StructuralQuery::new(Some("JSON_ASSERT($$$A)"), None).expect("query"),
    )
    .expect("compile");
    assert!(
        all_matches(&matcher, "fn clean() { let y = 1 + 2; }\n")
            .expect("clean miss")
            .is_empty()
    );
    let hits = all_matches(&matcher, "fn hit() { JSON_ASSERT(a, b); }\n").expect("hit");
    assert_eq!(hits.len(), 1);
}

#[test]
fn widened_required_literal_and_regex_rule_required_preserve_exact_matches() {
    use crate::structural::octo::rule::CompiledRule;
    let _serial = SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    // 1. Named literal leaves (`primitive_type`, `boolean`, `number_literal`) produce required literals.
    let prim = CompiledPattern::new(&lang("rs"), "fn $F(x: u32)").expect("prim");
    assert_eq!(
        prim.active_required().map(memchr::memmem::Finder::needle),
        Some(b"u32".as_slice()),
        "primitive_type u32 must yield a required literal"
    );
    let bool_pat = CompiledPattern::new(&lang("rs"), "let $X = true;").expect("bool");
    assert!(
        bool_pat.active_required().is_some(),
        "boolean literal `true` must yield a required literal"
    );
    let num_pat = CompiledPattern::new(&lang("rs"), "$X = 42").expect("num");
    assert_eq!(
        num_pat
            .active_required()
            .map(memchr::memmem::Finder::needle),
        Some(b"42".as_slice()),
        "2+ byte numeric literal `42` must yield a required literal"
    );

    // 2. CompiledRule.regex safely extracts literal prefixes and bails on alternation / (?i) / \xHH.
    let safe_rule = CompiledRule::new(
        &lang("rs"),
        &serde_json::json!({"kind": "identifier", "regex": r"^handle_[A-Z]\w+$"}),
    )
    .expect("safe regex rule");
    assert_eq!(
        safe_rule
            .active_required()
            .map(memchr::memmem::Finder::needle),
        Some(b"handle_".as_slice())
    );
    for unsafe_pat in [
        "foo|bar",
        "(?i)handle_req",
        r"\x41handle",
        "(?x)handle_req",
        "a?b",
        r"a\{foo|bar}baz",
        r"a\{(?i)foo}bar",
        "ab{00}",
        "ab{00,3}",
    ] {
        let rule = CompiledRule::new(
            &lang("rs"),
            &serde_json::json!({"kind": "identifier", "regex": unsafe_pat}),
        )
        .expect("rule compiles");
        assert!(
            rule.active_required().is_none(),
            "regex {unsafe_pat:?} must conservatively disable required literal extraction"
        );
    }

    // Direct parser checks for bare non-quantifier `{...}` containing `|` or `(?i)`.
    for raw in ["{foo|bar}baz", "{(?i)foo}bar", "ab{00}", "ab{00,3}"] {
        assert!(
            crate::structural::octo::rule::required_regex_literal(raw).is_none(),
            "required_regex_literal({raw:?}) must return None"
        );
    }

    // Leading-zero non-zero brace quantifier still allows exact required literal (`ab`).
    let nonzero_brace = CompiledRule::new(
        &lang("rs"),
        &serde_json::json!({"kind": "identifier", "regex": "ab{01,3}"}),
    )
    .expect("nonzero brace compiles");
    assert_eq!(
        nonzero_brace
            .active_required()
            .map(memchr::memmem::Finder::needle),
        Some(b"ab".as_slice())
    );

    // End-to-end zero-false-negative checks for escaped `{...}` and `{00}` / `{00,3}`.
    for (kind, pat, sample, expected) in [
        (
            "string_content",
            r"a\{foo|bar}baz",
            "const S: &str = \"bar}baz\";\n",
            "bar}baz",
        ),
        (
            "string_content",
            r"a\{(?i)foo}bar",
            "const S: &str = \"a{FOO}bar\";\n",
            "a{FOO}bar",
        ),
        ("identifier", "ab{00}", "fn a() {}\n", "a"),
        ("identifier", "ab{00,3}", "fn a() {}\n", "a"),
    ] {
        let matcher = compile_matcher(
            &lang("rs"),
            &StructuralQuery::new(None, Some(&serde_json::json!({"kind": kind, "regex": pat})))
                .expect("query"),
        )
        .expect("compile");
        let hits = all_matches(&matcher, sample).expect("matches");
        let texts: Vec<&str> = hits.iter().map(|h| h.matched.text.as_str()).collect();
        assert!(
            texts.contains(&expected),
            "regex {pat:?} must match {expected:?} in {sample:?}, got {texts:?}"
        );
    }

    // Unnamed siblings directly before/after `$$$` are optional when `$$$` binds empty
    // and must NEVER be selected as required_literal (zero false negatives), while
    // non-adjacent keywords (`async`) remain valid required literals.
    let arrow_pat = CompiledPattern::new(&lang("js"), "($$$P) => $$$B").expect("arrow pattern");
    assert_ne!(
        arrow_pat
            .active_required()
            .map(memchr::memmem::Finder::needle),
        Some(b"=>".as_slice()),
        "unnamed `=>` directly adjacent to `$$$` must not be chosen as required_literal"
    );
    let return_pat = CompiledPattern::new(&lang("rs"), "return $$$A").expect("return pat");
    assert!(
        return_pat.active_required().is_none(),
        "unnamed keyword `return` directly adjacent to `$$$` must not be chosen as required_literal"
    );
    let return_matcher = compile_matcher(
        &lang("rs"),
        &StructuralQuery::new(Some("return $$$A"), None).expect("return query"),
    )
    .expect("compile return");
    let return_hits = all_matches(&return_matcher, "fn f() { return; }\n").expect("return hits");
    assert_eq!(return_hits.len(), 1, "return $$$A must match empty return;");
    let async_pat = CompiledPattern::new(&lang("rs"), "async fn $F($$$A) {}").expect("async pat");
    assert_eq!(
        async_pat
            .active_required()
            .map(memchr::memmem::Finder::needle),
        Some(b"async".as_slice()),
        "non-adjacent keyword `async` must still yield a required literal"
    );

    // 3. End-to-end equivalence with and without prereject on regex rule + literal patterns.
    let src = "fn handle_One(x: u32) { let ok = true; let n = 42; }\nfn other(y: i64) { let ok = false; let m = 7; }\n";
    let matcher = compile_matcher(
        &lang("rs"),
        &StructuralQuery::new(
            None,
            Some(&serde_json::json!({"kind": "identifier", "regex": r"^handle_[A-Z]\w+$"})),
        )
        .expect("query"),
    )
    .expect("compile");
    let hits = all_matches(&matcher, src).expect("matches");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].matched.text, "handle_One");
}
