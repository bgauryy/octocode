//! What the CLI prints, by stream: JSON is indented for a terminal and one
//! compact line on a pipe; errors keep their whole message and one envelope;
//! a pipe-implied JSON error is also told to a person watching stderr.
//!
//! A terminal is a pseudo-terminal from `openpty`, given to the child as its
//! stdout or stderr. The terminal turns `\n` into `\r\n`; [`tty`] undoes it.

use crate::support::Workspace;
use octocode_test_support::json_fixture;
use serde_json::Value;
use std::process::Output;

fn stdout(output: &Output) -> &str {
    std::str::from_utf8(&output.stdout).expect("UTF-8 stdout")
}

fn stderr(output: &Output) -> &str {
    std::str::from_utf8(&output.stderr).expect("UTF-8 stderr")
}

/// The one compact JSON line a pipe gets, parsed back.
fn compact_line(text: &str) -> Value {
    let line = text.strip_suffix('\n').expect("newline-terminated");
    assert!(!line.contains('\n'), "one line: {text}");
    let value: Value = serde_json::from_str(line).expect("JSON line");
    assert_eq!(serde_json::to_string(&value).expect("compact"), line);
    value
}

/// A search hit in a fresh workspace: the query and its workspace.
fn search() -> (Workspace, &'static str) {
    let workspace = Workspace::new();
    workspace.write("notes.txt", "alpha needle omega\n");
    (
        workspace,
        r#"{"queries":[{"rgCommand":"rg -i needle notes.txt"}]}"#,
    )
}

/// Every JSON command answers a pipe with one compact line, as before.
#[test]
fn piped_json_is_one_compact_line() {
    let (workspace, query) = search();
    for args in [
        vec!["localSearch", query, "--json"],
        vec!["schema", "--json"],
        vec!["schema", "localSearch", "--view", "query", "--json"],
        vec!["config", "--json"],
        vec!["config", "home", "--json"],
        vec!["install", "--list", "--json"],
    ] {
        let output = workspace.cli().args(&args).output().expect("run");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{args:?}: {}",
            stderr(&output)
        );
        compact_line(stdout(&output));
    }
}

#[test]
fn typed_context_controls_terminal_numbering_without_losing_source() {
    let workspace = Workspace::new();
    workspace.write("notes.txt", "alpha\nneedle here\nomega\n");
    let query = json_fixture(
        r#"{
            "queries": [
                {"rgCommand": "rg -i -B 1 -A 1 needle"}
            ]
        }"#,
    );
    let output = workspace
        .cli()
        .args(["localSearch", &query.to_string()])
        .output()
        .expect("search");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "notes.txt\n1-alpha\n2:needle here\n3-omega\n"
    );
    let files = json_fixture(
        r#"{
            "queries": [{"rgCommand": "rg -i -l needle"}]
        }"#,
    );
    let output = workspace
        .cli()
        .args(["localSearch", &files.to_string()])
        .output()
        .expect("files");
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(stdout(&output), "notes.txt\n");
}

#[test]
fn terminal_cursor_commands_execute_in_a_later_process() {
    let workspace = Workspace::new();
    for index in 0..12 {
        workspace.write(
            &format!("src/f{index:02}.txt"),
            "it's a needle\n".repeat(30),
        );
    }
    let input = json_fixture(
        r#"{
            "queries": [{"rgCommand": "rg -i needle src"}],
            "responseChars": 1800
        }"#,
    );
    // Persistent storage starts a warm server: the fixture owns its socket
    // namespace and stops it when the test ends.
    let persistent = workspace.persistent_cli();
    let output = persistent
        .cli()
        .args(["localSearch", &input.to_string()])
        .output()
        .expect("search");
    assert!(output.status.success(), "{}", stderr(&output));
    // The continuation is on stdout, after the hits it continues.
    let commands: Vec<_> = stdout(&output)
        .lines()
        .filter_map(|line| {
            let (_, call) = line.split_once("octocode-mcp localSearch ")?;
            let input = call.strip_prefix('\'')?.strip_suffix('\'')?;
            serde_json::from_str::<Value>(&input.replace(r"'\''", "'")).ok()
        })
        .collect();
    assert!(!commands.is_empty(), "{}", stdout(&output));
    for input in commands {
        assert_eq!(input.as_object().expect("cursor input").len(), 1);
        assert!(input["cursor"].is_string());
        let resumed = persistent
            .cli()
            .args(["localSearch", &input.to_string(), "--json"])
            .output()
            .expect("resume");
        assert!(resumed.status.success(), "{}", stdout(&resumed));
        let body = compact_line(stdout(&resumed));
        assert!(body["results"].is_array());
    }
}

