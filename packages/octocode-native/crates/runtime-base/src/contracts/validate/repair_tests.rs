//! Each likely misuse shape an agent sends gets one error line that says
//! how to send it instead. The cases are the shapes seen in the field and
//! their near relatives; each asserts the whole first line, so a vaguer
//! message fails here.
use crate::contracts::{ContractValidationError, format_input_error, prepare_rows};
use octocode_test_support::json_fixture;
use serde_json::{Value, json};

/// The first error line `tool` answers `input` with.
fn first_line(tool: &str, input: Value) -> String {
    let rows = match prepare_rows(tool, input) {
        Err(error) => {
            return format_input_error(tool, &error, &serde_json::Value::Null)["error"]
                .as_str()
                .unwrap()
                .into();
        }
        Ok(rows) => rows,
    };
    let error = rows
        .into_iter()
        .find_map(Result::err)
        .expect("the input is rejected");
    format_input_error(tool, &error, &serde_json::Value::Null)["error"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn every_misuse_shape_gets_a_one_line_repair() {
    let cases = [
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.ts", "matchString": "x"}]}"#),
            r#"queries.0.matchString: Expected a JSON array; send ["x"], not "x""#,
        ),
        (
            "localSearch",
            json_fixture(r#"{"queries": [{"path": "src", "matchString": ["x"]}]}"#),
            r#"queries.0: localSearch takes its whole query as one command, rgCommand: send {"rgCommand":"rg x src"}."#,
        ),
        (
            "ghSearchCode",
            json_fixture(r#"{"queries": [{"owner": "o", "keywords": "retry"}]}"#),
            r#"queries.0.keywords: Expected a JSON array; send ["retry"], not "retry""#,
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.ts", "matchString": "[\"x\"]"}]}"#),
            "queries.0.matchString: Expected a JSON array; send the JSON value itself, not a string holding it",
        ),
        (
            "localFetch",
            json_fixture(r#"{"query": {"path": "README.md"}}"#),
            r#"Unknown request field 'query': fresh calls send {"queries":[...]}; continuations send {"cursor":"..."} alone."#,
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": 5}"#),
            r#"queries: queries must be an array of query objects; send "queries":[{…}], not "queries":5"#,
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.ts", "match_string": ["x"]}]}"#),
            "Unknown field 'match_string' in queries[0]; use 'matchString'.",
        ),
        // A field beside a command is unknown as on every tool, near misses
        // named.
        (
            "localSearch",
            json_fixture(r#"{"queries": [{"rgCommand": "rg x", "serchText": "x"}]}"#),
            "Unknown field 'serchText' in queries[0]. Allowed fields: rgCommand, minify.",
        ),
        (
            "localSearch",
            json_fixture(r#"{"queries": [{"rgCommand": "rg x", "minfy": true}]}"#),
            "Unknown field 'minfy' in queries[0]; use 'minify'.",
        ),
        (
            "localSearch",
            json_fixture(r#"{"queries": [{"rgcommand": "rg x src", "rgCommand": "rg x"}]}"#),
            "Unknown field 'rgcommand' in queries[0]; use 'rgCommand'.",
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.ts", "matchstring": ["x"]}]}"#),
            "Unknown field 'matchstring' in queries[0]; use 'matchString'.",
        ),
        (
            "ghSearchHistory",
            json_fixture(
                r#"{
                    "queries": [
                        {
                            "operation": "issue",
                            "owner": "o",
                            "repo": "r",
                            "keywords": ["x"],
                            "filters": {"commentCount": {"min": 1}}
                        }
                    ]
                }"#,
            ),
            "Unknown field 'commentCount' in queries[0].filters; use 'commentsCount'.",
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": ["a.ts", "b.ts"]}]}"#),
            "queries.0.path: Expected string, not an array; send one value, and each other value in its own query row",
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": 5}]}"#),
            r#"queries.0.path: Expected string; send "5", not 5"#,
        ),
        (
            // A boolean is a switch: its quoted form is no value the field means.
            "localFetch",
            json_fixture(r#"{"queries": [{"path": true}]}"#),
            "queries.0.path: Expected string, not a boolean",
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.ts", "ranges": "1-2"}]}"#),
            "queries.0.ranges: Expected a JSON array of {endLine, startLine}",
        ),
        (
            "localFetch",
            json_fixture(
                r#"{
                    "queries": [{"path": "a.ts", "matchString": ["x"], "contextLines": 3}]
                }"#,
            ),
            r#"queries.0.contextLines: Expected object {after, before}; 3 is the value of one field: send {"<field>":3} with <field> one of after, before"#,
        ),
        (
            "structureSearch",
            json_fixture(r#"{"queries": [{"operation": "files", "sort": "bytes"}]}"#),
            r#"queries.0.sort: Expected object {by: traversal|modifiedAt|bytes|totalLines|name|path, order: asc|desc}; send {"by":"bytes"}"#,
        ),
        (
            "localFetch",
            json_fixture(
                r#"{
                    "queries": [
                        {"path": "a"},
                        {"path": "a"},
                        {"path": "a"},
                        {"path": "a"},
                        {"path": "a"},
                        {"path": "a"}
                    ]
                }"#,
            ),
            "queries: Value length 6 exceeds the maximum of 5; send the other rows in another call",
        ),
        (
            "localSearch",
            json_fixture(r#"{"queries": [{"cursor": "issued"}]}"#),
            r#"'cursor' is a whole request, not a query field: send {"cursor":"…"} alone, as the reply's next gives it, without queries."#,
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.ts", "responseChars": 100}]}"#),
            "'responseChars' is a request field: put it beside queries, not in queries[0].",
        ),
        (
            "localSearch",
            json_fixture(
                r#"{
                    "queries": [{"path": ".", "matchString": ["x"], "scanOffset": 2}]
                }"#,
            ),
            "queries.0.scanOffset: scanOffset is private progress; copy the issued cursor from next.*.",
        ),
        (
            "localFetch",
            json_fixture(r#"{"queries": [{"path": "a.ts", "snapshot": "s"}]}"#),
            "queries.0.snapshot: snapshot is private progress; copy the issued cursor from next.*.",
        ),
        (
            // A form-specific field names the selector that admits it, not the
            // field's own value in every form that also pins it.
            "lspSearch",
            json_fixture(
                r#"{
                    "queries": [
                        {
                            "operation": "callers",
                            "path": "a.rs",
                            "symbolName": "f",
                            "line": 1,
                            "view": "files"
                        }
                    ]
                }"#,
            ),
            r#"'view' is not allowed in this form of queries[0]; it requires operation one of "definition", "typeDefinition", "implementation", "references", or drop it."#,
        ),
        (
            "localFetch",
            json_fixture(r#"{"cursor": "issued", "queries": [{"path": "a.ts"}]}"#),
            r#"Resume the request with cursor alone. Copy {"cursor":"…"} from next. Omit 'queries'."#,
        ),
        (
            // A cursor no reply issued, beside rows: never "unknown field
            // 'cursor'" with cursor among the allowed fields.
            "localFetch",
            json_fixture(r#"{"cursor": 5, "queries": [{"path": "a.ts"}]}"#),
            r#"'cursor' is not allowed beside queries: omit it to run them, or send {"cursor":"…"} from next alone."#,
        ),
        (
            // The tool that bills repairs nothing, so an empty cursor stays.
            "clasify",
            json_fixture(
                r#"{
                    "cursor": "",
                    "queries": [{"operation": "models"}]
                }"#,
            ),
            r#"'cursor' is not allowed beside queries: omit it to run them, or send {"cursor":"…"} from next alone."#,
        ),
        (
            // A row that is wrong beside the cursor: the cursor rule leads.
            "ghSearchRepo",
            json_fixture(
                r#"{
                    "cursor": "issued",
                    "queries": [{"sort": {"by": "stars", "order": "desc"}}]
                }"#,
            ),
            r#"Resume the request with cursor alone. Copy {"cursor":"…"} from next. Omit 'queries'."#,
        ),
        (
            // A former sort value names the value it is now, in any spelling.
            "ghSearchRepo",
            json_fixture(
                r#"{
                    "queries": [
                        {
                            "operation": "search",
                            "keywords": ["x"],
                            "sort": {"by": "best-match", "order": "desc"}
                        }
                    ]
                }"#,
            ),
            r#"queries.0.sort.by: Value "best-match" is outside the allowed enum; use "relevance"; allowed: relevance, stars, forks, helpWantedIssueCount, pushedAt"#,
        ),
        (
            "ghSearchRepo",
            json_fixture(
                r#"{
                    "queries": [
                        {
                            "operation": "search",
                            "keywords": ["x"],
                            "sort": {"by": "forkCount", "order": "desc"}
                        }
                    ]
                }"#,
            ),
            r#"queries.0.sort.by: Value "forkCount" is outside the allowed enum; use "forks"; allowed: relevance, stars, forks, helpWantedIssueCount, pushedAt"#,
        ),
        (
            // A cursor keeps the page size it was issued with.
            "localSearch",
            json_fixture(r#"{"cursor": "issued", "responseChars": 900}"#),
            r#"'responseChars' is not allowed beside cursor: send {"cursor":"…"} alone, as the reply's next gives it; 'responseChars' requires queries, in a new request."#,
        ),
        (
            "localFetch",
            json_fixture(
                r#"{
                    "queries": [
                        {
                            "path": "a.ts",
                            "ranges": [{"startLine": "1", "endLine": 2}]
                        }
                    ]
                }"#,
            ),
            r#"queries.0.ranges.0.startLine: Expected number; send 1, not "1""#,
        ),
        (
            // A form that needs the row's own ecosystem changed as well as its
            // operation adds nothing to the form that needs the operation only.
            "artifactSearch",
            json_fixture(
                r#"{
                    "queries": [
                        {
                            "operation": "resolve",
                            "ecosystem": "npm",
                            "packageName": "express",
                            "keywords": ["x"]
                        }
                    ]
                }"#,
            ),
            r#"'keywords' is not allowed in this form of queries[0]; it requires operation:"search", or drop it."#,
        ),
    ];
    let failures: Vec<String> = cases
        .into_iter()
        .filter_map(|(tool, input, expected)| {
            let actual = first_line(tool, input.clone());
            (actual != expected)
                .then(|| format!("{tool} {input}\n  want: {expected}\n  got:  {actual}"))
        })
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// `filters.owner` is not the query's `owner`, which some operations
/// require: no operation admits it inside filters, so the refusal names no
/// operation switch.
#[test]
fn a_nested_field_named_like_a_query_field_is_not_blamed_on_the_operation() {
    let line = first_line(
        "ghSearchRepo",
        json_fixture(
            r#"{"queries": [{"operation": "search", "keywords": ["tokio"], "filters": {"owner": "tokio-rs"}}]}"#,
        ),
    );
    assert!(line.contains("owner"), "{line}");
    assert!(!line.contains("requires operation"), "{line}");
}

#[test]
fn a_far_unknown_field_lists_the_allowed_fields_instead_of_guessing() {
    let line = first_line(
        "localFetch",
        json_fixture(r#"{"queries": [{"path": "a.ts", "somethingElse": true}]}"#),
    );
    assert!(
        line.starts_with("Unknown field 'somethingElse' in queries[0]. Allowed fields: "),
        "{line}"
    );
}

/// A near-miss ecosystem names the one value it means, from the contract's own
/// enum and purl types: no alias is written here.
#[test]
fn a_near_miss_ecosystem_names_the_one_it_means() {
    let wrong = |ecosystem: &str| {
        first_line(
            "securityCheck",
            json!({"queries":[{"operation":"package","ecosystem":ecosystem,"packageName":"time"}]}),
        )
    };
    for (sent, meant) in [("NPM", "npm"), ("rocky", "Rocky Linux")] {
        let line = wrong(sent);
        assert!(line.contains(&format!("use \"{meant}\"")), "{sent}: {line}");
    }
    let contract = crate::contracts::security::security_contract().expect("security block");
    // OSV's own name of a registry names the word the input takes for it.
    let renamed = contract
        .ecosystems
        .osv_names
        .iter()
        .filter(|(input, osv)| input != osv)
        .collect::<Vec<_>>();
    assert!(
        !renamed.is_empty(),
        "some registry is spelled otherwise by OSV"
    );
    for (input, osv) in renamed {
        let line = wrong(osv);
        assert!(line.contains(&format!("use \"{input}\"")), "{osv}: {line}");
    }
    // A purl type that names one ecosystem names it.
    let single = contract
        .ecosystems
        .purl_types
        .iter()
        .filter(|(kind, named)| named.len() == 1 && named[0] != **kind)
        .collect::<Vec<_>>();
    assert!(!single.is_empty(), "some purl type names one ecosystem");
    for (kind, named) in single {
        let line = wrong(kind);
        assert!(
            line.contains(&format!("use \"{}\"", named[0])),
            "{kind}: {line}"
        );
    }
}

/// `deb`, `apk` and `rpm` are purl types, not typos of another ecosystem: each
/// names every ecosystem the contract's purl table lists for it, never `npm`.
#[test]
fn a_distribution_purl_type_names_each_ecosystem_the_contract_lists() {
    let contract = crate::contracts::security::security_contract().expect("security block");
    for purl_type in ["deb", "apk", "rpm"] {
        let ecosystems = &contract.ecosystems.purl_types[purl_type];
        assert!(ecosystems.len() > 1, "{purl_type}");
        let line = first_line(
            "securityCheck",
            json!({"queries":[{"operation":"package","ecosystem":purl_type,"packageName":"bash"}]}),
        );
        let head = ecosystems[..ecosystems.len() - 1]
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let want = format!("use {head} or \"{}\"; ", ecosystems.last().unwrap());
        assert!(line.contains(&want), "{purl_type}: {line}");
    }
}

/// An structureSearch rule sent as a string, or holding only a key rules do not
/// take, reads the error of what was sent: the type, or the unknown key with
/// the keys a rule takes. Neither reads a relation or matcher rule of a
/// shape it never had.
#[test]
fn a_misshapen_ast_rule_names_its_own_fault() {
    let row = |rule: Value| json!({"queries":[{"operation":"match","path":".","rule":rule}]});
    let string = first_line("structureSearch", row(json!("errorMessage($E)")));
    assert_eq!(
        string,
        r#"queries.0.rule: Expected object {all, any, field, follows, has, inside, kind, not, nthChild, pattern, precedes, range, regex, stopBy}; "errorMessage($E)" is the value of one field: send {"<field>":"errorMessage($E)"} with <field> one of field, kind, pattern, regex"#
    );
    let allowed = "Allowed fields: all, any, field, follows, has, inside, kind, not, nthChild, pattern, precedes, range, regex, stopBy.";
    for rule in [
        json_fixture(r#"{"contains": {"kind": "identifier"}}"#),
        json_fixture(
            r#"{
                "kind": "call_expression",
                "contains": {"kind": "identifier"}
            }"#,
        ),
    ] {
        assert_eq!(
            first_line("structureSearch", row(rule)),
            format!("Unknown field 'contains' in queries[0].rule. {allowed}")
        );
    }
    // A rule of the right shape without a matcher still reads its guidance.
    assert_eq!(
        first_line("structureSearch", row(json!({}))),
        "queries.0.rule: rule must contain at least one matcher"
    );
}

/// A validation error shown as text states its issues: a caller that embeds
/// it (a tool validating a derived query) passes on the correction, never a
/// count of issues.
#[test]
fn a_validation_error_shown_as_text_states_its_issues() {
    let error = crate::contracts::validate_query(
        "artifactSearch",
        json_fixture(
            r#"{
                "operation": "resolve",
                "ecosystem": "npm",
                "packageName": "ws@8.5.0"
            }"#,
        ),
    )
    .expect_err("a version in the name is refused");
    let shown = error.to_string();
    assert!(
        shown.contains("packageName") && shown.contains("version is separate"),
        "{shown}"
    );
    assert!(!shown.contains("issue(s)"), "{shown}");
    let two = ContractValidationError {
        issues: vec![
            super::issue("probe.a", vec!["a".into(), "0".into()], "first")
                .issues
                .remove(0),
            super::issue("probe.b", vec![], "second").issues.remove(0),
        ],
    };
    assert_eq!(two.to_string(), "a.0: first; second");
}

/// Every tool's rejected call ends with what repairs it when the cause is
/// not enough: one request the tool accepts, once. The command that prints
/// the schema is the CLI's to add (an MCP client holds the schema already),
/// so the transport-neutral answer names none. The answer stays its causes
/// and that line, never the schema itself.
#[test]
fn a_rejected_call_names_an_accepted_example() {
    for tool in crate::id::ToolId::ALL {
        let tool = tool.as_str();
        let error = prepare_rows(tool, json_fixture(r#"{"queries": [{"noSuchField": 1}]}"#))
            .map(|rows| {
                rows.into_iter()
                    .find_map(Result::err)
                    .unwrap_or_else(|| panic!("{tool} rejects an unknown field"))
            })
            .unwrap_or_else(|error| error);
        let envelope = format_input_error(tool, &error, &serde_json::Value::Null);
        let details = envelope["details"].as_array().expect("details");
        let lines = details.iter().filter_map(Value::as_str).collect::<Vec<_>>();
        let examples = lines
            .iter()
            .filter_map(|line| line.strip_prefix("Example: "))
            .collect::<Vec<_>>();
        let [example] = examples.as_slice() else {
            panic!("{tool}: one example, got {lines:?}");
        };
        let example: Value = serde_json::from_str(example).expect("the example is a request");
        crate::contracts::validate(tool, example.clone())
            .unwrap_or_else(|error| panic!("{tool}: its example {example} is rejected: {error}"));
        assert!(
            lines
                .last()
                .is_some_and(|line| line.starts_with("Example: ")),
            "{tool}: {lines:?}"
        );
        assert!(
            !envelope.to_string().contains("octocode-mcp schema"),
            "{tool}: no CLI command in a transport-neutral answer: {envelope}"
        );
        assert!(
            !envelope["error"]
                .as_str()
                .expect("cause")
                .starts_with("Example"),
            "{tool}: the cause leads: {envelope}"
        );
        assert!(
            !envelope.to_string().contains("\"properties\""),
            "{tool}: the answer is not the schema: {envelope}"
        );
    }
    // A name that is no tool has no example to offer.
    let unknown = format_input_error(
        "noSuchTool",
        &ContractValidationError { issues: vec![] },
        &serde_json::Value::Null,
    );
    assert!(unknown.get("details").is_none(), "{unknown}");
}

/// The example beside a rejected row is of the operation that row sent, not
/// of the tool's first form: a `compare` row with a wrong section is shown a
/// `compare` call.
#[test]
fn the_example_is_of_the_operation_the_row_sent() {
    let sent = json_fixture(
        r#"{
            "queries": [
                {
                    "operation": "compare",
                    "owner": "o",
                    "repo": "r",
                    "baseRef": "v1",
                    "headRef": "v2",
                    "sections": ["bogus"]
                }
            ]
        }"#,
    );
    let error = prepare_rows("ghGetHistoryItem", sent.clone())
        .map(|rows| rows.into_iter().find_map(Result::err).expect("rejected"))
        .unwrap_or_else(|error| error);
    let example = |sent: &Value| {
        format_input_error("ghGetHistoryItem", &error, sent)["details"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find_map(|line| line.strip_prefix("Example: "))
            .map(|example| serde_json::from_str::<Value>(example).expect("request"))
            .expect("an example")
    };
    assert_eq!(example(&sent)["queries"][0]["operation"], "compare");
    // Nothing sent to read: the first form's.
    assert_eq!(
        example(&Value::Null)["queries"][0]["operation"],
        "pullRequest"
    );
}

/// A refusal can name a repair without inventing a replacement request.
pub(super) fn assert_guidance(tool: &str, row: Value, expected: &[&str]) {
    let (_, lines) = answered(tool, &json!({"queries": [row]}));
    let text = lines.join("\n");
    assert!(
        !lines.iter().any(|line| line.starts_with("Example: ")),
        "{tool}: {row}: {text}"
    );
    for phrase in expected {
        assert!(
            text.contains(phrase),
            "{tool}: {row}: missing {phrase} in {text}"
        );
    }
}

#[test]
fn a_refused_owner_cannot_be_replaced_by_a_placeholder() {
    assert_guidance(
        "ghGetFileContent",
        json!({"owner":"a b","repo":"bat","path":"README.md"}),
        &["owner", "a b", "GitHub"],
    );
}

/// A value the input guard refused sits in a well-formed call: the cause
/// names the whole repair, so no unrelated example or schema pointer
/// follows it. Beside a shape issue the reference still comes.
#[test]
fn a_refused_value_is_its_own_repair_without_an_example() {
    let refused = super::issue(
        "security.credential",
        vec!["queries".into(), "0".into(), "matchString[]".into()],
        "Value looks like a credential and was not run",
    );
    let envelope = format_input_error("localSearch", &refused, &serde_json::Value::Null);
    assert!(envelope.get("details").is_none(), "{envelope}");

    let mut mixed = refused;
    mixed.issues.push(
        super::issue(
            "schema.type",
            vec!["queries".into(), "0".into(), "path".into()],
            "Expected a string",
        )
        .issues
        .remove(0),
    );
    let envelope = format_input_error("localSearch", &mixed, &serde_json::Value::Null);
    assert!(
        envelope["details"]
            .as_array()
            .is_some_and(|lines| lines.iter().any(|line| line
                .as_str()
                .is_some_and(|line| line.starts_with("Example: ")))),
        "{envelope}"
    );
}

/// The example beside a rejected row is of a form that takes every field the
/// row sent, among the forms of the operation it named: each form's own
/// example, sent with one unknown field, is shown an accepted request of a
/// form that takes all of its fields (a `source` row a `source` call, a
/// commit `path` row a commit `path` call), never just the operation's first
/// form.
#[test]
fn the_example_is_of_a_form_taking_every_field_the_row_sent() {
    let presentation = crate::contracts::cli_presentation().expect("presentation");
    let mut checked = 0;
    for entry in presentation["tools"].as_array().expect("tools") {
        let tool = entry["name"].as_str().expect("name");
        let variants = entry["views"]["variants"]["variants"]
            .as_array()
            .expect("variants");
        for variant in variants {
            let Some(example) = variant["example"].as_object() else {
                continue;
            };
            let mut row = example.clone();
            row.insert("noSuchField".into(), json!(1));
            let sent = json!({"queries": [row]});
            let error = match prepare_rows(tool, sent.clone()) {
                Err(error) => error,
                Ok(rows) => rows.into_iter().find_map(Result::err).expect("rejected"),
            };
            let shown = format_input_error(tool, &error, &sent)["details"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find_map(|line| line.strip_prefix("Example: "))
                .map(|line| serde_json::from_str::<Value>(line).expect("request"))
                .unwrap_or_else(|| panic!("{tool}: an example"));
            crate::contracts::validate(tool, shown.clone())
                .unwrap_or_else(|error| panic!("{tool}: {shown} is rejected: {error}"));
            let shown_fields = shown["queries"][0].as_object().expect("row");
            let takes_all = variants.iter().any(|form| {
                let takes = |field: &String| {
                    form["fields"]
                        .as_array()
                        .is_some_and(|fields| fields.iter().any(|known| known == field))
                };
                example.keys().all(takes) && shown_fields.keys().all(takes)
            });
            assert!(takes_all, "{tool}: {sent} was shown {shown}");
            checked += 1;
        }
    }
    assert!(checked > 0);
}

/// A tie between nearest names is no one guess: the error names the tied
/// fields only, not every field the object allows.
#[test]
fn a_tie_names_only_the_tied_fields() {
    let line = first_line(
        "ghSearchHistory",
        json_fixture(
            r#"{
                "queries": [
                    {
                        "operation": "pullRequest",
                        "owner": "o",
                        "repo": "r",
                        "filters": {"merged_": true}
                    }
                ]
            }"#,
        ),
    );
    assert_eq!(
        line,
        "Unknown field 'merged_' in queries[0].filters; use 'isMerged' or 'mergedAt'.",
    );
}

/// A field this tool lacks that a tool its description names declares is
/// that tool's: the error says which tool takes it.
#[test]
fn a_field_of_a_named_tool_says_which_tool_takes_it() {
    for (tool, row, owner) in [
        (
            "graphBuild",
            json_fixture(r#"{"path": ".", "operation": "stats"}"#),
            "graphQuery",
        ),
        (
            "graphQuery",
            json_fixture(r#"{"operation": "stats", "keep": 2}"#),
            "graphBuild",
        ),
    ] {
        let line = first_line(tool, json!({"queries":[row]}));
        // The owner is named among the tools that take the field (a
        // description may name more than one partner tool).
        let named = line
            .split_once("it belongs to ")
            .and_then(|(_, rest)| rest.split_once(", not "))
            .map_or("", |(tools, _)| tools);
        assert!(
            named.split(" or ").any(|name| name == owner),
            "{tool}: {line}"
        );
    }
}

#[test]
fn partner_suggestions_require_a_compatible_value() {
    for view in ["auto", "unknown-view"] {
        let (_, lines) = answered(
            "ghGetHistoryItem",
            &json!({"queries": [{
                "operation": "pullRequest", "owner": "o", "repo": "r", "number": 1, "view": view
            }]}),
        );
        let line = &lines[0];
        assert!(line.contains("sections"), "{line}");
        assert!(!line.contains("clasify"), "{line}");
        assert_eq!(line.contains("ghGetFileContent"), view == "auto", "{line}");
        if view == "unknown-view" {
            assert!(!line.contains("it belongs to"), "{line}");
        }
    }
}

/// A valid operation whose allowed `view` values differ from the sent one
/// is not the field at fault: the error names `view`, never the operation.
#[test]
fn a_view_the_operation_does_not_take_is_blamed_not_the_operation() {
    let (_, lines) = answered(
        "graphQuery",
        &json!({"queries": [{"operation": "stats", "path": ".", "view": "modules"}]}),
    );
    let text = lines.join("\n");
    assert!(!text.contains("operation: Value"), "{text}");
    assert!(!text.contains("target"), "{text}");
    assert!(text.contains("view"), "{text}");
}

/// The envelope `tool` answers `sent` with, read as the runtime reads it
/// (repaired, then validated), and its error and detail lines.
pub(super) fn answered(tool: &str, sent: &Value) -> (Value, Vec<String>) {
    // As sent: the readings that run and warn are `normalize`'s own tests; what
    // is left here is what validation still refuses.
    let error = match prepare_rows(tool, sent.clone()) {
        Err(error) => error,
        Ok(rows) => rows
            .into_iter()
            .find_map(Result::err)
            .unwrap_or_else(|| panic!("{tool} rejects {sent}")),
    };
    let envelope = format_input_error(tool, &error, sent);
    let lines = std::iter::once(&envelope["error"])
        .chain(envelope["details"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    (envelope, lines)
}

/// A call as the runtime reads it: normalized first (what runs and warns is
/// read, not refused), then validated. Returns the warnings the reading made,
/// the row normalization leaves, and the first refusal when one remains.
pub(super) fn read_as_runtime(tool: &str, sent: &Value) -> (Vec<String>, Value, Option<String>) {
    let (input, notes) = crate::contracts::normalized_input(tool, sent.clone());
    let refusal = match prepare_rows(tool, input.clone()) {
        Err(error) => Some(error),
        Ok(rows) => rows.into_iter().find_map(Result::err),
    }
    .map(|error| {
        let envelope = format_input_error(tool, &error, &input);
        envelope["error"].as_str().unwrap_or_default().to_owned()
    });
    (notes, input, refusal)
}

/// A field the row's operation does not use, and that cannot change which rows
/// come back, runs without it: the row normalizes,
/// says so, keeps every other field and then validates, where the strict
/// contract alone would refuse the call.
#[test]
fn a_dropped_field_normalizes_warns_keeps_the_row_and_validates() {
    for (tool, row, field) in [
        (
            "graphQuery",
            json!({"operation": "stats", "path": ".", "limit": 2}),
            "limit",
        ),
        (
            "ghStructure",
            json!({"operation": "refs", "owner": "a", "repo": "b", "sort": {"by": "path", "order": "desc"}}),
            "sort",
        ),
    ] {
        let sent = json!({"queries": [row.clone()]});
        // As sent the strict contract refuses; as the runtime reads it, it runs.
        let strict = prepare_rows(tool, sent.clone())
            .map(|rows| rows.into_iter().any(|row| row.is_err()))
            .unwrap_or(true);
        assert!(strict, "{tool}: strict validation refuses {sent}");
        let (notes, input, refusal) = read_as_runtime(tool, &sent);
        assert_eq!(refusal, None, "{tool}: {input}");
        assert!(
            notes
                .iter()
                .any(|note| note.contains(&format!("{field} dropped: "))),
            "{tool}: {notes:?}"
        );
        assert!(input["queries"][0].get(field).is_none(), "{tool}: {input}");
        for (key, value) in row.as_object().expect("row") {
            if key != field {
                assert_eq!(&input["queries"][0][key], value, "{tool} {key}");
            }
        }
    }
}

/// An anchored operation without `line` is admitted (native anchors at the
/// one declaration of `symbolName` in `path`); without `symbolName` it is
/// refused naming that field, never a guessed line.
#[test]
fn an_lsp_anchor_needs_a_name_and_not_a_line() {
    for operation in [
        "definition",
        "typeDefinition",
        "implementation",
        "references",
        "callers",
        "callees",
        "supertypes",
        "subtypes",
        "hover",
    ] {
        let by_name = json!({
            "queries": [{"operation": operation, "path": "src/runner.ts", "symbolName": "run"}]
        });
        crate::contracts::validate("lspSearch", by_name.clone())
            .unwrap_or_else(|error| panic!("{operation}: {by_name} is rejected: {error}"));
        let nameless = json!({
            "queries": [
                {"operation": "documentSymbols", "path": "src/runner.ts"},
                {"operation": operation, "path": "src/runner.ts"}
            ]
        });
        let (_, lines) = answered("lspSearch", &nameless);
        let text = lines.join("\n");
        assert!(text.contains("queries.1.symbolName"), "{operation}: {text}");
        assert!(!text.contains("queries.1.line"), "{operation}: {text}");
    }
}

/// The row of the example `tool` shows beside the rejected `row`, checked to
/// be a request the tool accepts.
pub(super) fn shown_example(tool: &str, row: Value) -> Value {
    let sent = json!({"queries": [row]});
    let (_, lines) = answered(tool, &sent);
    let shown = lines
        .iter()
        .find_map(|line| line.strip_prefix("Example: "))
        .map(|line| serde_json::from_str::<Value>(line).expect("request"))
        .unwrap_or_else(|| panic!("{tool}: an example in {lines:?}"));
    crate::contracts::validate(tool, shown.clone())
        .unwrap_or_else(|error| panic!("{tool}: {shown} is rejected: {error}"));
    shown["queries"][0].clone()
}

#[test]
fn clasify_question_repairs_keep_the_question_text_and_request() {
    let sent = json!({"queries":[
        {"operation":"evaluate","content":"Doubles its input.","preview":true,
         "questions":["Does it double?","Is zéro preserved?"],"maxRequests":1},
        {"operation":"evaluate","content":"Another task.","predicates":["Is it signed?"]}
    ]});
    let shown = example_of("clasify", &sent);
    let mut expected = json!({"queries":[sent["queries"][0].clone()]});
    expected["queries"][0]["questions"] = json!({
        "q1":{"type":"noul","instructions":"Does it double?"},
        "q2":{"type":"noul","instructions":"Is zéro preserved?"}
    });
    assert_eq!(shown, expected);
    super::validate("clasify", shown).expect("replay");
}

#[test]
fn clasify_question_repairs_keep_keys_and_never_drop_unreadable_items() {
    let typed = json!({"type":"noul","instructions":"Is it constant?"});
    let row = json!({"operation":"evaluate","content":"Doubles its input.","preview":true,
        "questions":{"first":"Does it double?","second":typed,
          "third":{"type":"noul","question":"Is it signed?"}}});
    let repaired = shown_example("clasify", row);
    assert_eq!(
        repaired["questions"]["first"]["instructions"],
        "Does it double?"
    );
    assert_eq!(repaired["questions"]["second"], typed);
    assert_eq!(
        repaired["questions"]["third"]["instructions"],
        "Is it signed?"
    );
    let (_, lines) = answered(
        "clasify",
        &json!({"queries":[{
            "operation":"evaluate","content":"Doubles its input.","questions":["Does it double?", 2]
        }]}),
    );
    assert!(
        !lines.iter().any(|line| line.starts_with("Example: ")),
        "{lines:?}"
    );
}

#[test]
fn history_repairs_keep_the_requested_filter_intent() {
    let row = json!({"operation":"pullRequest","owner":"cli","repo":"cli", "keywords":["fix"], "filters":{"state":"open", "isMerged":true, "author":"octocat", "baseRef":"main"}, "limit":7});
    let repaired = shown_example("ghSearchHistory", row.clone());
    let mut expected = row;
    expected["filters"]
        .as_object_mut()
        .unwrap()
        .shift_remove("state");
    assert_eq!(repaired, expected);

    let sent = json!({"queries":[{"operation":"issue","owner":"cli","repo":"cli", "filters":{"createdAt":{"to":"2025-01-01"}}}]});
    let (_, guidance) = answered("ghSearchHistory", &sent);
    assert!(guidance.iter().any(|line| line.contains("createdAt.to")));
    assert!(!guidance.iter().any(|line| line.starts_with("Example:")));
}

#[test]
fn a_merged_state_repair_with_another_invalid_field_offers_no_example() {
    let sent = json!({"queries":[{
        "operation":"pullRequest", "owner":"cli", "repo":"cli",
        "filters":{"state":"open", "isMerged":true}, "limit":-1
    }]});
    let (_, lines) = answered("ghSearchHistory", &sent);
    assert!(
        lines.iter().any(|line| line.contains("isMerged:true")),
        "{lines:?}"
    );
    assert!(lines.iter().any(|line| line.contains("limit")), "{lines:?}");
    assert!(
        !lines.iter().any(|line| line.starts_with("Example:")),
        "{lines:?}"
    );
}

/// The example beside a rejected row keeps the row's own value of each
/// field it shows that the row sent without an issue: a graphBuild of a
/// package with a misspelt field is shown a graphBuild of that package, not
/// of the whole workspace, and the misspelt field is shown under the name it
/// means with the value sent. A field at fault shows the example's value, an
/// unknown field no declared name stands for is left out, and an example
/// field the row did not send is shown only where the request needs it. The
/// example stays a request the tool accepts.
#[test]
fn the_example_keeps_the_rows_own_valid_values() {
    assert_eq!(
        shown_example(
            "graphBuild",
            json_fixture(r#"{"path": "packages/app", "refreshh": true}"#)
        ),
        json_fixture(r#"{"path": "packages/app", "refresh": true}"#)
    );
    assert_eq!(
        shown_example(
            "localFetch",
            json_fixture(
                r#"{"path": "a.rs", "ranges": [{"startLine": 3, "endLine": 4}], "bogus": 1}"#
            )
        ),
        json_fixture(r#"{"path": "a.rs", "ranges": [{"startLine": 3, "endLine": 4}]}"#)
    );
    let shown = shown_example(
        "securityCheck",
        json_fixture(r#"{"operation": "package", "ecosystem": "nmp", "packageName": "left-pad"}"#),
    );
    assert_eq!(
        (&shown["operation"], &shown["packageName"]),
        (&json!("package"), &json!("left-pad")),
        "{shown}"
    );
    assert!(
        shown["ecosystem"].is_string() && shown["ecosystem"] != "nmp",
        "{shown}"
    );
    assert!(shown.get("version").is_none(), "{shown}");
}

/// A row at fault as a whole (two forms mixed) names no field at fault: the
/// example still takes the row's own values wherever the request stays
/// valid, so it searches the caller's repository, never core's example
/// one, and keeps one of the mixed forms. A field-level fault keeps the
/// rule above: the field at fault shows the example's value.
#[test]
fn a_row_level_fault_is_shown_the_rows_own_repository() {
    let mixed = json_fixture(
        r#"{"operation": "commit", "owner": "tokio-rs", "repo": "axum",
            "keywords": ["router"], "path": "axum/src"}"#,
    );
    let shown = shown_example("ghSearchHistory", mixed);
    assert_eq!(
        (&shown["owner"], &shown["repo"], &shown["operation"]),
        (&json!("tokio-rs"), &json!("axum"), &json!("commit")),
        "{shown}"
    );
    assert!(
        shown.get("keywords").is_some() != shown.get("path").is_some(),
        "one form: {shown}"
    );
    let field_level = json_fixture(
        r#"{"operation": "commit", "owner": "tokio-rs", "repo": "axum",
            "keywords": ["router"], "bogus": 1}"#,
    );
    assert_eq!(
        shown_example("ghSearchHistory", field_level),
        json_fixture(
            r#"{"operation": "commit", "owner": "tokio-rs", "repo": "axum",
                "keywords": ["router"]}"#
        )
    );
}

/// A missing group needs caller input. A complete coordinate identifies
/// the Maven form even beside an unrelated bad field.
#[test]
fn a_tie_between_forms_picks_the_one_sharing_the_rows_values() {
    let mut row =
        json!({"operation": "resolve", "ecosystem": "maven", "packageName": "log4j-core"});
    assert_guidance(
        "artifactSearch",
        row.clone(),
        &["packageName", "log4j-core", "group:artifact"],
    );
    row["packageName"] = json!("org.apache.logging.log4j:log4j-core");
    row["noSuchField"] = json!(1);
    let shown = shown_example("artifactSearch", row.clone());
    for field in ["operation", "ecosystem", "packageName"] {
        assert_eq!(shown[field], row[field], "{shown} beside {row}");
    }
}

/// A required value the row lacks is shown as a visible placeholder (its
/// name in capitals), never core's example value, which reads as a real
/// name: an owner-only repository `get` is shown that owner and `REPO`.
#[test]
fn a_missing_required_value_is_a_placeholder_not_a_real_looking_name() {
    let shown = shown_example(
        "ghSearchRepo",
        json_fixture(r#"{"operation": "get", "owner": "tokio-rs"}"#),
    );
    assert_eq!(shown["owner"], "tokio-rs", "{shown}");
    assert_eq!(
        shown["repo"].as_str(),
        Some("repo".to_ascii_uppercase().as_str()),
        "{shown}"
    );
}

/// A cause two rules name is said once: an unknown field in one row and a
/// missing field in another list each line a single time.
#[test]
fn an_error_never_repeats_a_line() {
    let sent = json_fixture(
        r#"{"queries": [{"owner": "a", "repo": "b", "pths": ["x"]}, {"owner": "a"}]}"#,
    );
    let (_, lines) = answered("ghCloneRepo", &sent);
    let mut unique = lines.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), lines.len(), "{lines:?}");
}

/// `each` on a text `content` says once what it needs: an array to judge
/// item by item.
#[test]
fn each_on_text_content_states_its_one_reason() {
    let sent = json_fixture(
        r#"{"queries": [{"operation": "evaluate", "each": true, "content": "abc",
            "questions": {"x": {"type": "noul", "instructions": "is it x"}}}]}"#,
    );
    let (_, lines) = answered("clasify", &sent);
    let named = lines
        .iter()
        .filter(|line| line.contains("each:true on content judges each item"))
        .count();
    assert_eq!(named, 1, "{lines:?}");
}

/// A fault inside a nested query (an unknown structureSearch field in a
/// clasify `source.query`) leaves the rest of that value the row's own: the
/// example keeps the tool the row names, without the field at fault.
#[test]
fn a_nested_fault_keeps_the_rows_own_nested_value() {
    let shown = shown_example(
        "clasify",
        json_fixture(
            r#"{"operation": "evaluate",
                "questions": {"x": {"type": "noul", "instructions": "is it x"}},
                "source": {"tool": "structureSearch",
                    "query": {"operation": "tree", "path": ".", "bogusField": 1}}}"#,
        ),
    );
    assert_eq!(
        shown["source"],
        json_fixture(r#"{"tool": "structureSearch", "query": {"operation": "tree", "path": "."}}"#),
        "{shown}"
    );
}

/// A file source sent fields its reader selects lines with (`matchString`,
/// `contextLines`, `regexEngine`), which a clasify source refuses, is shown
/// the caller's own row with only those fields removed: its file (owner,
/// repo, path, ref) and its questions, never placeholders or core's example
/// question, so running the example judges the file the caller named and
/// asks what the caller asked. Invariant: every field the example sets is
/// the caller's own (example ⊆ row).
#[test]
fn a_refused_file_source_field_is_shown_the_callers_own_row_without_it() {
    let questions = json!({
        "compress": {"type": "noul", "instructions": "Does it compress the history?"}
    });
    let sources = [
        json!({"tool": "ghGetFileContent", "query": {
            "owner": "NousResearch", "repo": "hermes-agent",
            "path": "agent/context_compressor.py", "ref": "b692dd16",
            "matchString": ["summary"], "contextLines": {"before": 3, "after": 3},
            "regexEngine": "rust"}}),
        json!({"tool": "localFetch", "query": {
            "path": "src/lib.rs", "matchString": ["x"], "contextLines": {"before": 2}}}),
    ];
    for source in sources {
        let row = json!({"operation": "evaluate", "source": source, "questions": questions});
        let shown = shown_example("clasify", row.clone());
        let mut kept = source.clone();
        for refused in ["matchString", "contextLines", "regexEngine"] {
            kept["query"]
                .as_object_mut()
                .expect("query")
                .shift_remove(refused);
        }
        assert_eq!(shown["source"], kept, "{shown}");
        assert_eq!(shown["questions"], questions, "{shown}");
        for (field, value) in shown.as_object().expect("row") {
            assert!(
                row.get(field).is_some(),
                "{field}: {value} is not the caller's: {shown}"
            );
        }
    }
}

/// A nested query at fault by an unknown field and a missing one (clasify
/// `source.query` with `symbol` for `symbolName`) is shown the form the row
/// sent: the tool it names, with the missing field a placeholder.
#[test]
fn a_nested_unknown_and_missing_field_keep_the_rows_tool_in_the_example() {
    let shown = shown_example(
        "clasify",
        json_fixture(
            r#"{"operation": "evaluate",
                "questions": {"x": {"type": "noul", "instructions": "is it x"}},
                "source": {"tool": "lspSearch",
                    "query": {"operation": "references", "path": "a.ts", "symbol": "x"}}}"#,
        ),
    );
    assert_eq!(
        shown["source"]["tool"], "lspSearch",
        "the example is the caller's own form: {shown}"
    );
    assert_eq!(shown["source"]["query"]["path"], "a.ts", "{shown}");
    assert!(shown["source"]["query"].get("symbol").is_none(), "{shown}");
}

/// An `http://` url (refused for its scheme) is shown as the caller's url
/// form with the scheme the contract takes, not a tool-and-query source.
#[test]
fn a_refused_url_scheme_keeps_the_url_form_in_the_example() {
    let shown = shown_example(
        "clasify",
        json_fixture(
            r#"{"operation": "evaluate",
                "questions": {"x": {"type": "noul", "instructions": "is it x"}},
                "source": {"url": "http://example.com/a"}}"#,
        ),
    );
    assert_eq!(
        shown["source"],
        json_fixture(r#"{"url": "https://example.com/a"}"#),
        "{shown}"
    );
}

/// An unknown field inside a nested query names the known field it most
/// likely means, as a direct call to that tool does.
#[test]
fn a_nested_unknown_field_gets_the_name_suggestion_a_direct_call_gets() {
    let sent = json_fixture(
        r#"{"queries": [{"operation": "evaluate",
            "questions": {"x": {"type": "noul", "instructions": "is it x"}},
            "source": {"tool": "ghSearchCode",
                "query": {"keywords": ["x"], "contextLine": 2}}}]}"#,
    );
    let (_, lines) = answered("clasify", &sent);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("contextLine") && line.contains("use 'contextLines'")),
        "{lines:?}"
    );
}

