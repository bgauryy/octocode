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