/// The command a text page prints for `label` (`next`), parsed back
/// to its JSON input.
fn printed_call(text: &str, label: &str) -> Value {
    let line = text
        .lines()
        .find(|line| line.starts_with(&format!("# {label}: ")))
        .unwrap_or_else(|| panic!("{label} in {text}"));
    let (_, call) = line
        .split_once("octocode-mcp localSearch ")
        .expect("command");
    let input = call
        .strip_prefix('\'')
        .and_then(|call| call.strip_suffix('\''))
        .expect("quoted input");
    serde_json::from_str(&input.replace(r"'\''", "'")).expect("JSON input")
}

/// A response size that cuts the six hits of the fixture into several pages,
/// one hit each.
const PAGE_CHARS: u32 = 200;

/// A continuation page prints exactly as a first page does: the request its
/// cursor continues decides the line format, with context lines or without,
/// counters on stderr.
#[test]
fn a_continuation_page_prints_in_its_first_pages_line_format() {
    let workspace = Workspace::new();
    let source: String = (1..=6)
        .map(|n| format!("before {n}\nneedle {n}\n"))
        .collect();
    workspace.write("src/notes.txt", &source);
    // Persistent storage starts a warm server: the fixture owns its socket
    // namespace and stops it when the test ends.
    let persistent = workspace.persistent_cli();
    let page = |input: &Value| {
        let output = persistent
            .cli()
            .args(["localSearch", &input.to_string()])
            .output()
            .expect("search");
        assert!(output.status.success(), "{}", stdout(&output));
        (stdout(&output).to_owned(), stderr(&output).to_owned())
    };
    for (flags, expected) in [
        ("", "4:needle 2\n"),
        ("-B 1 -A 0 ", "3-before 2\n4:needle 2\n"),
    ] {
        let row = serde_json::json!({"rgCommand": format!("rg -i {flags}needle src")});
        let (first, first_notes) =
            page(&serde_json::json!({"queries":[row], "responseChars": PAGE_CHARS}));
        assert!(first.contains("2:needle 1\n"), "{first}");
        // A page 1 that stopped early states no totals (design-l13: counts are
        // absent while more pages remain); the counters it does state are scanned.
        assert!(!first_notes.contains("matchCount"), "{first_notes}");
        assert!(first_notes.contains("# filesScanned"), "{first_notes}");
        let (second, second_notes) = page(&printed_call(&first, "next"));
        assert!(second.starts_with("src/notes.txt"), "{second}");
        assert!(second.contains(expected), "{second}");
        assert!(second.contains("\n# pagination: "), "{second}");
        assert!(second.contains("\n# next: "), "{second}");
        assert!(
            !second.contains("value:") && !second.contains("matchCount"),
            "{second}"
        );
        assert!(!second_notes.contains("matchCount"), "{second_notes}");
        assert!(second_notes.contains("# filesScanned"), "{second_notes}");
    }
}

/// `--all-pages` from a cursor prints the rows it joins in the line format
/// of the request the cursor continues, as a plain cursor page does: a
/// bare cursor names no request, the runtime names it.
#[test]
fn all_pages_from_a_cursor_prints_in_its_requests_line_format() {
    let workspace = Workspace::new();
    for name in ["a", "b", "c"] {
        workspace.write(
            &format!("src/{name}.txt"),
            format!("needle {name}1\nother\nneedle {name}2\n"),
        );
    }
    let persistent = workspace.persistent_cli();
    let first = persistent
        .cli()
        .args([
            "localSearch",
            r#"{"queries":[{"rgCommand":"rg needle src/a.txt"},{"rgCommand":"rg needle src/b.txt"},{"rgCommand":"rg needle src/c.txt"}],"responseChars":300}"#,
            "--json",
        ])
        .output()
        .expect("first page");
    assert!(first.status.success(), "{}", stdout(&first));
    let first = compact_line(stdout(&first));
    let next = first["next"]["input"].to_string();
    assert!(first["next"]["input"]["cursor"].is_string(), "{first}");
    let read = |json: bool| {
        let mut args = vec!["localSearch", next.as_str(), "--all-pages"];
        if json {
            args.push("--json");
        }
        let output = persistent.cli().args(args).output().expect("all pages");
        assert!(output.status.success(), "{}", stdout(&output));
        stdout(&output).to_owned()
    };
    let joined = compact_line(&read(true));
    let text = read(false);
    let rows = joined["results"].as_array().expect("rows");
    assert!(!rows.is_empty(), "{joined}");
    // Every hit the walk joined prints as its `line:text`.
    let mut hits = 0;
    for row in rows {
        for file in row["data"]["files"].as_array().expect("files") {
            for hit in file["matches"].as_array().expect("matches") {
                let printed = match hit {
                    Value::String(hit) => hit.clone(),
                    hit => format!("{}:{}", hit["line"], hit["value"].as_str().expect("value")),
                };
                assert!(text.contains(&printed), "{printed}:\n{text}");
                hits += 1;
            }
        }
    }
    assert!(hits > 0, "{joined}");
    assert!(
        !text.contains("matches[]") && !text.contains("value"),
        "{text}"
    );
}