/// The example also keeps each field the row sent without an issue that
/// core's example of the form leaves out: a graphQuery `hubs` of a package
/// with a misspelt field is shown a `hubs` of that package, and a `deps`
/// keeps its `target` and `path`.
#[test]
fn the_example_keeps_the_rows_fields_its_form_example_leaves_out() {
    for (row, shown) in [
        (
            r#"{"operation": "hubs", "path": "packages/app", "bogus": 1}"#,
            r#"{"operation": "hubs", "path": "packages/app"}"#,
        ),
        (
            r#"{"operation": "deps", "target": "core.js", "path": "packages/app", "bogus": 1}"#,
            r#"{"operation": "deps", "target": "core.js", "path": "packages/app"}"#,
        ),
    ] {
        assert_eq!(
            shown_example("graphQuery", json_fixture(row)),
            json_fixture(shown),
            "{row}"
        );
    }
}

/// A cursor sent as the one row of `queries` is read as the cursor call
/// (a cursor is a whole request); a cursor beside rows is answered by the
/// cursor-alone rule first, before what the rows lack.
#[test]
fn a_cursor_in_a_row_is_answered_by_the_cursor_alone_rule() {
    let in_row = json_fixture(r#"{"queries": [{"cursor": "cursor2.x"}]}"#);
    let beside = json_fixture(r#"{"queries": [{}], "cursor": "cursor2.x"}"#);
    for tool in ["localFetch", "localSearch", "ghSearchCode"] {
        let (read, notes) = crate::contracts::normalized_input(tool, in_row.clone());
        assert_eq!(read, json_fixture(r#"{"cursor": "cursor2.x"}"#), "{tool}");
        assert!(
            notes.is_empty(),
            "{tool}: a lossless reading is silent: {notes:?}"
        );
        let (envelope, _) = answered(tool, &beside);
        let error = envelope["error"].as_str().expect("error");
        assert!(
            error.contains(r#"{"cursor":"…"}"#) && error.contains("cursor alone"),
            "{tool}: {envelope}"
        );
    }
}

/// A cursor beside `queries`, an empty list included, is answered by the
/// cursor-alone rule, said of the request: never of a row, and never with a
/// list of allowed fields that holds the field it refuses.
#[test]
fn a_cursor_beside_queries_is_answered_of_the_request() {
    let sent = json_fixture(r#"{"queries": [], "cursor": "cursor2.x"}"#);
    for tool in ["structureSearch", "localFetch"] {
        let (envelope, lines) = answered(tool, &sent);
        let error = envelope["error"].as_str().expect("error");
        assert!(
            error.contains(r#"{"cursor":"…"}"#)
                && error.contains("cursor alone")
                && error.contains("the request"),
            "{tool}: {envelope}"
        );
        assert!(
            !lines.iter().any(|line| line.contains("queries[0]")
                || line.contains("Allowed fields")
                || line.starts_with("Example: ")),
            "{tool}: {envelope}"
        );
    }
}

/// A value outside its enum whose message names the one literal it means
/// (`sort.by: "modified"`, `use "modifiedAt"`) is repaired in the example,
/// not dropped: the example still asks what the row did, here a sorted
/// listing, and runs as shown.
#[test]
fn the_example_takes_the_literal_a_near_miss_means() {
    for (tool, row, field, expected) in [
        (
            "structureSearch",
            json!({"operation": "files", "path": "src", "entryType": "file", "view": "details",
                "sort": {"by": "modified", "order": "desc"}, "limit": 5}),
            "sort",
            json!({"by": "modifiedAt", "order": "desc"}),
        ),
        (
            "localFetch",
            json!({"path": "src/a.rs", "matchString": ["needle"], "caseMode": "insensitiv"}),
            "caseMode",
            json!("insensitive"),
        ),
    ] {
        let sent = json!({"queries": [row]});
        let error = match prepare_rows(tool, sent.clone()) {
            Err(error) => error,
            Ok(rows) => rows.into_iter().find_map(Result::err).expect("rejected"),
        };
        let envelope = format_input_error(tool, &error, &sent);
        let shown = envelope["details"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find_map(|line| line.strip_prefix("Example: "))
            .map(|line| serde_json::from_str::<Value>(line).expect("request"))
            .unwrap_or_else(|| panic!("{tool}: an example in {envelope}"));
        assert_eq!(shown["queries"][0][field], expected, "{tool}: {shown}");
        crate::contracts::validate(tool, shown.clone())
            .unwrap_or_else(|error| panic!("{tool}: {shown} is rejected: {error}"));
    }
}

/// The `Example:` request `tool` answers `input` with.
fn example_of(tool: &str, input: &Value) -> Value {
    let error = match prepare_rows(tool, input.clone()) {
        Err(error) => error,
        Ok(rows) => rows.into_iter().find_map(Result::err).expect("rejected"),
    };
    let line = format_input_error(tool, &error, input)["details"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .find_map(|line| line.strip_prefix("Example: ").map(str::to_owned))
        .unwrap_or_else(|| panic!("{tool}: an example for {input}"));
    serde_json::from_str(&line).expect("request")
}

/// A count or date with no unique reading must not silently disappear.
#[test]
fn an_unreadable_bound_names_its_field_and_the_required_shape() {
    assert_guidance(
        "localFetch",
        json!({"path":"a.rs","matchString":["x"],"contextLines":"abc"}),
        &["contextLines", "Expected"],
    );
    assert_guidance(
        "ghSearchHistory",
        json!({"operation":"pullRequest","owner":"a","repo":"b","filters":{"createdAt":"last week"}}),
        &["filters.createdAt", "from", "to"],
    );
    assert_guidance(
        "structureSearch",
        json!({"operation":"files","path":".","modifiedAt":"P1D"}),
        &["modifiedAt", "from", "to"],
    );
}

/// The literals clasify's question forms pin `type` to.
fn question_types() -> Vec<String> {
    let path = ["questions", "q", "type"].map(str::to_owned);
    let types = super::sample::literals("clasify", &path)
        .iter()
        .filter_map(|literal| literal.as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    assert!(types.len() > 1, "a union of question forms: {types:?}");
    types
}

/// A21: the example beside a value at fault inside a form of a union is
/// built from the form the row's own selector names (clasify question
/// `type`), never from the union's first form: a question that lacks its
/// `criteria` is shown its own type's criteria, so none of the keys another
/// type declares for it (`true`/`false` are `noul`'s).
#[test]
fn the_example_takes_the_form_the_rows_own_selector_names() {
    let contract = crate::contracts::tool_contract(crate::id::ToolId::Clasify).expect("contract");
    let schema = crate::contracts::resolve_ref(&contract["querySchema"], &Value::Null);
    let defs = &schema["$defs"];
    let criteria = ["questions", "q", "criteria"].map(str::to_owned);
    let declared = super::sample::schemas_at(schema, defs, &criteria)
        .into_iter()
        .flat_map(|form| crate::contracts::schema_facts::property_names(form, defs))
        .collect::<Vec<_>>();
    assert!(!declared.is_empty(), "a form declares its criteria keys");
    let mut lacking = 0;
    for kind in question_types() {
        let row = json!({"operation": "evaluate", "content": "text",
            "questions": {"q": {"type": kind, "instructions": "which"}}});
        // Only a question rejected for the `criteria` it lacks.
        if crate::contracts::validate("clasify", json!({"queries": [row]})).is_ok() {
            continue;
        }
        let (envelope, _) = answered("clasify", &json!({"queries": [row]}));
        if !envelope["error"]
            .as_str()
            .is_some_and(|error| error.contains("questions.q.criteria"))
        {
            continue;
        }
        let question = &shown_example("clasify", row)["questions"]["q"];
        assert_eq!(question["type"], kind.as_str(), "{question}");
        assert_eq!(question["instructions"], "which", "{question}");
        let Some(shown) = question.get("criteria") else {
            continue;
        };
        lacking += 1;
        // A record of labels names none of another form's fixed keys.
        for key in shown.as_object().into_iter().flatten().map(|(key, _)| key) {
            assert!(
                !declared.contains(&key.as_str()),
                "{kind}: `{key}` is another type's criteria key: {question}"
            );
        }
    }
    assert!(lacking > 0, "a type requires criteria");
}

/// A21: a value of the wrong type where every form of a union is an object
/// is shown the shape of the union, with every literal its forms pin the
/// selector to, not the first form's alone.
#[test]
fn a_non_object_in_a_union_of_forms_names_every_selector_literal() {
    let sent = json!({"queries": [{"operation": "evaluate", "content": "text",
        "questions": {"q": "is it"}}]});
    let (envelope, _) = answered("clasify", &sent);
    let error = envelope["error"].as_str().unwrap_or_default();
    for kind in question_types() {
        assert!(error.contains(&kind), "`{kind}` in: {error}");
    }
}

/// A field refused with `use '<field>'` is shown the row with that field
/// holding the value sent, when the value carries over as it is or as the
/// one typed reading its schema gives (a value where a list is declared):
/// copying the example runs what the row asked. The other fields stay the
/// row's own.
#[test]
fn a_renamed_field_is_shown_holding_the_value_sent() {
    let cases = [
        (
            "localFetch",
            json!({"path": "src/a.rs", "pattern": "fooBar"}),
            ("pattern", "matchString", json!(["fooBar"])),
        ),
        (
            "structureSearch",
            json!({"operation": "files", "path": "src", "glob": "*.rs"}),
            ("glob", "include", json!(["*.rs"])),
        ),
        (
            "ghSearchCode",
            json!({"owner": "o", "repo": "r", "keywords": ["x"], "branch": "main"}),
            ("branch", "ref", json!("main")),
        ),
        (
            "structureSearch",
            json!({"operation": "syntaxTree", "parser": "rust", "code": "fn a() {}"}),
            ("code", "content", json!("fn a() {}")),
        ),
    ];
    for (tool, row, (sent, meant, value)) in cases {
        let (_, lines) = answered(tool, &json!({"queries": [row.clone()]}));
        assert!(
            lines[0].ends_with(&format!("use '{meant}'.")),
            "{tool}: {lines:?}"
        );
        let shown = shown_example(tool, row.clone());
        let mut expected = row;
        let fields = expected.as_object_mut().expect("row");
        fields.shift_remove(sent);
        fields.insert(meant.into(), value);
        let order = |row: &Value| {
            let mut fields = row.as_object().expect("row").iter().collect::<Vec<_>>();
            fields.sort_by_key(|(name, _)| name.as_str());
            format!("{fields:?}")
        };
        assert_eq!(order(&shown), order(&expected), "{tool}: {lines:?}");
        // The field the rename supplies is not also reported missing.
        assert!(
            !lines.iter().any(|line| line.contains("Missing required")),
            "{tool}: {lines:?}"
        );
    }
}

/// A value that does not carry over to the field meant (a text where an
/// object of counts is declared, or where ranges are) gets no example: one without
/// the field would run something the row did not ask.
#[test]
fn a_renamed_field_whose_value_does_not_carry_over_gets_no_example() {
    let cases = [
        (
            "localFetch",
            json!({"path": "a.rs", "matchString": ["x"], "context": "some"}),
            "contextLines",
        ),
        (
            "localFetch",
            json!({"path": "a.rs", "lines": "1-5"}),
            "ranges",
        ),
    ];
    for (tool, row, meant) in cases {
        let (_, lines) = answered(tool, &json!({"queries": [row]}));
        assert!(
            lines[0].ends_with(&format!("use '{meant}'.")),
            "{tool}: {lines:?}"
        );
        assert!(
            !lines.iter().any(|line| line.starts_with("Example: ")),
            "{tool}: {lines:?}"
        );
    }
}

/// An `http://` url whose host is an address literal or `localhost` is not
/// shown with the scheme changed: the runtime reaches only public
/// addresses, so that request could be refused too.
#[test]
fn an_example_never_names_an_address_the_runtime_refuses() {
    for host in ["127.0.0.1:8080", "10.0.0.7", "[::1]", "localhost:3000"] {
        let (_, lines) = answered(
            "clasify",
            &json!({"queries": [{"operation": "evaluate",
                "questions": {"x": {"type": "noul", "instructions": "is it x"}},
                "source": {"url": format!("http://{host}/a")}}]}),
        );
        assert!(
            !lines
                .iter()
                .any(|line| line.starts_with("Example: ") && line.contains(host)),
            "{host}: {lines:?}"
        );
    }
}

/// A scalar sent for an object is repaired only into objects the schema
/// accepts, each filled through its required fields: a glob for a clasify
/// resource becomes the localFetch form (its `tool` constant and its
/// `query.path`), never a `url` the https pattern refuses; a URL completes
/// more than one form, and the repair names each.
#[test]
fn a_scalar_repair_names_only_forms_that_validate() {
    let row = |value: &str| {
        json!({"queries": [{
            "operation": "evaluate",
            "resources": {"docs": value},
            "questions": {"q": {"type": "noul", "instructions": "x"}}
        }]})
    };
    let glob = first_line("clasify", row("docs/*.md"));
    assert!(glob.contains(r#""tool":"localFetch""#), "{glob}");
    assert!(glob.contains(r#""query":{"path":"docs/*.md"}"#), "{glob}");
    assert!(!glob.contains(r#"{"url":"#), "{glob}");
    let url = first_line("clasify", row("https://example.com/a"));
    assert!(url.contains(r#"{"url":"https://example.com/a"}"#), "{url}");
    assert!(url.contains(r#""tool":"localFetch""#), "{url}");
}

#[test]
fn a_one_field_scalar_repair_is_valid_json_and_preserves_the_value() {
    for field in ["name", "quoted\"field"] {
        let schema = json!({
            "type": "object",
            "properties": {(field): {"type": "string"}},
            "additionalProperties": false
        });
        let mut received = json!("chosen\"value");
        let error = super::schema::validate_schema(&schema, &schema, &mut received, &mut vec![])
            .expect_err("a scalar is not an object");
        let message = &error.issues[0].message;
        let repair = message.split_once("; send ").expect("one exact repair").1;
        let mut repaired: Value =
            serde_json::from_str(repair).unwrap_or_else(|error| panic!("{message}: {error}"));
        assert_eq!(repaired, json!({(field): received}));
        super::schema::validate_schema(&schema, &schema, &mut repaired, &mut vec![])
            .expect("the offered object is accepted");
    }
}

#[test]
fn a_one_field_scalar_repair_does_not_offer_an_incomplete_object() {
    for constraint in [
        json!({"required": ["name", "count"]}),
        json!({"minProperties": 2}),
    ] {
        let mut schema = json!({
            "type": "object",
            "properties": {"name": {"type": "string"}, "count": {"type": "integer"}},
            "additionalProperties": false
        });
        schema
            .as_object_mut()
            .unwrap()
            .extend(constraint.as_object().unwrap().clone());
        let mut received = json!("chosen");
        let error = super::schema::validate_schema(&schema, &schema, &mut received, &mut vec![])
            .expect_err("a scalar is not an object");
        let message = &error.issues[0].message;
        assert!(!message.contains("; send "), "{message}");
        assert!(message.contains(r#"field "name""#), "{message}");
    }
}

/// R10: a renamed field is shown holding the value sent. When the row also
/// lacks a field its other fields leave open (a parser for a snippet: any
/// literal would read as the caller's choice, `typescript` beside Rust), no
/// example picks it: the rename is still said and the field's values listed.
#[test]
fn a_renamed_field_keeps_its_value_when_the_row_lacks_another_field() {
    let shown = shown_example(
        "structureSearch",
        json!({"operation": "syntaxTree", "snippet": "fn a() {}", "parser": "rust"}),
    );
    assert_eq!(shown["content"], "fn a() {}", "{shown}");
    assert_eq!(shown["parser"], "rust", "{shown}");
    assert!(shown.get("path").is_none(), "{shown}");
    let (_, lines) = answered(
        "structureSearch",
        &json!({"queries": [{"operation": "syntaxTree", "snippet": "fn a() {}"}]}),
    );
    assert!(lines[0].contains("'content'"), "{lines:?}");
    assert!(
        lines.iter().any(|line| line.starts_with("parser: one of ")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.starts_with("Example: ")),
        "{lines:?}"
    );
}

/// R10: an example applies the fix its cause states. A value sent for an
/// object of several members that take it is refused with `send
/// {"<field>":500}`; an example cannot choose the member, so none is shown. (A
/// cause that states no fix keeps its example: the shape is the guidance.)
#[test]
fn a_value_the_example_cannot_place_gets_no_example() {
    let cases = [
        (
            "ghSearchRepo",
            "stars",
            json!({"operation": "search", "keywords": ["x"], "filters": {"stars": 500}}),
        ),
        (
            "ghSearchRepo",
            "one of max, min",
            json!({"operation": "search", "keywords": ["x"], "filters": {"stars": "500"}}),
        ),
        (
            "ghSearchRepo",
            r#"send {"<field>":"2025-01-01"} with <field> one of from, to"#,
            json!({"operation": "search", "keywords": ["x"],
                "filters": {"createdAt": "2025-01-01"}}),
        ),
        (
            "ghSearchHistory",
            "commentsCount",
            json!({"operation": "issue", "owner": "o", "repo": "r",
                "filters": {"commentsCount": 2}}),
        ),
    ];
    for (tool, field, row) in cases {
        let (_, lines) = answered(tool, &json!({"queries": [row]}));
        assert!(lines[0].contains(field), "{tool}: {lines:?}");
        assert!(
            !lines.iter().any(|line| line.starts_with("Example: ")),
            "{tool}: {lines:?}"
        );
    }
}

/// A text the row sent that its field refuses is shown repaired when the
/// constraint itself says how (a leading `.` is not part of an extension),
/// not replaced by the field's capitalised name.
#[test]
fn a_refused_text_is_shown_repaired_by_its_own_constraint() {
    let shown = shown_example(
        "ghSearchCode",
        json!({"keywords": ["a"], "extensions": [".js", "*.ts"]}),
    );
    assert_eq!(shown["extensions"], json!(["js", "ts"]), "{shown}");
}

/// A repair example never invents a value: the constraint may trim refused
/// characters off the ends of the text sent, never out of its middle (a
/// name "Jun Yang" is not the login "JunYang").
#[test]
fn a_refused_text_is_never_repaired_by_removing_its_inner_characters() {
    assert_guidance(
        "ghSearchHistory",
        json!({"operation":"pullRequest","owner":"cli","repo":"cli","filters":{"author":"Jun Yang"}}),
        &["filters.author", "Jun Yang", "whitespace"],
    );
    let trimmed = shown_example(
        "ghSearchHistory",
        json!({"operation": "pullRequest", "owner": "cli", "repo": "cli",
            "filters": {"author": " octocat "}}),
    );
    assert_eq!(trimmed["filters"]["author"], "octocat", "{trimmed}");
}

/// A value outside an enum that names a boolean sibling of the same object
/// (`state: "merged"` and `isMerged`) is shown as that sibling, true, with
/// the refused field left out.
#[test]
fn an_enum_value_naming_a_boolean_sibling_is_shown_as_that_sibling() {
    for state in ["merged", "merge", "Merged"] {
        let shown = shown_example(
            "ghSearchHistory",
            json!({"operation": "pullRequest", "owner": "cli", "repo": "cli",
                "filters": {"state": state}}),
        );
        assert_eq!(
            shown["filters"],
            json!({"isMerged": true}),
            "{state}: {shown}"
        );
    }
}

#[test]
fn an_unknown_range_key_names_the_declared_bounds_without_guessing_the_date() {
    assert_guidance(
        "structureSearch",
        json!({"operation":"files","path":".","modifiedAt":{"after":"yesterday"}}),
        &["modifiedAt", "after", "from, to"],
    );
}

/// Inline source sent to a form that reads files (`structureSearch` symbols): the
/// example names the file it means, never the walk's default root, which
/// would outline a whole repository.
#[test]
fn an_inline_source_example_names_a_file_path() {
    let input = serde_json::json!({"queries":[{"operation":"symbols","content":"function foo() {}","parser":"typescript"}]});
    let example = example_of("structureSearch", &input);
    let row = &example["queries"][0];
    assert_eq!(row["operation"], "symbols", "{example}");
    assert!(row["path"].is_string(), "{example}");
    assert!(row.get("content").is_none(), "{example}");
}

/// A resumed call mixed with queries has one repair, the cursor alone: an
/// example of a fresh `queries` call would contradict it.
#[test]
fn a_cursor_mixed_with_queries_gets_no_queries_example() {
    let sent = json_fixture(r#"{"cursor": "zzz", "queries": [{"path": "a.ts"}]}"#);
    let (_, lines) = answered("localFetch", &sent);
    assert!(
        lines.iter().any(|line| line.contains("Omit 'queries'")),
        "{lines:?}"
    );
    assert!(
        lines.iter().all(|line| !line.starts_with("Example: ")),
        "{lines:?}"
    );
}

#[test]
fn a_refused_permissions_mode_requires_an_explicit_octal_value() {
    let mut row = json!({"operation":"files","path":"src","permissions":"rwxr-xr-x"});
    assert_guidance(
        "structureSearch",
        row.clone(),
        &["permissions", "rwxr-xr-x", "octal"],
    );
    row["permissions"] = json!("755");
    crate::contracts::validate("structureSearch", json!({"queries":[row]}))
        .expect("octal accepted");
}

/// A repair must work even when history search is disabled. An invented
/// example number might point at a real issue.
#[test]
fn a_missing_history_number_says_where_to_find_it() {
    for operation in ["pullRequest", "issue"] {
        let sent = json!({"queries": [{"operation": operation, "owner": "o", "repo": "r"}]});
        let (_, lines) = answered("ghGetHistoryItem", &sent);
        assert!(lines.iter().any(|line| line.contains("URL")), "{lines:?}");
        assert!(
            lines
                .iter()
                .all(|line| !line.starts_with("Example: ") && !line.contains("ghSearchHistory")),
            "{lines:?}"
        );
    }
}

/// A command sent beside `path` is refused naming `path` as the command's
/// positional search path, never a flag, and its example keeps the path.
#[test]
fn a_path_beside_the_command_is_a_positional_not_a_flag() {
    let sent = json!({"queries": [{"rgCommand": "rg foo", "path": "."}]});
    let (_, lines) = answered("localSearch", &sent);
    assert!(
        lines.iter().all(|line| !line.contains("as a flag")),
        "{lines:?}"
    );
    assert!(lines[0].contains("PATH"), "{lines:?}");
    let shown = lines
        .iter()
        .find_map(|line| line.strip_prefix("Example: "))
        .unwrap_or_else(|| panic!("an example in {lines:?}"));
    assert!(shown.contains(r#""rgCommand":"rg foo .""#), "{shown}");
}

/// A structured search sent as `pattern` and `path` is written as the
/// command with the caller's path and no `-i` it never asked for.
#[test]
fn a_structured_search_keeps_its_path_and_adds_no_case_flag() {
    for sent in [
        json!({"pattern": "foo", "path": "."}),
        json!({"queries": [{"pattern": "foo", "path": "."}]}),
    ] {
        let (_, lines) = answered("localSearch", &sent);
        let text = lines.join("\n");
        assert!(text.contains("rg foo ."), "{text}");
        assert!(!text.contains("-i"), "{text}");
    }
    let (_, lines) = answered(
        "localSearch",
        &json!({"queries": [{"pattern": "foo", "path": "src", "caseMode": "insensitive"}]}),
    );
    assert!(lines.join("\n").contains("rg -i foo src"), "{lines:?}");
}

/// A registry's domain names the ecosystem it hosts.
#[test]
fn a_registry_domain_names_the_ecosystem_it_hosts() {
    for (sent, meant) in [
        ("crates.io", "crates"),
        ("rubygems.org", "rubygems"),
        ("pypi.org", "pypi"),
        ("npmjs", "npm"),
        ("npmjs.com", "npm"),
    ] {
        let line = first_line(
            "securityCheck",
            json!({"queries":[{"operation":"package","ecosystem":sent,"packageName":"time"}]}),
        );
        assert!(line.contains(&format!("use \"{meant}\"")), "{sent}: {line}");
    }
}
