//! A `match` pattern that is a declaration with no body is refused, and the
//! refusal carries the corrected call exactly when the corrected pattern
//! parses: the same query with the body closed, which runs as written.

use crate::support::{self, Workspace};
use serde_json::{Value, json};

/// One language: a source file, a pattern ending in a bare `$$$` after its
/// signature, and the declaration the corrected pattern must find.
struct Case {
    file: &'static str,
    source: &'static str,
    pattern: &'static str,
    found: &'static str,
}

const CASES: &[Case] = &[
    Case {
        file: "a.rs",
        source: "pub async fn fetch_one(id: u32) -> u32 { id }\nfn plain() {}\n",
        pattern: "pub async fn $N($$$) $$$",
        found: "fetch_one",
    },
    Case {
        file: "a.ts",
        source: "export function load(a: number) { return a }\n",
        pattern: "function $N($$$) $$$",
        found: "load",
    },
    Case {
        file: "a.c",
        source: "int run_it(int a) { return a; }\n",
        pattern: "int $N($$$) $$$",
        found: "run_it",
    },
    Case {
        file: "a.py",
        source: "def handle(a):\n    return a\n",
        pattern: "def $N($$$) $$$",
        found: "handle",
    },
];

fn query(path: &str, pattern: &str) -> Value {
    json!({"operation": "match", "path": path, "rule": {"pattern": pattern}})
}

/// The corrected call in an error's `related`: the one whose query differs
/// from the refused one.
fn corrected(data: &Value, refused: &Value) -> Option<Value> {
    data["related"]
        .as_array()?
        .iter()
        .map(|call| call["input"]["queries"][0].clone())
        .find(|row| row["operation"] == "match" && row["rule"] != refused["rule"])
}

#[tokio::test]
async fn a_pattern_without_its_body_leads_to_the_corrected_call_that_runs() {
    for case in CASES {
        for (scope, path) in [("file", case.file), ("folder", ".")] {
            let workspace = Workspace::new();
            workspace.write(case.file, case.source);
            let runtime = workspace.runtime(&[]);
            let refused = query(path, case.pattern);
            let row = support::run(&runtime, "structureSearch", refused.clone()).await;
            let data = row.data();
            assert_eq!(row.status(), "error", "{} {scope}: {data}", case.file);
            assert_eq!(data["errorCode"], "invalidPattern", "{data}");
            let Some(fix) = corrected(data, &refused) else {
                panic!(
                    "{} {scope}: no corrected call in related: {data}",
                    case.file
                );
            };
            let ran = support::run(
                &runtime,
                "structureSearch",
                fix["rule"]
                    .as_object()
                    .map(|rule| query(path, rule["pattern"].as_str().expect("pattern")))
                    .expect("rule"),
            )
            .await;
            assert_ne!(
                ran.status(),
                "error",
                "{} {scope}: {}",
                case.file,
                ran.data()
            );
            assert!(
                ran.data().to_string().contains(case.found),
                "{} {scope}: the corrected call must find {}: {}",
                case.file,
                case.found,
                ran.data()
            );
            runtime.close().await;
        }
    }
}

#[tokio::test]
async fn a_pattern_no_body_settles_leads_to_no_corrected_call() {
    let workspace = Workspace::new();
    workspace.write("a.rs", "fn f() {}\n");
    let runtime = workspace.runtime(&[]);
    for pattern in ["fn ( {", "let = ;", "fn $N( $$$"] {
        let refused = query("a.rs", pattern);
        let row = support::run(&runtime, "structureSearch", refused.clone()).await;
        let data = row.data();
        assert_eq!(row.status(), "error", "{pattern}: {data}");
        assert!(corrected(data, &refused).is_none(), "{pattern}: {data}");
    }
    runtime.close().await;
}

type PatternLines = (&'static str, &'static [u64]);

/// A decorator or an annotation parses only on a declaration, and which text
/// parses is the grammar's: each case is a source and the patterns that name
/// one alone, with the lines they stand on.
const ATTACHED: &[(&str, &str, &[PatternLines])] = &[
    (
        "a.java",
        "class A {\n  @Nullable\n  String a() { return null; }\n  @SuppressWarnings(\"x\")\n  void b() {}\n  @Nullable\n  String c;\n}\n",
        &[("@Nullable", &[2, 6]), ("@SuppressWarnings($A)", &[4])],
    ),
    (
        "a.py",
        "class A:\n    @property\n    def a(self):\n        return 1\n\n    @a.setter\n    def a(self, v):\n        pass\n",
        &[("@property", &[2]), ("@$X.setter", &[6])],
    ),
    (
        "a.ts",
        "class A {\n  @memoize\n  a() {}\n  @Input('x')\n  b = 1;\n}\n",
        &[("@memoize", &[2]), ("@Input($$$)", &[4])],
    ),
];

/// The corrected call of a pattern that only the scope's own grammar refuses
/// is one that grammar takes, and it finds every place the pattern names.
#[tokio::test]
async fn a_decorator_alone_leads_to_the_call_that_finds_it() {
    for (file, source, patterns) in ATTACHED {
        let workspace = Workspace::new();
        workspace.write(file, source);
        let runtime = workspace.runtime(&[]);
        for path in [file, "."] {
            for (pattern, lines) in *patterns {
                let refused = query(path, pattern);
                let row = support::run(&runtime, "structureSearch", refused.clone()).await;
                let at = format!("{pattern} in {path}");
                assert_eq!(row.status(), "error", "{at}: {}", row.data());
                let fix = corrected(row.data(), &refused)
                    .unwrap_or_else(|| panic!("{at}: no corrected call: {}", row.data()));
                let ran = support::run(&runtime, "structureSearch", fix.clone()).await;
                let data = ran.data();
                assert_eq!(data["matchCount"], lines.len(), "{at}: {fix}\n{data}");
                let matches = data["files"][0]["matches"]
                    .as_array()
                    .unwrap_or_else(|| panic!("{at}: {data}"));
                let found = matches
                    .iter()
                    .filter_map(|row| row.as_str()?.split(['-', ':']).next()?.parse::<u64>().ok())
                    .collect::<Vec<_>>();
                assert_eq!(found, *lines, "{at}: {data}");
            }
        }
        runtime.close().await;
    }
}