/// A walk may start at any cursor a reply handed out, one inside a row split
/// into `rowPart` pieces included: it joins the row from that piece on,
/// exactly as the walk from page 1 joins it from the piece before, and says
/// that the pieces before it were not read in this walk.
#[test]
fn all_pages_from_a_cursor_inside_a_split_row_joins_it_from_there() {
    let workspace = Workspace::new();
    let line = (0..900).map(|n| format!("{n:04}")).collect::<String>();
    workspace.write("long.txt", format!("{line}\n"));
    let persistent = workspace.persistent_cli();
    let run = |args: &[&str]| {
        let output = persistent.cli().args(args).output().expect("localFetch");
        assert!(output.status.success(), "{args:?}: {}", stdout(&output));
        stdout(&output).to_owned()
    };
    let request = r#"{"queries":[{"path":"long.txt"}],"responseChars":500}"#;
    let first = compact_line(&run(&["localFetch", request, "--json"]));
    let opened = &first["results"][0];
    let of = opened["rowPart"]["of"].as_u64().expect("a split row");
    assert_eq!(opened["rowPart"]["part"], 1, "{first}");
    assert!(of > 2, "{first}");
    let cursor = first["next"]["input"].to_string();
    let whole = compact_line(&run(&["localFetch", request, "--all-pages", "--json"]));
    let rest = compact_line(&run(&["localFetch", &cursor, "--all-pages", "--json"]));
    let [row] = rest["results"].as_array().expect("rows").as_slice() else {
        panic!("one joined row: {rest}");
    };
    // The pieces from the cursor's on, joined once: the whole row's text
    // past what page 1 held.
    let text = |row: &Value| row["data"]["content"].as_str().expect("content").to_owned();
    assert_eq!(
        format!("{}{}", text(opened), text(row)),
        text(&whole["results"][0]),
        "{rest}"
    );
    // It says where it starts, and that the pieces before were not read.
    assert_eq!(row["rowPart"]["part"], 2, "{rest}");
    assert_eq!(row["rowPart"]["of"], of, "{rest}");
    let said = rest["warnings"].to_string();
    assert!(
        said.contains("results[0]") && said.contains("not read"),
        "{rest}"
    );
    // The text walk prints it as one row.
    let printed = run(&["localFetch", &cursor, "--all-pages"]);
    assert!(printed.contains(&text(row)[..40]), "{printed}");
}

/// A call the runtime rejects before it runs states its outcome on stdout as
/// a failed row does: its fields, then `# status: error`. Stderr holds only
/// `# ` notes, and the exit code is the rejection's.
#[test]
fn a_rejected_call_states_its_outcome_on_stdout() {
    let workspace = Workspace::new();
    let output = workspace
        .cli()
        .args([
            "localSearch",
            r#"{"queries":[{"rgCommand":"rg x","matchStrin":["x"]}]}"#,
        ])
        .output()
        .expect("rejected");
    assert_eq!(output.status.code(), Some(2));
    let text = stdout(&output);
    assert!(
        text.starts_with("errorCode: invalidInput\nerror: Unknown field 'matchStrin'"),
        "{text}"
    );
    assert!(text.ends_with("# status: error\n"), "{text}");
    for note in stderr(&output).lines() {
        assert!(note.starts_with("# "), "an unprefixed stderr line: {note}");
    }
}

#[test]
fn tool_flags_are_rejected_instead_of_becoming_query_aliases() {
    let workspace = Workspace::new();
    for args in [
        vec!["localSearch", "needle", "."],
        vec!["localSearch", "--path", "."],
        vec!["localSearch", "--wholeWord", "false"],
    ] {
        let output = workspace.cli().args(args).output().expect("run");
        assert_eq!(output.status.code(), Some(2));
    }
}

/// `skill --json` answers a pipe like every other JSON command.
#[test]
fn piped_skill_json_is_one_compact_line() {
    let workspace = Workspace::new();
    let output = workspace
        .cli()
        .env("PATH", workspace.home.join("no-executables"))
        .args(["skill", "list", "--json"])
        .output()
        .expect("skill list");
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let catalog = compact_line(stdout(&output));
    assert!(catalog["skills"].is_array(), "{catalog}");
}

