//! A file that does not parse cleanly still gets its outline, its matches
//! and its tree: the declarations the parser recovered are listed and the
//! file is named as parsed with errors, alone, in a folder, and among many
//! broken files, in each language, through the public tool and the output
//! contract.

use crate::support::{self, Workspace};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// One language: a clean file and the same declarations followed by a
/// declaration the parser cannot finish.
struct Language {
    file: &'static str,
    clean: &'static str,
    broken: &'static str,
    /// Declarations before the error, which must stay listed.
    declared: &'static [&'static str],
}

const LANGUAGES: &[Language] = &[
    Language {
        file: "mod.py",
        clean: "def clean_one():\n  pass\n",
        broken: "def kept_one():\n  pass\nclass KeptTwo:\n  def inner(self):\n    pass\ndef broken(:\n  x=\n",
        declared: &["kept_one", "KeptTwo"],
    },
    Language {
        file: "mod.ts",
        clean: "export function clean_one(): number { return 1 }\n",
        broken: "export function kept_one(): number { return 1 }\nexport class KeptTwo {}\nfunction broken( {\n  let x =\n",
        declared: &["kept_one", "KeptTwo"],
    },
    Language {
        file: "mod.rs",
        clean: "pub fn clean_one() {}\n",
        broken: "pub fn kept_one() {}\nstruct KeptTwo;\nfn broken( {\n let x =\n",
        declared: &["kept_one", "KeptTwo"],
    },
    Language {
        file: "mod.go",
        clean: "package p\nfunc CleanOne() {}\n",
        broken: "package p\nfunc KeptOne() {}\ntype KeptTwo struct{}\nfunc Broken( {\n x :=\n",
        declared: &["KeptOne", "KeptTwo"],
    },
    Language {
        file: "Mod.java",
        clean: "class CleanOne { void run() {} }\n",
        broken: "class KeptOne { void run() {} }\nclass KeptTwo { void broken( { int x = ; } }\n",
        declared: &["KeptOne", "run"],
    },
    Language {
        file: "mod.c",
        clean: "int clean_one(void) { return 1; }\n",
        broken: "int kept_one(void) { return 1; }\nstruct KeptTwo { int a; };\nint broken( { int x = ;\n",
        declared: &["kept_one", "KeptTwo"],
    },
];

/// Every file a reply names as parsed with errors: a diagnostic row's
/// `path`, each entry of its `files`, or, for one file asked alone, the
/// reply's own `path`; each with the error line when it has one.
fn named_files(data: &Value) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    if let Some(path) = data["path"].as_str().filter(|_| data["files"].is_null()) {
        named.insert(path.to_owned());
    }
    for row in data["diagnostics"].as_array().into_iter().flatten() {
        named.extend(row["path"].as_str().map(str::to_owned));
        for file in row["files"].as_array().into_iter().flatten() {
            named.extend(file["path"].as_str().map(str::to_owned));
        }
    }
    named
}

fn names(files: &BTreeSet<String>, wanted: &str) -> bool {
    files.iter().any(|path| path.ends_with(wanted))
}

#[tokio::test]
async fn symbols_list_the_good_declarations_and_name_every_broken_file() {
    for language in LANGUAGES {
        let workspace = Workspace::new();
        let runtime = workspace.runtime(&[]);
        let alone = workspace.write(&format!("alone/{}", language.file), language.broken);
        // One broken file with a clean sibling, and three broken files.
        workspace.write(&format!("beside/{}", language.file), language.broken);
        workspace.write(&format!("beside/clean_{}", language.file), language.clean);
        for copy in 0..3 {
            workspace.write(&format!("many/{copy}_{}", language.file), language.broken);
        }
        workspace.write("many/clean.txt", "not code\n");
        for (scope, path, broken_files) in [
            ("one file", alone.to_string_lossy().into_owned(), 1),
            ("folder holding it", "alone".to_owned(), 1),
            ("beside a clean file", "beside".to_owned(), 1),
            ("among many", "many".to_owned(), 3),
        ] {
            let row = support::run(
                &runtime,
                "structureSearch",
                json!({"operation": "symbols", "path": path}),
            )
            .await;
            let data = row.data();
            assert_ne!(row.status(), "error", "{} {scope}: {data}", language.file);
            let text = data.to_string();
            for declared in language.declared {
                assert!(
                    text.contains(declared),
                    "{} {scope} lost {declared}: {data}",
                    language.file
                );
            }
            let named = named_files(data);
            assert_eq!(
                named.len(),
                broken_files,
                "{} {scope} must name each broken file once: {data}",
                language.file
            );
            assert!(names(&named, language.file), "{data}");
            let lines = data["diagnostics"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| {
                    row["message"]
                        .as_str()
                        .is_some_and(|m| m.starts_with("parsed with syntax errors"))
                })
                .flat_map(|row| match row["files"].as_array() {
                    Some(files) => files.iter().map(|file| file["line"].clone()).collect(),
                    None => vec![row["line"].clone()],
                })
                .collect::<Vec<_>>();
            assert!(
                !lines.is_empty()
                    && lines
                        .iter()
                        .all(|line| line.as_u64().is_some_and(|line| line > 1)),
                "{} {scope} must give the error line of each broken file: {data}",
                language.file
            );
            assert_eq!(data["partialReasons"], json!(["parseRecovered"]), "{data}");
        }
        runtime.close().await;
    }
}

