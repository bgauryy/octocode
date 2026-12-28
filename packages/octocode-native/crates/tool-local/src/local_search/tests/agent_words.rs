//! An agent writes localSearch as one command, so every way out a reply
//! names (an error, a hint, a warning) is a flag the command reader takes,
//! never a field of the query the command reads as: the agent cannot send
//! that field.
use super::*;
use octocode_runtime_base::contracts::{query_declares, rg_command};
use octocode_runtime_base::id::ToolId;

/// The words of `text` an agent could not write in a command: a camelCase
/// name the localSearch query declares (other than its one command field),
/// or a flag the command reader refuses.
pub(crate) fn unsendable(text: &str) -> Vec<String> {
    let names = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| {
            word.starts_with(|c: char| c.is_ascii_lowercase())
                && word.contains(|c: char| c.is_ascii_uppercase())
                && *word != rg_command::FIELD
                && query_declares(ToolId::LocalSearch, word)
        })
        .map(str::to_owned);
    let flags = text
        .split_whitespace()
        .flat_map(|word| word.split('/'))
        .map(|word| word.trim_matches(|c: char| "()[]{},;:.`'\"".contains(c)))
        .filter(|word| {
            word.strip_prefix('-')
                .map(|rest| rest.trim_start_matches('-'))
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphabetic()))
        })
        .filter(|flag| {
            rg_command::decode(&format!("rg {flag} x")).is_err()
                && rg_command::decode(&format!("rg {flag} 1 x")).is_err()
        })
        .map(str::to_owned);
    names.chain(flags).collect()
}

/// The text `command` gets back on the agent's own path over `root`: its
/// error and hints, or the published row's hints and warnings.
fn agent_words(root: &std::path::Path, command: &str) -> Vec<String> {
    let rows = octocode_runtime_base::contracts::prepare_rows(
        "localSearch",
        serde_json::json!({"queries": [{"rgCommand": command}]}),
    )
    .unwrap_or_else(|error| panic!("{command}: {error:?}"));
    let [Ok(row)] = rows.as_slice() else {
        panic!("{command}: one admitted row")
    };
    let query: LocalSearchQuery = serde_json::from_value(row.clone()).expect("a localSearch query");
    let (policy, security) = policy_for(root);
    match search_in(&query, &policy, &security, None) {
        Err(error) => std::iter::once(error.message).chain(error.hints).collect(),
        Ok(result) => {
            let row = result.to_row().expect("row");
            let published =
                octocode_runtime_base::test_support::published(ToolId::LocalSearch, &row);
            let mut words = Vec::new();
            said(&published, &mut words);
            words
        }
    }
}

/// Every string under a key that tells the reader what to do next.
fn said(value: &serde_json::Value, words: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(fields) => {
            for (key, value) in fields {
                if ["hints", "hint", "warnings", "error", "message"].contains(&key.as_str()) {
                    strings(value, words);
                } else {
                    said(value, words);
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| said(item, words)),
        _ => {}
    }
}

fn strings(value: &serde_json::Value, words: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => words.push(text.clone()),
        serde_json::Value::Array(items) => items.iter().for_each(|item| strings(item, words)),
        serde_json::Value::Object(fields) => fields.values().for_each(|item| strings(item, words)),
        _ => {}
    }
}

/// Each refusal and empty page a command can meet (a line break without
/// `-U`, a pattern only PCRE2 reads, a broken regex, a type name that is
/// none or an extension, a depth cut, a case or literal miss, a test-code
/// scope, nothing under the path) says what to change in flags.
#[test]
fn every_way_out_a_command_meets_is_a_flag_it_can_write() {
    let dir = octocode_runtime_base::test_support::Fixture::new();
    let root = dir.0.as_path().canonicalize().expect("root");
    for (path, body) in [
        ("src/a.rs", "fn needle() {}\nlet abc = 1;\n"),
        ("src/deep/more/b.txt", "needle\n"),
        ("tests/t.rs", "only_in_test needle\n"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        fs::write(path, body).expect("fixture");
    }
    fs::create_dir_all(root.join("empty")).expect("empty dir");
    let at = |rest: &str| format!("{rest} '{}'", root.display());
    let empty = format!("rg x '{}'", root.join("empty").display());
    for command in [
        at(r"rg 'a\nb'"),
        at("rg '(?<=a)bc'"),
        at("rg 'a(b'"),
        at("rg -t zzz needle"),
        at("rg -t yml needle"),
        at("rg --max-depth 1 needle"),
        at("rg -S Needle"),
        at("rg -F 'ab.'"),
        at("rg -F -e 'ab.' -e zzz_none"),
        at("rg --tests=exclude only_in_test"),
        empty,
    ] {
        let words = agent_words(&root, &command);
        assert!(!words.is_empty(), "{command}: says what to change");
        for text in &words {
            assert_eq!(unsendable(text), Vec::<String>::new(), "{command}: {text}");
        }
    }
}
