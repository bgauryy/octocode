//! A tool command takes one canonical JSON envelope. Its flags choose
//! how to supply that JSON (`--input`), page it or select `--lean` or `--json` to
//! print the answer: no flag spells a schema key, so no field has a second CLI
//! name, and every schema key is reached the one way, inside the JSON. The one
//! exception is where a value comes from, not a name: `clasify --content -`
//! reads its row's `content` from stdin and takes no other value. Its
//! help names exactly the fields core requires per form.
use clap::CommandFactory;
use octocode_runtime_base::id::ToolId;
use serde_json::Value;
use std::collections::BTreeSet;

/// The flags a tool command owns, apart from help.
// `--all-pages` follows a reply's `next` pages; it names no schema field.
const ENVELOPE_FLAGS: [&str; 4] = ["input", "all-pages", "lean", "stats"];

/// The flags of a tool whose row field can come from stdin: the field, read
/// with `-` and nothing else.
fn stdin_fields(tool: ToolId) -> &'static [&'static str] {
    match tool {
        ToolId::Clasify => &["content"],
        _ => &[],
    }
}

fn published_keys(tool: &str) -> BTreeSet<String> {
    let presentation = octocode_runtime_base::contracts::cli_presentation().expect("presentation");
    let entry = presentation["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|entry| entry["name"] == tool)
        .expect("presented");
    let mut keys = BTreeSet::new();
    let mut stack = vec![&entry.get("selection").unwrap_or(entry)["mcp"]["inputSchema"]];
    while let Some(schema) = stack.pop() {
        match schema {
            Value::Object(map) => {
                if let Some(properties) = map.get("properties").and_then(Value::as_object) {
                    keys.extend(properties.keys().cloned());
                }
                stack.extend(map.values());
            }
            Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
    keys
}

#[test]
fn tool_commands_take_the_envelope_and_no_flag_names_a_field() {
    let command = super::parse::Args::command();
    let mut failures = Vec::new();
    for tool in ToolId::ALL {
        let name = tool.as_str();
        let Some(sub) = command.find_subcommand(name) else {
            failures.push(format!("{name}: no command"));
            continue;
        };
        let flags: BTreeSet<&str> = sub
            .get_arguments()
            .filter_map(|argument| argument.get_long())
            .filter(|long| *long != "help")
            .collect();
        let stdin = stdin_fields(tool);
        let expected: BTreeSet<&str> = ENVELOPE_FLAGS
            .into_iter()
            .chain(stdin.iter().copied())
            .collect();
        if flags != expected {
            failures.push(format!("{name}: flags {flags:?}"));
        }
        for field in stdin {
            let values: Vec<String> = sub
                .get_arguments()
                .find(|argument| argument.get_long() == Some(field))
                .map(|argument| {
                    argument
                        .get_possible_values()
                        .iter()
                        .map(|value| value.get_name().to_owned())
                        .collect()
                })
                .unwrap_or_default();
            if values != ["-"] {
                failures.push(format!("{name}: --{field} takes {values:?}, not only -"));
            }
        }
        let keys = published_keys(name);
        let globals = command
            .get_arguments()
            .filter_map(|argument| argument.get_long());
        for flag in flags.iter().copied().chain(globals) {
            if keys.contains(flag) && !stdin.contains(&flag) {
                failures.push(format!("{name}: --{flag} spells a schema key"));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn tool_help_names_exactly_the_required_fields_of_each_form() {
    let presentation = octocode_runtime_base::contracts::cli_presentation().expect("presentation");
    let mut failures = Vec::new();
    for tool in ToolId::ALL {
        let name = tool.as_str();
        let help = octocode_runtime_base::contracts::cli_tool_help(name).unwrap_or_default();
        let entry = presentation["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .find(|entry| entry["name"] == name)
            .expect("presented");
        let keys = published_keys(name);
        for variant in entry["views"]["variants"]["variants"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let requires: Vec<&str> = variant["requires"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            for field in &requires {
                if !keys.contains(*field) {
                    failures.push(format!("{name}: requires unpublished {field}"));
                }
            }
            let listed = requires.join(", ");
            if !listed.is_empty() && !help.lines().any(|line| line.trim_end().ends_with(&listed)) {
                failures.push(format!("{name}: help lacks the required line {listed}"));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// Every command a tool's help shows (an example call, `schema <tool>`)
/// runs on the CLI that serves the tool: `octocode-mcp` for the research
/// tools, `octocode-graph` for the graph tools. Core writes the help and the
/// native binary owns the command names, so a copied command must not name
/// a program that is not installed.
#[test]
fn tool_help_commands_name_the_cli_that_serves_the_tool() {
    let mut failures = Vec::new();
    for tool in ToolId::ALL {
        let name = tool.as_str();
        let cli = super::tool_package::ToolPackage::of(tool).cli();
        let help = octocode_runtime_base::contracts::cli_tool_help(name).unwrap_or_default();
        let words: Vec<&str> = help.split_whitespace().collect();
        let commands: Vec<&str> = words
            .windows(3)
            .filter(|window| {
                (window[1] == name && window[2].starts_with('\''))
                    || (window[1] == "schema" && window[2] == name)
            })
            .map(|window| window[0])
            .collect();
        if commands.is_empty() {
            failures.push(format!("{name}: its help shows no command"));
        }
        for command in commands.into_iter().filter(|command| *command != cli) {
            failures.push(format!("{name}: its help runs {command}, not {cli}"));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