/// `match` and `syntaxTree` over the same files.
#[tokio::test]
async fn match_and_syntax_tree_keep_their_results_and_name_the_broken_file() {
    for language in LANGUAGES {
        let workspace = Workspace::new();
        let runtime = workspace.runtime(&[]);
        let alone = workspace.write(&format!("alone/{}", language.file), language.broken);
        workspace.write(&format!("beside/{}", language.file), language.broken);
        workspace.write(&format!("beside/clean_{}", language.file), language.clean);
        for copy in 0..3 {
            workspace.write(&format!("many/{copy}_{}", language.file), language.broken);
        }
        let first = language.declared[0];
        // No literal in the rule: a recovered parse could hide any match.
        let rule = json!({"kind": "identifier"});
        for (scope, path) in [
            ("one file", alone.to_string_lossy().into_owned()),
            ("folder holding it", "alone".to_owned()),
            ("beside a clean file", "beside".to_owned()),
            ("among many", "many".to_owned()),
        ] {
            let row = support::run(
                &runtime,
                "structureSearch",
                json!({"operation": "match", "path": path, "rule": rule}),
            )
            .await;
            let data = row.data();
            assert_ne!(row.status(), "error", "{} {scope}: {data}", language.file);
            let text = data.to_string();
            assert!(
                text.contains(first),
                "{} {scope} lost {first}: {data}",
                language.file
            );
            assert!(
                text.contains(language.file),
                "{} {scope}: {data}",
                language.file
            );
            assert_eq!(data["partialReasons"], json!(["parseRecovered"]), "{data}");
            let warnings = data["warnings"].to_string();
            assert!(
                warnings.contains(language.file),
                "{} {scope} must name the broken file: {data}",
                language.file
            );
        }
        let tree = support::run(
            &runtime,
            "structureSearch",
            json!({"operation": "syntaxTree", "path": alone}),
        )
        .await;
        let data = tree.data();
        assert_ne!(tree.status(), "error", "{} tree: {data}", language.file);
        assert!(
            data["nodes"]
                .as_array()
                .is_some_and(|nodes| nodes.len() > 3),
            "{data}"
        );
        assert_eq!(data["partialReasons"], json!(["parseRecovered"]), "{data}");
        assert!(
            data["path"]
                .as_str()
                .is_some_and(|path| path.ends_with(language.file)),
            "{data}"
        );
        runtime.close().await;
    }
}

/// The declarations of a reply, and the files its diagnostics name, as rows
/// a walk counts.
fn symbols_and_named_files(output: &Value) -> Vec<String> {
    fn symbols(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                for (key, field) in fields {
                    if key == "symbols" {
                        out.extend(
                            field
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|row| format!("declares {row}")),
                        );
                    } else {
                        symbols(field, out);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| symbols(item, out)),
            _ => {}
        }
    }
    let data = &output["results"][0]["data"];
    let mut rows = Vec::new();
    symbols(&data["files"], &mut rows);
    for note in data["diagnostics"].as_array().into_iter().flatten() {
        for file in note["files"].as_array().into_iter().flatten() {
            rows.push(format!("broken {}", file["path"]));
        }
    }
    rows
}

/// A folder whose broken files outgrow a reply: over the whole walk each
/// declaration and each broken file is stated once, the rows come first,
/// and every reply says the outline is partial.
#[tokio::test]
async fn a_folder_of_broken_files_names_each_once_after_its_declarations() {
    const FILES: usize = 250;
    let workspace = Workspace::new();
    for file in 0..FILES {
        workspace.write(
            &format!("src/module_with_a_long_name_{file:03}.rs"),
            format!(
                "pub fn declared_{file}_one(value: u32) -> u32 {{ value }}\npub fn declared_{file}_two() {{}}\nfn broken( {{\n let x =\n"
            ),
        );
    }
    let runtime = workspace.runtime(&[]);
    let seed = json!({"queries":[{"operation":"symbols","path":"src"}]});
    let replies = std::cell::RefCell::new(Vec::new());
    // The walk fails on a row a second reply states again.
    let walk = support::walk(
        &runtime,
        "structureSearch",
        support::envelope(seed),
        |reply| {
            replies.borrow_mut().push(reply.clone());
            symbols_and_named_files(reply)
        },
    )
    .await;
    let count = |kind: &str| walk.rows.iter().filter(|row| row.starts_with(kind)).count();
    assert_eq!(count("broken "), FILES, "every broken file");
    assert!(count("declares ") >= 2 * FILES, "{}", count("declares "));
    let replies = replies.into_inner();
    let declares = |reply: &Value| {
        symbols_and_named_files(reply)
            .first()
            .is_some_and(|row| row.starts_with("declares "))
    };
    assert!(
        declares(&replies[0]),
        "the first reply holds declarations: {}",
        replies[0]
    );
    for reply in &replies {
        let data = &reply["results"][0]["data"];
        assert!(data["partialReasons"].is_array(), "{reply}");
        let place = |key: &str| {
            data.as_object()
                .and_then(|fields| fields.keys().position(|name| name == key))
        };
        if let (Some(files), Some(notes)) = (place("files"), place("diagnostics"))
            && declares(reply)
        {
            assert!(files < notes, "the rows before the list: {reply}");
        }
    }
    runtime.close().await;
}
