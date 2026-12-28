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
    // A search returns files alone, so a glob that names a folder keeps the
    // files below it.
    let folder = filters(json!({"include": ["src/deep/", "docs/"]}));
    assert_eq!(folder.leaves_out("src/deep/er/b.rs"), None);
    assert_eq!(folder.leaves_out("a/docs/b.md"), None);
    assert_eq!(folder.leaves_out("src/b.rs"), Some(Filter::Include));
    assert_eq!(folder.leaves_out("docs"), Some(Filter::Include));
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

/// The search is told a name, folder or extension only when every include
/// glob states one, so the files GitHub returns hold every file the globs
/// keep; `extensions` and `nameContains` are the row's own.
#[test]
fn the_search_is_told_what_every_include_glob_states() {
    let query = |row: serde_json::Value| -> GhSearchCodeQuery {
        let mut row = row;
        row["owner"] = json!("o");
        row["keywords"] = json!(["k"]);
        parse(row)
    };
    let extensions = |include: serde_json::Value| {
        let query = query(json!({"include": include}));
        let told = Narrowed::of(&query);
        told.extensions.join(" ")
    };
    assert_eq!(extensions(json!(["*.rs", "*.go", "*.rs"])), "rs go");
    assert_eq!(extensions(json!(["*.rs", "src/**/*.go"])), "rs go");
    assert_eq!(extensions(json!(["*.{ts,tsx}", "*.d.ts"])), "ts tsx");
    for silent in [
        json!(["*.rs", "src/**"]),
        json!(["*.r?"]),
        json!(["{a.b,c}.{rs,go"]),
        json!(["{a.rs,b}"]),
        json!([".env"]),
        json!(["src.d/"]),
        json!(["!*.rs"]),
    ] {
        assert_eq!(extensions(silent.clone()), "", "{silent}");
    }
    let folders = |include: serde_json::Value| {
        let query = query(json!({"include": include}));
        Narrowed::of(&query).folders.join(" ")
    };
    assert_eq!(folders(json!(["src/**", "/lib/core/*.rs"])), "src lib/core");
    assert_eq!(folders(json!(["src/{a,b}/x.rs"])), "src");
    for silent in [
        json!(["src/**", "*.rs"]),
        json!(["**/src/*.rs"]),
        // No `/` before its end: a folder of that name at any depth.
        json!(["src/"]),
        json!(["/x.rs"]),
    ] {
        assert_eq!(folders(silent.clone()), "", "{silent}");
    }
    let named = query(json!({"include": ["**/constants.ts", "src/Agent.ts"]}));
    let told = Narrowed::of(&named);
    assert_eq!(told.names, ["constants.ts", "Agent.ts"]);
    assert!(told.extensions.is_empty(), "the names state them");
    let both = query(json!({"include": ["**/constants.ts"], "nameContains": "const"}));
    let told = Narrowed::of(&both);
    assert!(told.names.is_empty(), "either name would do");
    assert_eq!(told.extensions, ["ts"]);
    let own = query(json!({"include": ["*.rs"], "extensions": ["ts"]}));
    assert_eq!(Narrowed::of(&own).extensions, ["ts"]);
}

/// Whatever the search is told, a file the globs keep meets it: every glob
/// against every path, read as GitHub reads the qualifiers.
#[test]
fn no_file_an_include_glob_keeps_is_outside_the_search() {
    let globs = [
        "*.rs",
        "src/**",
        "src/*.rs",
        "**/b.rs",
        "src/deep/",
        "a.{rs,go}",
        "src/{deep,x}/*.rs",
        "/a.rs",
        "**/*.test.ts",
        "docs/",
        "src/[a]/b.rs",
        "Cargo.toml",
        "src/deep/b.rs",
        "{a,b}.rs",
        "*.*",
        "src/d*/b.rs",
        ".env",
        "lib.d/*",
    ];
    let paths = [
        "a.rs",
        "a.go",
        "b.rs",
        "src/a.rs",
        "src/deep/b.rs",
        "src/deep/er/c.rs",
        "src/a/b.rs",
        "x/src/a.rs",
        "x/b.rs",
        "docs/a.md",
        "x/docs/a.md",
        "src/x.test.ts",
        "Cargo.toml",
        "x/Cargo.toml",
        ".env",
        "lib.d/a",
        "src/x/y.rs",
    ];
    let mut told_something = 0;
    for first in globs {
        for second in globs {
            let row = json!({"owner": "o", "keywords": ["k"], "include": [first, second]});
            let query: GhSearchCodeQuery = parse(row);
            let filters = PathFilters::of(&query).expect("compiles");
            let told = Narrowed::of(&query);
            told_something += usize::from(told != Narrowed::default());
            for path in paths
                .iter()
                .filter(|path| filters.leaves_out(path).is_none())
            {
                let name = path.rsplit('/').next().unwrap_or(path);
                let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
                let meets = (told.extensions.is_empty() || told.extensions.contains(&extension))
                    && (told.names.is_empty() || told.names.contains(&name))
                    && (told.folders.is_empty()
                        || told
                            .folders
                            .iter()
                            .any(|folder| path.starts_with(&format!("{folder}/"))));
                assert!(meets, "{first} {second}: {path} is not in {told:?}");
            }
        }
    }
    assert!(told_something > globs.len());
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

#[test]
fn path_regex_intersects_globs_and_test_scope() {
    let selected = filters(json!({
        "path":"src/", "pathRegex":"^pkg/", "include":["*.rs"],
        "exclude":["vendor"], "testCode":"exclude"
    }));
    assert_eq!(selected.leaves_out("src/pkg/lib.rs"), None);
    for path in [
        "src/pkg/a.js",
        "src/pkg/vendor/a.rs",
        "src/pkg/tests/a.rs",
        "src/lib.rs",
    ] {
        assert!(selected.leaves_out(path).is_some(), "{path}");
    }
    let refused = PathFilters::of(&parse(
        json!({"owner":"a","keywords":["k"],"pathRegex":"["}),
    ))
    .err()
    .expect("invalid pattern");
    assert_eq!(refused.kind, ProviderErrorKind::Validation);
    assert!(refused.to_string().contains("pathRegex"), "{refused}");
}