/// A skill error is the `{error, errorCode, errorClass}` envelope every command uses.
#[test]
fn skill_errors_use_the_common_envelope() {
    let workspace = Workspace::new();
    let output = workspace
        .cli()
        .env("PATH", workspace.home.join("no-executables"))
        .args(["skill", "info", "no-such-skill", "--json"])
        .output()
        .expect("skill info");
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let envelope = compact_line(stdout(&output));
    let keys: Vec<&str> = envelope
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["error", "errorCode", "errorClass"], "{envelope}");
    assert_eq!(envelope["errorCode"], "invalidInput");
    assert_eq!(envelope["errorClass"], "correctInput");
    assert!(
        envelope["error"]
            .as_str()
            .is_some_and(|error| error.contains("no-such-skill")),
        "{envelope}"
    );
}

/// A JSON argument error keeps every line clap wrote: the error line and
/// its did-you-mean tip are `error`, the rest (possible values, usage) are
/// `details`.
#[test]
fn json_argument_errors_keep_the_whole_clap_message() {
    let workspace = Workspace::new();
    let output = workspace
        .cli()
        .args(["schema", "localSearch", "--view", "notAView", "--json"])
        .output()
        .expect("schema view");
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).is_empty(), "{}", stderr(&output));
    let envelope = compact_line(stdout(&output));
    assert_eq!(envelope["errorCode"], "invalidInput");
    assert_eq!(
        envelope["error"],
        "invalid value 'notAView' for '--view <VIEW>'"
    );
    let details: Vec<&str> = envelope["details"]
        .as_array()
        .expect("details")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        details
            .iter()
            .any(|line| line.starts_with("[possible values: query, ")),
        "{envelope}"
    );
    assert!(
        details.iter().any(|line| line.contains("--help")),
        "{envelope}"
    );

    let mistyped = workspace
        .cli()
        .args(["localSerch", "--json"])
        .output()
        .expect("mistyped tool");
    let envelope = compact_line(stdout(&mistyped));
    let error = envelope["error"].as_str().expect("error");
    assert!(
        error.starts_with("unrecognized subcommand 'localSerch'; tip: ")
            && error.contains("'localSearch'"),
        "{envelope}"
    );
    let details = envelope["details"].to_string();
    assert!(details.contains("Usage: octocode-mcp "), "{envelope}");
    assert!(details.contains("--help"), "{envelope}");
}

/// A served call is its `tool` and `input`: JSON states no `kind` on any
/// call, and text still prints each call by the channel that holds it, a
/// `related[]` lead as a stderr note and never as a stdout continuation.
#[test]
fn served_calls_state_no_kind_and_text_prints_leads_by_their_channel() {
    let workspace = Workspace::new();
    workspace.write("src/a.txt", "needle\n");
    let input = r#"{"queries":[{"rgCommand":"rg -i needle src/missing"}]}"#;
    let json = workspace
        .cli()
        .args(["localSearch", input, "--json"])
        .output()
        .expect("json");
    let body = compact_line(stdout(&json));
    fn kinds(value: &Value, found: &mut Vec<Value>) {
        match value {
            Value::Object(fields) => {
                if fields.contains_key("tool") && fields.contains_key("kind") {
                    found.push(value.clone());
                }
                fields.values().for_each(|child| kinds(child, found));
            }
            Value::Array(items) => items.iter().for_each(|child| kinds(child, found)),
            _ => {}
        }
    }
    let mut stated = Vec::new();
    kinds(&body, &mut stated);
    assert!(stated.is_empty(), "{body}");
    let lead = &body["results"][0]["data"]["related"][0];
    assert_eq!(lead["tool"], "structureSearch", "{body}");
    assert!(lead["input"]["queries"].is_array(), "{body}");

    let text = workspace
        .cli()
        .args(["localSearch", input])
        .output()
        .expect("text");
    let notes = stderr(&text);
    let printed = notes
        .lines()
        .find_map(|line| line.strip_prefix("# related[0]: octocode-mcp structureSearch "))
        .unwrap_or_else(|| panic!("a related[0] lead note: {notes}"));
    let printed: Value = serde_json::from_str(
        &printed
            .strip_prefix('\'')
            .and_then(|call| call.strip_suffix('\''))
            .expect("quoted input")
            .replace(r"'\''", "'"),
    )
    .expect("JSON input");
    assert_eq!(printed, lead["input"]);
    assert!(!stdout(&text).contains("related[0]"), "{}", stdout(&text));
}

#[cfg(unix)]
mod terminal;
