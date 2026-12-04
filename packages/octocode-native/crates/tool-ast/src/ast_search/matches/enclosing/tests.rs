//! A match row names the declaration it sits in, so no read is needed to
//! name the function of a hit or the range that reads it.
use super::super::super::test_rows::run;
use octocode_runtime_base::test_support::Fixture;
use serde_json::{Value, json};

const SOURCE: &str = "\
export class Runner {
  stop(code: number) {
    process.exit(code);
  }
}

function main() {
  if (bad) {
    process.exit(1);
  }
}

process.exit(0);
";

/// The declarations a file's rows index, as (name, kind, line, endLine).
fn listed(file: &Value) -> Vec<(String, String, u64, u64)> {
    file["declarations"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            (
                row["symbolName"].as_str().expect("name").to_owned(),
                row["kind"].as_str().expect("kind").to_owned(),
                row["line"].as_u64().expect("line"),
                row["endLine"].as_u64().expect("endLine"),
            )
        })
        .collect()
}

/// Each hit names its innermost declaration by index; the file lists each
/// declaration around a shown hit once, outermost first; a top-level hit
/// names none.
#[test]
fn match_rows_name_the_declaration_they_sit_in() {
    let root = Fixture::new();
    root.write("src/run.ts", SOURCE);
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0.join("src"),"rule":{"pattern":"process.exit($X)"}}),
    )
    .expect("match");
    let file = &out["files"][0];
    let declarations = listed(file);
    let names = declarations
        .iter()
        .map(|(name, kind, line, end)| (name.as_str(), kind.as_str(), *line, *end))
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            ("Runner", "class", 1, 5),
            ("stop", "method", 2, 4),
            ("main", "function", 7, 11)
        ],
        "{out}"
    );
    let rows = file["matches"].as_array().expect("matches");
    let enclosing = rows
        .iter()
        .map(|row| (row["line"].as_u64(), row["enclosing"].as_u64()))
        .collect::<Vec<_>>();
    assert_eq!(
        enclosing,
        [(Some(3), Some(1)), (Some(9), Some(2)), (Some(13), None)],
        "{out}"
    );
}

/// A match that is itself a declaration names the one around it, not
/// itself.
#[test]
fn a_declaration_match_names_the_declaration_around_it() {
    let root = Fixture::new();
    root.write("run.ts", SOURCE);
    let out = run(
        &root.0,
        json!({"operation":"match","path":root.0.join("run.ts"),"rule":{"kind":"method_definition"}}),
    )
    .expect("match");
    let file = &out["files"][0];
    assert_eq!(
        listed(file),
        [("Runner".to_owned(), "class".to_owned(), 1, 5)],
        "{out}"
    );
    assert_eq!(file["matches"][0]["enclosing"], 0, "{out}");
}
