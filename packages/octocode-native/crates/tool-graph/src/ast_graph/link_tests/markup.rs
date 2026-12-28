//! Components with script facts link directly. For other markup a
//! `dependents` answer names importers it cannot hold as edges.
use super::*;

fn unlinked(out: &Value) -> Vec<(String, u64)> {
    out["summary"]["unlinkedPathImports"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            (
                row["path"].as_str().unwrap_or_default().to_owned(),
                row["line"].as_u64().unwrap_or_default(),
            )
        })
        .collect()
}

/// Every markup kind's script region is read, whatever its attributes.
#[test]
fn dependents_names_markup_importers_it_holds_no_edge_for() {
    let temp = fixture(&[
        ("src/other.ts", "export function other() {}\n"),
        ("src/alone.ts", "export function alone() {}\n"),
        (
            "src/Child.svelte",
            "<script>import { other } from './other'; other();</script>\n<p>hi</p>\n",
        ),
        (
            "src/App.vue",
            "<template><div/></template>\n<script setup lang=\"ts\">\nimport { other } from './other';\nimport type { T } from './alone';\nother();\n</script>\n",
        ),
        (
            "src/Page.astro",
            "---\nimport { other } from './other';\n---\n<p>{other()}</p>\n",
        ),
        (
            "src/doc.mdx",
            "import { other } from './other';\n\n# Title\n",
        ),
        (
            "src/page.html",
            "<!doctype html>\n<SCRIPT type=\"module\">\nimport { other } from './other';\n</SCRIPT>\n",
        ),
        ("src/plain.html", "<p>import nothing from './other';</p>\n"),
    ]);
    let root = ingested(&temp);
    let answer = ask(root, "dependents", Some("src/other.ts"));
    assert_eq!(
        files(&answer),
        ["src/App.vue", "src/Child.svelte"],
        "{answer}"
    );
    assert_eq!(
        unlinked(&answer),
        [
            ("src/Page.astro".to_owned(), 2),
            ("src/doc.mdx".to_owned(), 1),
            ("src/page.html".to_owned(), 3),
        ],
        "{answer}"
    );
    assert_eq!(
        files(&ask(root, "dependents", Some("src/alone.ts"))),
        ["src/App.vue"]
    );
    let stats = ask(root, "stats", None);
    let not_linked = &stats["scan"]["markupNotLinked"];
    for kind in octocode_syntax::signatures::languages::SCRIPT_BEARING_MARKUP
        .iter()
        .filter(|kind| **kind != "htm")
    {
        assert_eq!(not_linked[kind], 1, "{kind}: {stats}");
    }
}

/// A tsconfig alias links from markup as it does from code, and a specifier
/// outside the scan names no scanned file.
#[test]
fn markup_imports_resolve_as_code_imports_do() {
    let temp = fixture(&[
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"baseUrl":".","paths":{"@/*":["src/*"]}}}"#,
        ),
        ("src/lib.ts", "export function lib() {}\n"),
        (
            "App.vue",
            "<script lang=\"ts\">\nimport { lib } from '@/lib';\nimport vue from 'vue';\n</script>\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        files(&ask(root, "dependents", Some("src/lib.ts"))),
        ["App.vue"]
    );
}

#[test]
fn component_script_calls_resolve_against_their_own_imports() {
    let temp = fixture(&[
        ("lib.ts", "export function leaf() { return 1 }"),
        ("other.ts", "export function leaf() { return 2 }"),
        (
            "one.vue",
            "<template>leaf()</template>\n<script setup lang='ts'>import {leaf} from './lib'; function entry(): number { return leaf() }</script>",
        ),
        (
            "two.svelte",
            "<script>import {leaf} from './other'; function entry() { return leaf() }</script>",
        ),
    ]);
    let root = ingested(&temp);
    for (file, target) in [("one.vue", "lib.ts"), ("two.svelte", "other.ts")] {
        assert_eq!(
            call_edges(root, &format!("{file}#entry")),
            [edge(&format!("{target}#leaf"), "import", "high")]
        );
    }
}

/// A project without markup states nothing.
#[test]
fn a_scan_without_markup_says_nothing_of_it() {
    let temp = fixture(&[("a.ts", "export const a = 1;\n")]);
    let root = ingested(&temp);
    assert_eq!(
        ask(root, "stats", None)["scan"]["markupNotLinked"],
        Value::Null
    );
}

/// The markup walk reads the same tree as the facts walk: what the path
/// policy withholds is one disclosure, counted once.
#[test]
fn the_markup_walk_counts_nothing_twice() {
    let temp = fixture(&[
        ("a.ts", "export const a = 1;\n"),
        ("b.vue", "<script>import './a';</script>\n"),
        ("src/.aws/key.ts", "export const k = 1;\n"),
    ]);
    let root = ingested(&temp);
    let answer = ask(root, "diagnostics", Some("path-policy-withheld"));
    let rows = answer["rows"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 1, "{answer}");
    let message = rows[0]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains(".aws/") && !message.contains('×'),
        "{message}"
    );
}

/// A checkout root holds its own `.git` directory, which the default prune
/// leaves out anyway: no scan of a repository root is marked unproven by it.
/// A credential store the prune would walk stays withheld and disclosed.
#[test]
fn a_repository_root_is_not_withheld_for_its_own_git_directory() {
    let temp = fixture(&[
        ("a.ts", "export const a = 1;\n"),
        (".git/HEAD", "ref: refs/heads/main\n"),
        (".git/config", "[core]\n"),
    ]);
    let root = ingested(&temp);
    let answer = ask(root, "diagnostics", Some("path-policy-withheld"));
    assert_eq!(answer["rows"].as_array().map_or(0, Vec::len), 0, "{answer}");

    let temp = fixture(&[
        ("a.ts", "export const a = 1;\n"),
        (".git/HEAD", "ref: refs/heads/main\n"),
        ("src/.aws/key.ts", "export const k = 1;\n"),
    ]);
    let root = ingested(&temp);
    let answer = ask(root, "diagnostics", Some("path-policy-withheld"));
    let rows = answer["rows"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows.len(), 1, "{answer}");
    let message = rows[0]["message"].as_str().unwrap_or_default();
    assert!(
        message.contains(".aws/") && !message.contains(".git"),
        "{message}"
    );
}
