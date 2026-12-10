use super::*;
use crate::gh_shared::query::parse;
use serde_json::json;

fn filters(row: serde_json::Value) -> PathFilters {
    let mut row = row;
    row["owner"] = json!("o");
    row["keywords"] = json!(["k"]);
    PathFilters::of(&parse(row)).expect("compiles")
}

/// Each file is judged by the first filter that drops it: an include must
/// match the file, an exclude the file or a folder above it, globs below
/// `path`; testCode by the one test-path rule.
#[test]
fn each_file_is_left_out_by_the_first_filter_that_drops_it() {
    let both = filters(json!({"include": ["src/**"], "exclude": ["*.md", "vendor"]}));
    for (path, verdict) in [
        ("src/a.rs", None),
        ("src/deep/b.rs", None),
        ("lib/c.rs", Some(Filter::Include)),
        ("lib/c.md", Some(Filter::Include)),
        ("src/d.md", Some(Filter::Exclude)),
        ("src/vendor/x/e.rs", Some(Filter::Exclude)),
    ] {
        assert_eq!(both.leaves_out(path), verdict, "{path}");
    }
    let scoped = filters(json!({"path": "src/", "include": ["deep/*.rs"]}));
    assert_eq!(scoped.leaves_out("src/deep/b.rs"), None);
    assert_eq!(scoped.leaves_out("src/b.rs"), Some(Filter::Include));
    let tests = filters(json!({"testCode": "exclude"}));
    assert_eq!(tests.leaves_out("src/a_test.go"), Some(Filter::TestCode));
    assert_eq!(tests.leaves_out("Tests/a.py"), Some(Filter::TestCode));
    assert_eq!(tests.leaves_out("src/a.go"), None);
    let only = filters(json!({"testCode": "only"}));
    assert_eq!(only.leaves_out("src/a.go"), Some(Filter::TestCode));
    assert_eq!(only.leaves_out("__tests__/a.ts"), None);
    assert!(filters(json!({"testCode": "include"})).is_empty());
    assert!(filters(json!({})).is_empty());
}

#[test]
fn an_invalid_glob_is_a_validation_error() {
    let mut row = json!({"owner": "o", "keywords": ["k"], "exclude": ["src/[a"]});
    let refused = PathFilters::of(&parse(row.clone())).err().expect("refused");
    assert_eq!(refused.kind, ProviderErrorKind::Validation, "{refused:?}");
    row["exclude"] = json!(["ok/**"]);
    assert!(PathFilters::of(&parse(row)).is_ok());
}

/// Only include globs that are all `*.<ext>` search by extension; an
/// `extensions` list wins.
#[test]
fn only_extension_globs_search_by_extension() {
    let extensions = |row: serde_json::Value| {
        let mut row = row;
        row["owner"] = json!("o");
        row["keywords"] = json!(["k"]);
        let query: GhSearchCodeQuery = parse(row);
        search_extensions(&query)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        extensions(json!({"include": ["*.rs", "*.go", "*.rs"]})),
        ["rs", "go"]
    );
    assert!(extensions(json!({"include": ["*.rs", "src/*.go"]})).is_empty());
    assert!(extensions(json!({"include": ["*.{rs,go}"]})).is_empty());
    assert!(extensions(json!({"include": ["*.d.ts"]})).is_empty());
    assert_eq!(
        extensions(json!({"include": ["*.rs"], "extensions": ["ts"]})),
        ["ts"]
    );
}

/// testCode "exclude" alone leaves the root test folders out of the search,
/// below the searched folder.
#[test]
fn test_code_exclude_leaves_root_test_folders_out_of_the_search() {
    let query = |scope: &str| -> GhSearchCodeQuery {
        parse(json!({"owner": "o", "keywords": ["k"], "testCode": scope}))
    };
    assert_eq!(
        excluded_test_folders(&query("exclude"), None),
        ["test", "tests"]
    );
    assert_eq!(
        excluded_test_folders(&query("exclude"), Some("/pkg/a/")),
        ["pkg/a/test", "pkg/a/tests"]
    );
    assert!(excluded_test_folders(&query("only"), None).is_empty());
    assert!(excluded_test_folders(&query("include"), None).is_empty());
}
