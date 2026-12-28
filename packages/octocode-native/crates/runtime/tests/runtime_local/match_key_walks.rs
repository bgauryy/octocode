//! `matchKeys` key paths page with their file's hits: whatever window a page
//! is cut to, a walk of its continuations reaches every hit and every key
//! path exactly once, and no page drops a key path to stay in its window.

use crate::support::{self, Workspace};
use serde_json::{Value, json};

/// Hits per fixture file: enough that a tiny window cuts the file many times.
const HITS: usize = 150;

/// A JSON document with one hit per line under `section`: Unicode names, and
/// a long one whose key path alone outgrows a tiny window.
fn json_document(section: &str) -> (String, Vec<(usize, String)>) {
    let mut text = String::from("{\n");
    let mut keys = Vec::new();
    text.push_str(&format!("  \"{section}\": {{\n"));
    for index in 0..HITS {
        let name = if index % 7 == 0 {
            format!("{}{index}", "é".repeat(180))
        } else {
            format!("ключ{index}_λ🦀")
        };
        let comma = if index + 1 < HITS { "," } else { "" };
        text.push_str(&format!("    \"{name}\": \"needle {index}\"{comma}\n"));
        keys.push((index + 3, format!("{section}.{name}")));
    }
    text.push_str("  }\n}\n");
    (text, keys)
}

/// `path:line` of each hit and `path:line=keyPath` of each key path on a page.
fn page_rows(output: &Value) -> Vec<String> {
    assert!(
        !output.to_string().contains("matchKeys) omitted"),
        "a page dropped key paths to keep its size: {output}"
    );
    let mut rows = Vec::new();
    let output = &crate::support::hit_objects(output);
    let files = output["results"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|row| row.pointer("/data/files").and_then(Value::as_array))
        .flatten();
    for file in files {
        let path = file["path"].as_str().expect("file path");
        for hit in file["matches"].as_array().into_iter().flatten() {
            rows.push(format!("{path}:{}", hit["line"]));
        }
        for (line, key_path) in file["matchKeys"].as_object().into_iter().flatten() {
            let key_path = key_path.as_str().expect("keyPath");
            rows.push(format!("{path}:{line}={key_path}"));
        }
    }
    rows
}

/// Windows a walk is cut to, from one smaller than a key path of the
/// fixture to one larger than a page of it.
const WINDOWS: [usize; 4] = [300, 900, 2500, 9000];

/// Windows of [`WINDOWS`] the gate walks: the smallest, where a key path
/// outgrows its page, and the middle one.
const GATE_WINDOWS: [usize; 2] = [300, 2500];

async fn assert_key_paths_reachable_exactly_once(windows: &[usize]) {
    let workspace = Workspace::new();
    let mut expected = Vec::new();
    for (name, section) in [("a.json", "первый"), ("b.json", "second")] {
        let (text, keys) = json_document(section);
        workspace.write(name, text);
        for (line, key_path) in keys {
            expected.push(format!("{name}:{line}"));
            expected.push(format!("{name}:{line}={key_path}"));
        }
    }
    expected.sort();
    let runtime = workspace.runtime(&[]);
    for window in windows {
        let seed = json!({"queries":[{"rgCommand":"rg -i --sort path -g '*.json' needle"}],
            "responseChars":window});
        let walk = support::walk(&runtime, "localSearch", support::envelope(seed), page_rows).await;
        assert!(walk.queries.len() > 1, "window {window} must page");
        // Sorted rows, not a set: a row served twice differs from the fixture.
        let mut walked = walk.rows;
        walked.sort();
        assert_eq!(walked, expected, "window {window}");
    }
    runtime.close().await;
}

#[tokio::test]
async fn key_paths_are_reachable_exactly_once_at_every_window() {
    assert_key_paths_reachable_exactly_once(&GATE_WINDOWS).await;
}

#[tokio::test]
#[ignore = "every window: cargo test -- --ignored every_window"]
async fn key_paths_are_reachable_exactly_once_at_every_window_of_the_full_set() {
    assert_key_paths_reachable_exactly_once(&WINDOWS).await;
}

/// At the automatic page, a document's hits and their key paths share every
/// reply: no reply is key paths alone, whatever their length.
#[tokio::test]
async fn no_reply_holds_key_paths_without_their_hits() {
    const PACKAGES: usize = 600;
    let workspace = Workspace::new();
    let mut text = String::from("{\n  \"packages\": {\n");
    for index in 0..PACKAGES {
        let comma = if index + 1 < PACKAGES { "," } else { "" };
        text.push_str(&format!(
            "    \"node_modules/@scope/a-package-with-a-name-{index}\": {{\n      \"license\": \"MIT\"\n    }}{comma}\n"
        ));
    }
    text.push_str("  }\n}\n");
    workspace.write("lock.json", text);
    let runtime = workspace.runtime(&[]);
    let seed = json!({"queries":[{"rgCommand":"rg license lock.json"}]});
    let walk = support::walk(&runtime, "localSearch", support::envelope(seed), |reply| {
        let rows = page_rows(reply);
        let keyed: std::collections::BTreeSet<&str> = rows
            .iter()
            .filter_map(|row| row.split_once('=').map(|(line, _)| line))
            .collect();
        let hits: std::collections::BTreeSet<&str> = rows
            .iter()
            .filter(|row| !row.contains('='))
            .map(String::as_str)
            .collect();
        assert_eq!(hits, keyed, "each hit beside its key path: {reply}");
        rows
    })
    .await;
    assert_eq!(walk.rows.len(), 2 * PACKAGES);
    assert!(walk.queries.len() > 2, "{} replies", walk.queries.len());
    runtime.close().await;
}

/// A manifest's key paths read as they are (B152): `serde` and `serde_json`
/// are dependency names, not credentials, whatever the field that carries
/// them is called. A secret-shaped name inside a key path stays hidden.
#[tokio::test]
async fn key_paths_read_plainly_and_a_secret_shaped_name_in_one_is_hidden() {
    let workspace = Workspace::new();
    workspace.write(
        "Cargo.toml",
        "[dependencies]\nserde = { version = \"1\" }\nserde_json = \"1\"\n[profile.dev.package.\"serde_json\"]\nopt-level = 3\n",
    );
    let token = format!("ghp_{}", "a".repeat(36));
    workspace.write(
        "tokens.json",
        format!("{{\n  \"services\": {{\n    \"{token}\": \"needle\"\n  }}\n}}\n"),
    );
    let runtime = workspace.runtime(&[]);
    let manifest = support::run(
        &runtime,
        "localSearch",
        json!({"queries": [{"rgCommand": "rg -i serde Cargo.toml"}]}),
    )
    .await;
    let rows = page_rows(&manifest.structured_content.clone().into_value());
    for expected in [
        "Cargo.toml:2=dependencies.serde",
        "Cargo.toml:3=dependencies.serde_json",
    ] {
        assert!(
            rows.iter().any(|row| row == expected),
            "{expected}: {rows:?}"
        );
    }
    let tokens = support::run(
        &runtime,
        "localSearch",
        json!({"queries": [{"rgCommand": "rg -i needle tokens.json"}]}),
    )
    .await;
    let shown = tokens.structured_content.to_string();
    assert!(!shown.contains(&token), "{shown}");
    let rows = page_rows(&tokens.structured_content.clone().into_value());
    assert!(
        rows.iter()
            .any(|row| row.starts_with("tokens.json:3=services[\"[REDACTED")
                && row.ends_with("]\"]")),
        "{rows:?}"
    );
    runtime.close().await;
}
