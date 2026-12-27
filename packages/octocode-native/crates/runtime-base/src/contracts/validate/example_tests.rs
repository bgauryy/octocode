//! What the example beside a refusal shows, and which coercions warn: the
//! example keeps a valid value where the row's own cannot stand, invents no
//! real-looking value, and a coercion is always said.
use super::repair_tests::{answered, assert_guidance, shown_example};
use crate::contracts::normalized_input;
use serde_json::{Value, json};

fn example_line(lines: &[String]) -> Option<&String> {
    lines.iter().find(|line| line.starts_with("Example: "))
}

#[test]
fn merged_is_not_an_issue_state() {
    assert_guidance(
        "ghSearchHistory",
        json!({"operation":"issue","owner":"pallets","repo":"flask","filters":{"state":"merged"}}),
        &["filters.state", "merged", "open, closed"],
    );
}

/// A required number the row never sent has no placeholder that cannot read
/// as a real one (`1` is a real issue number), so no example is shown and
/// the refusal names the field.
#[test]
fn a_missing_required_number_is_named_not_invented() {
    let sent =
        json!({"queries":[{"operation":"pullRequest","owner":"expressjs","repo":"express"}]});
    let (_, lines) = answered("ghGetHistoryItem", &sent);
    assert!(lines[0].contains("number"), "{lines:?}");
    assert!(example_line(&lines).is_none(), "{lines:?}");
}

/// A scalar sent for an object whose fields it fits equally is shown under
/// the first field that takes it, so the example holds the value sent.
#[test]
fn a_scalar_for_an_object_of_several_fields_gets_an_example() {
    let shown = shown_example(
        "structureSearch",
        json!({"operation":"match","path":".","rule":"identifier"}),
    );
    let rule = shown["rule"].as_object().expect("an object rule");
    assert!(rule.values().any(|value| value == "identifier"), "{shown}");
}

/// A number written as an integral float is read as the integer, silently:
/// the reading changes no value.
#[test]
fn an_integral_float_for_an_integer_is_read_silently() {
    let sent = json!({"queries":[{"operation":"files","path":".","limit":3.0}]});
    let (read, warnings) = normalized_input("structureSearch", sent);
    assert_eq!(read["queries"][0]["limit"], json!(3), "{read}");
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// An out-of-range value for a field the contract says how to find is
/// refused with that guidance, as a missing one is.
#[test]
fn an_out_of_range_line_says_how_to_find_it() {
    for line in [json!(0), json!(-3)] {
        let sent = json!({"queries":[{"operation":"definition","path":"a.ts","symbolName":"x","line":line}]});
        let (_, lines) = answered("lspSearch", &sent);
        assert!(
            lines[0].contains("localSearch or structureSearch"),
            "{line}: {lines:?}"
        );
        let _: &Value = &line;
    }
}

/// A rule the fix of an earlier one already satisfies is no second cause:
/// `owner`, which `repo` requires, also makes a search runnable, so the
/// refusal names `owner` alone and the example adds no keyword placeholder.
/// Requirements no single fix meets stay, each named.
#[test]
fn a_rule_the_first_fix_satisfies_is_not_a_second_cause() {
    let row = json!({"operation":"search","repo":"flask"});
    let (_, lines) = answered("ghSearchRepo", &json!({"queries":[row.clone()]}));
    assert!(lines[0].contains("repo requires owner"), "{lines:?}");
    assert!(
        !lines.iter().any(|line| line.contains("requires keywords")),
        "{lines:?}"
    );
    let shown = shown_example("ghSearchRepo", row);
    assert!(shown.get("keywords").is_none(), "{shown}");
    assert_eq!(shown["repo"], "flask", "{shown}");
    let shown = shown_example("ghSearchRepo", json!({"operation":"search"}));
    assert!(shown.get("keywords").is_some(), "{shown}");
}

/// A key another operation takes in the same field belongs to that
/// operation: the refusal names it, and the example runs the row under it
/// with the key kept, never the row emptied of what it asked
/// (`filters: {}`), which would silently drop the filter.
#[test]
fn a_key_of_another_operation_redirects_to_that_operation() {
    let row = json!({"operation":"list","owner":"pallets","filters":{"language":"Python"}});
    let (_, lines) = answered("ghSearchRepo", &json!({"queries":[row.clone()]}));
    assert!(
        lines[0].contains(r#"requires operation:"search""#),
        "{lines:?}"
    );
    let shown = shown_example("ghSearchRepo", row);
    assert_eq!(
        shown,
        json!({"operation":"search","owner":"pallets","filters":{"language":"Python"}})
    );
    let shown = shown_example(
        "ghSearchRepo",
        json!({"operation":"list","owner":"pallets","keywords":["web"]}),
    );
    assert_eq!(
        shown,
        json!({"operation":"search","owner":"pallets","keywords":["web"]})
    );
    // A field the other operation refuses (a commit search takes no `sort`)
    // is left out; the redirected filter stays.
    let shown = shown_example(
        "ghSearchHistory",
        json!({"operation":"issue","owner":"pallets","repo":"flask","keywords":["fix"],
               "filters":{"committer":"ada"},"sort":{"by":"createdAt"}}),
    );
    assert_eq!(
        shown,
        json!({"operation":"commit","owner":"pallets","repo":"flask","keywords":["fix"],
               "filters":{"committer":"ada"}})
    );
}

/// A list entry outside its enum is never shown as a value the list already
/// holds (`completelyUnrelatedKeyName` is no history field, and not `title` twice): the entry is
/// left out. An entry whose nearest member the list lacks is that member.
#[test]
fn a_refused_list_entry_never_repeats_a_held_value() {
    let row = |fields: Value| json!({"operation":"pullRequest","owner":"pallets","repo":"click","keywords":["fix"],"fields":fields});
    let shown = shown_example(
        "ghSearchHistory",
        row(json!([
            "number",
            "title",
            "author",
            "mergedAt",
            "completelyUnrelatedKeyName"
        ])),
    );
    assert_eq!(
        shown["fields"],
        json!(["number", "title", "author", "mergedAt"]),
        "{shown}"
    );
    let shown = shown_example("ghSearchHistory", row(json!(["number", "titel"])));
    assert_eq!(shown["fields"], json!(["number", "title"]), "{shown}");
}

/// A number past a bound is shown as that bound, the valid value nearest the
/// one sent, never as the field's default: an example that reset 110 context
/// lines to none would run a different read. The bound is the schema's own:
/// one step further is refused again.
#[test]
fn an_out_of_range_number_is_shown_as_its_nearest_bound() {
    for (tool, mut row) in [
        ("localFetch", json!({"path":"a.md","matchString":["x"]})),
        (
            "ghGetFileContent",
            json!({"owner":"o","repo":"r","path":"a.md","matchString":["x"]}),
        ),
    ] {
        for (side, sent, step) in [("after", 1_000_000_i64, 1_i64), ("before", -7, -1)] {
            row["contextLines"] = json!({ side: sent });
            let shown = shown_example(tool, row.clone());
            let bound = shown["contextLines"][side]
                .as_i64()
                .unwrap_or_else(|| panic!("{tool} {side}: a number in {shown}"));
            let mut further = shown.clone();
            further["contextLines"][side] = json!(bound + step);
            assert!(
                crate::contracts::validate(tool, json!({"queries":[further]})).is_err(),
                "{tool} {side}: {bound} is not the bound"
            );
        }
    }
}

#[test]
fn gh_structure_tags_and_branches_operations_repair_to_refs() {
    for (sent_op, expected_kind) in [
        ("tags", "tags"),
        ("tag", "tags"),
        ("branches", "branches"),
        ("branch", "branches"),
    ] {
        let row = json!({"operation": sent_op, "owner": "pallets", "repo": "flask"});
        let (_, lines) = answered("ghStructure", &json!({"queries": [row.clone()]}));
        assert!(lines[0].contains(r#"use "refs""#), "{sent_op}: {lines:?}");
        let shown = shown_example("ghStructure", row);
        assert_eq!(shown["operation"], "refs", "{shown}");
        assert_eq!(shown["refKinds"], json!([expected_kind]), "{shown}");
    }
}

/// `gh pr diff` names a pull request's patches `diff`: the refusal and its
/// example name the section that holds them, never another section.
#[test]
fn a_diff_section_repairs_to_patches() {
    for sent in ["diff", "Diff", "diffs"] {
        let row = json!({"operation": "pullRequest", "owner": "pallets", "repo": "flask",
            "number": 1, "sections": ["files", sent]});
        let (_, lines) = answered("ghGetHistoryItem", &json!({"queries": [row.clone()]}));
        assert!(lines[0].contains(r#"use "patches""#), "{sent}: {lines:?}");
        let shown = shown_example("ghGetHistoryItem", row);
        assert_eq!(shown["sections"], json!(["files", "patches"]), "{shown}");
    }
}

#[test]
fn mistyped_optional_filter_object_is_preserved_in_example() {
    let shown_bool = shown_example(
        "ghSearchHistory",
        json!({"operation": "issue", "owner": "pallets", "repo": "flask", "filters": true}),
    );
    assert_eq!(
        shown_bool["filters"],
        json!({"linked": true}),
        "{shown_bool}"
    );

    let shown_list = shown_example(
        "ghSearchHistory",
        json!({"operation": "issue", "owner": "pallets", "repo": "flask", "filters": []}),
    );
    assert!(
        shown_list.get("filters").is_some_and(Value::is_object),
        "mistyped optional object field stays in Example with valid shape: {shown_list}"
    );
}

/// A glob sent as another tool's `pattern` is shown in the field that takes
/// globs, never as a regex it is not: `*.md` is no regex (a leading `*`
/// repeats nothing), so following `nameRegex:"*.md"` would fail again.
#[test]
fn a_glob_sent_as_pattern_is_shown_as_an_include_glob() {
    let (_, lines) = answered(
        "structureSearch",
        &json!({"queries":[{"operation":"files","path":".","pattern":"*.md"}]}),
    );
    assert!(lines[0].contains("'include'"), "{lines:?}");
    let shown = shown_example(
        "structureSearch",
        json!({"operation":"files","path":".","pattern":"*.md"}),
    );
    assert_eq!(shown["include"], json!(["*.md"]), "{shown}");
    assert!(shown.get("nameRegex").is_none(), "{shown}");
    // A regex is still shown as one.
    let shown = shown_example(
        "structureSearch",
        json!({"operation":"files","path":".","pattern":"^README"}),
    );
    assert_eq!(shown["nameRegex"], "^README", "{shown}");
}

/// An extension holding an inner dot (`d.ts`) is no suffix `extensions`
/// takes; the include glob that selects it (`*.d.ts`) is, so the example
/// holds that, never a placeholder.
#[test]
fn a_compound_extension_is_shown_as_an_include_glob() {
    let shown = shown_example(
        "structureSearch",
        json!({"operation":"files","path":".","extensions":["d.ts"]}),
    );
    assert_eq!(shown["include"], json!(["*.d.ts"]), "{shown}");
    assert!(shown.get("extensions").is_none(), "{shown}");
    assert!(!shown.to_string().contains("EXTENSIONS"), "{shown}");
    // A valid sibling suffix stays where it was sent.
    let shown = shown_example(
        "structureSearch",
        json!({"operation":"files","path":".","extensions":["md","d.ts"]}),
    );
    assert_eq!(shown["extensions"], json!(["md"]), "{shown}");
    assert_eq!(shown["include"], json!(["*.d.ts"]), "{shown}");
}

/// A repository sent as one value (`owner/repo` or its GitHub URL, under
/// `repo` or `owner`) is shown split from the caller's own value, never as
/// `OWNER`/`REPO` placeholders.
#[test]
fn a_repository_sent_whole_is_shown_split_from_the_callers_value() {
    for row in [
        json!({"repo":"bgauryy/octocode","path":"README.md"}),
        json!({"repo":"https://github.com/bgauryy/octocode","path":"README.md"}),
        json!({"owner":"bgauryy/octocode","path":"README.md"}),
        json!({"owner":"https://github.com/bgauryy/octocode.git","path":"README.md"}),
    ] {
        let shown = shown_example("ghGetFileContent", row.clone());
        assert_eq!(shown["owner"], "bgauryy", "{row}: {shown}");
        assert_eq!(shown["repo"], "octocode", "{row}: {shown}");
        assert_eq!(shown["path"], "README.md", "{row}: {shown}");
    }
    // A repository name alone names no owner: the placeholder stays visible.
    let shown = shown_example(
        "ghGetFileContent",
        json!({"repo":"octocode","path":"README.md"}),
    );
    assert_eq!(shown["owner"], "OWNER", "{shown}");
    assert_guidance(
        "ghGetFileContent",
        json!({"repo":"https://gitlab.com/group/project","path":"README.md"}),
        &["owner", "repo", "gitlab.com", "GitHub"],
    );
}

/// A required choice the row never sent has no value the example may pick:
/// the first literal reads as a real choice and can contradict what was sent
/// (`parser: "typescript"` beside a Rust snippet). No example is shown; the
/// refusal names the field and every value it takes (2026-12-05 truth
/// audit).
#[test]
fn a_missing_required_choice_is_listed_not_picked() {
    let sent = json!({"queries":[{"operation":"syntaxTree","content":"fn main(){}"}]});
    let (_, lines) = answered("structureSearch", &sent);
    assert!(lines[0].contains("parser"), "{lines:?}");
    assert!(example_line(&lines).is_none(), "{lines:?}");
    let listed = lines
        .iter()
        .find(|line| line.starts_with("parser: one of "))
        .unwrap_or_else(|| panic!("the field and its values: {lines:?}"));
    for value in ["rust", "typescript", "python"] {
        assert!(listed.contains(value), "{listed}");
    }
}

/// An ordered pair sent in the wrong order keeps both bounds in the
/// example, in order: dropping the upper one would read to the end of the
/// file (`{"startLine":10}`), another request than the one sent.
#[test]
fn an_inverted_pair_is_shown_in_order_with_both_bounds() {
    let shown = shown_example(
        "localFetch",
        json!({"path":"README.md","ranges":[{"startLine":10,"endLine":5}]}),
    );
    assert_eq!(
        shown["ranges"],
        json!([{"startLine":5,"endLine":10}]),
        "{shown}"
    );
}

/// The example beside a refusal is built from the caller's own row: for a
/// sample of real misuses whose row names a path, the example runs, names
/// that path, and keeps each value the row sent for a field it keeps (a
/// form's field sent with another form keeps its value, never a
/// placeholder). localSearch states its search as one command: the example's
/// command reads as the same path and pattern.
#[test]
fn an_example_for_a_row_with_a_path_keeps_the_callers_values_and_runs() {
    let file = "crates/engine/src/lib.rs";
    let dir = "crates/engine";
    let cases = [
        (
            "localFetch",
            json!({"path":file,"view":"symbols","matchString":["needle"]}),
            &["path", "matchString"][..],
        ),
        (
            "localFetch",
            json!({"path":file,"view":"symbols","limit":2,"block":true}),
            &["path", "view", "limit"],
        ),
        ("localFetch", json!({"file":file}), &["path"]),
        (
            "localFetch",
            json!({"path":file,"ranges":[{"startLine":5,"endLine":2}]}),
            &["path"],
        ),
        (
            "lspSearch",
            json!({"operation":"references","path":file}),
            &["path", "operation"],
        ),
        (
            "lspSearch",
            json!({"operation":"defn","path":file,"symbolName":"needle"}),
            &["path", "symbolName"],
        ),
        (
            "lspSearch",
            json!({"path":file,"symbol":"needle"}),
            &["path", "symbolName"],
        ),
        (
            "lspSearch",
            json!({"operation":"documentSymbols","path":file,"symbolName":"needle"}),
            &["path"],
        ),
        (
            "structureSearch",
            json!({"operation":"match","path":dir}),
            &["path", "operation"],
        ),
        (
            "structureSearch",
            json!({"operation":"tree","path":dir,"depth":2}),
            &["path", "operation"],
        ),
        (
            "structureSearch",
            json!({"operation":"match","path":dir,"rule":{"patern":"needle"}}),
            &["path", "operation"],
        ),
        (
            "ghGetFileContent",
            json!({"repo":"pallets/flask","path":"README.md",
                "ranges":[{"startLine":3,"endLine":1}]}),
            &["path"],
        ),
        (
            "ghStructure",
            json!({"operation":"tree","owner":"pallets","repo":"flask","path":"src",
                "depth":1}),
            &["owner", "repo", "path"],
        ),
    ];
    assert_guidance(
        "structureSearch",
        json!({"operation":"syntaxTree","path":file,"testCode":"exclude"}),
        &["testCode", "files", "symbols"],
    );
    assert_guidance(
        "structureSearch",
        json!({"operation":"match","path":dir,"rule":{"pattern":"needle($A)"},"symbolKinds":["function"]}),
        &["symbolKinds", "symbols", "without rule"],
    );
    for (tool, row, kept) in cases {
        let shown = shown_example(tool, row.clone());
        for field in kept {
            let sent = row
                .get(*field)
                .or_else(|| row.get("file").filter(|_| *field == "path"))
                .or_else(|| row.get("symbol").filter(|_| *field == "symbolName"))
                .unwrap_or_else(|| panic!("{tool}: {row} sends {field}"));
            assert_eq!(&shown[*field], sent, "{tool} {field}: {row} → {shown}");
        }
    }
    // localSearch: the command the example states reads as the caller's
    // own path and pattern.
    for row in [
        json!({"rgCommand": format!("grep -w needle {dir}")}),
        json!({"rgCommand": format!("rg -w needle {dir}"), "minify": "yes"}),
        json!({"pattern": "needle", "path": dir}),
    ] {
        let shown = shown_example("localSearch", row.clone());
        let command = shown["rgCommand"].as_str().expect("a command");
        let read = crate::contracts::rg_command::decode(command).expect("it reads");
        assert_eq!(read["path"], dir, "{row} → {command}");
        let pattern = read["matchString"]
            .as_array()
            .and_then(|terms| terms.first());
        assert_eq!(pattern, Some(&json!("needle")), "{row} → {command}");
    }
}

/// A command that does not read is refused with what to change in it, and
/// with no example: one would state another search. A command another
/// program runs is shown as rg's.
#[test]
fn a_refused_command_shows_no_other_search() {
    for (command, said) in [
        ("rg --pre cat needle src", "runs a program"),
        ("rg --frobnicate needle src", "unsupported"),
        ("rg needle src | head -5", "drop the pipe"),
        ("rg -T rust needle src", "-g '!*.ext'"),
    ] {
        let (_, lines) = answered("localSearch", &json!({"queries": [{"rgCommand": command}]}));
        let text = lines.join("\n");
        assert!(text.contains(said), "{command}: {text}");
        assert_eq!(example_line(&lines), None, "{command}: {text}");
    }
    let (_, lines) = answered(
        "localSearch",
        &json!({"queries": [{"rgCommand": "grep -w x src"}]}),
    );
    let shown = example_line(&lines).expect("the command as rg's");
    assert!(shown.contains("rg -w x src"), "{shown}");
}

/// localSearch takes its whole query as one command: a row that sends no
/// command (an empty row, or query fields such as `path`) is refused naming
/// `rgCommand`, never a field the command decodes to (`matchString`), and
/// the example states the caller's path with a visible pattern placeholder.
#[test]
fn a_localsearch_row_without_its_command_names_rg_command() {
    for (row, path) in [
        (json!({}), None),
        (json!({"path": "src"}), Some("src")),
        (
            json!({"path": "src", "caseMode": "insensitive"}),
            Some("src"),
        ),
    ] {
        let (_, lines) = answered("localSearch", &json!({"queries": [row.clone()]}));
        assert!(lines[0].contains("rgCommand"), "{row}: {lines:?}");
        assert!(
            lines.iter().all(|line| !line.contains("matchString")),
            "{row}: {lines:?}"
        );
        let shown = shown_example("localSearch", row.clone());
        let command = shown["rgCommand"].as_str().expect("a command");
        let read = crate::contracts::rg_command::decode(command).expect("it reads");
        assert_eq!(
            read.get("path").and_then(Value::as_str),
            path,
            "{row} → {command}"
        );
    }
}

#[test]
fn a_reader_repair_preserves_the_requested_minification_and_selector() {
    for (tool, row) in [
        ("localFetch", json!({"path":"a.rs"})),
        (
            "ghGetFileContent",
            json!({"owner":"o","repo":"r","ref":"v1","path":"a.rs"}),
        ),
    ] {
        for (minify, view) in [(true, "compact"), (false, "content")] {
            let mut sent = row.clone();
            sent["matchString"] = json!(["foo", "bar"]);
            sent["minify"] = json!(minify);
            let shown = shown_example(tool, sent.clone());
            sent.as_object_mut().unwrap().shift_remove("minify");
            sent["view"] = json!(view);
            assert_eq!(shown, sent, "{tool}");
        }
    }
}

#[test]
fn a_missing_block_selector_shows_one_bounded_line() {
    for (tool, row) in [
        ("localFetch", json!({"path":"a.rs","block":true})),
        (
            "ghGetFileContent",
            json!({"owner":"o","repo":"r","ref":"v1","path":"a.rs","block":true}),
        ),
    ] {
        let shown = shown_example(tool, row.clone());
        let range = &shown["ranges"][0];
        assert!(range["startLine"].is_number(), "{tool}: {shown}");
        assert_eq!(range["endLine"], range["startLine"], "{tool}: {shown}");
        let mut expected = row;
        expected["ranges"] = json!([range]);
        assert_eq!(shown, expected);
    }
}

#[test]
fn a_mixed_commit_query_shows_each_accepted_form() {
    let tool = "ghSearchHistory";
    let row = json!({"operation":"commit","owner":"o","repo":"r","keywords":["fix"],"path":"src","limit":3});
    let (_, lines) = answered(tool, &json!({"queries":[row]}));
    let examples = lines
        .iter()
        .filter_map(|line| line.strip_prefix("Example: "))
        .map(|text| serde_json::from_str::<Value>(text).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(examples.len(), 2, "{lines:?}");
    for excluded in ["keywords", "path"] {
        let mut expected = row.clone();
        expected.as_object_mut().unwrap().shift_remove(excluded);
        let request = json!({"queries":[expected]});
        assert!(examples.contains(&request), "{lines:?}");
        crate::contracts::validate(tool, request).unwrap();
    }
}

/// One line sent where a range is declared is shown as that line's range.
#[test]
fn one_line_for_a_range_is_shown_as_its_range() {
    for sent in [json!("3"), json!(3)] {
        let shown = shown_example("localFetch", json!({"path": "a.rs", "ranges": [sent]}));
        assert_eq!(
            shown,
            json!({"path": "a.rs", "ranges": [{"startLine": 3, "endLine": 3}]})
        );
    }
}

/// A time bound under git's word (`since`) is refused with the range of the
/// row's operation that takes it, or the ranges to choose from, holding the
/// date sent, and no example that leaves the date out.
#[test]
fn a_time_bound_by_another_word_is_shown_in_its_range() {
    for (operation, word, places) in [
        (
            "commit",
            "since",
            vec![r#"{"committedAt":{"from":"2025-01-01"}}"#],
        ),
        (
            "pullRequest",
            "until",
            vec![
                r#"{"<range>":{"to":"2025-01-01"}}"#,
                "createdAt",
                "mergedAt",
            ],
        ),
    ] {
        let mut row = json!({"operation": operation, "owner": "pallets", "repo": "flask"});
        row[word] = json!("2025-01-01");
        let (_, lines) = answered("ghSearchHistory", &json!({"queries": [row]}));
        let text = lines.join("\n");
        assert!(text.contains("use 'filters': {"), "{text}");
        for place in places {
            assert!(text.contains(place), "{place}: {text}");
        }
        assert_eq!(example_line(&lines), None, "{text}");
    }
}

/// The same bound inside `filters` names the range beside it.
#[test]
fn a_time_bound_inside_filters_is_shown_as_the_range_there() {
    let (_, lines) = answered(
        "ghSearchHistory",
        &json!({"queries": [{"operation": "commit", "owner": "pallets", "repo": "flask",
            "filters": {"since": "2025-01-01"}}]}),
    );
    let text = lines.join("\n");
    assert!(
        text.contains(r#"use {"committedAt":{"from":"2025-01-01"}}"#),
        "{text}"
    );
    assert_eq!(example_line(&lines), None, "{text}");
}

/// A time range of another operation's rows is refused with the one this
/// operation takes.
#[test]
fn a_range_of_another_operation_names_the_one_this_takes() {
    let (_, lines) = answered(
        "ghSearchHistory",
        &json!({"queries": [{"operation": "commit", "owner": "pallets", "repo": "flask",
            "filters": {"createdAt": {"from": "2025-01-01T00:00:00Z"}}}]}),
    );
    let text = lines.join("\n");
    assert!(text.contains("use 'committedAt'"), "{text}");
    assert_eq!(example_line(&lines), None, "{text}");
}

/// A filter under a near name is shown under the declared one that takes its
/// value, with the value sent.
#[test]
fn a_filter_by_a_near_name_is_shown_renamed() {
    let (_, lines) = answered(
        "ghSearchHistory",
        &json!({"queries": [{"operation": "pullRequest", "owner": "pallets", "repo": "flask",
            "filters": {"merged": true, "author": "octocat"}}]}),
    );
    let text = lines.join("\n");
    assert!(text.contains("use 'isMerged'."), "{text}");
    let example = example_line(&lines).and_then(|line| line.strip_prefix("Example: "));
    let shown: Value = serde_json::from_str(example.expect("an example")).expect("json");
    assert_eq!(
        shown["queries"][0]["filters"],
        json!({"isMerged": true, "author": "octocat"})
    );
}

/// An example never leaves out a filter the row sent: without it the call
/// would answer another question. The cause alone says what to fix.
#[test]
fn no_example_drops_a_filter_the_row_sent() {
    for (tool, row) in [
        (
            "ghSearchHistory",
            json!({"operation": "pullRequest", "owner": "o", "repo": "r",
                "filters": {"nonsense": 1, "author": "octocat"}}),
        ),
        (
            "ghSearchRepo",
            json!({"operation": "search", "keywords": ["x"], "filters": {"wibble": "y"}}),
        ),
        (
            "ghSearchCode",
            json!({"owner": "o", "repo": "r", "keywords": ["x"], "language": "Rust"}),
        ),
    ] {
        let (_, lines) = answered(tool, &json!({"queries": [row]}));
        assert_eq!(example_line(&lines), None, "{tool}: {lines:?}");
    }
}

#[test]
fn an_unknown_operation_gets_an_explicit_accepted_example_preserving_the_path() {
    let shown = shown_example(
        "structureSearch",
        json!({"operation":"notAnOperation","path":"README.md"}),
    );
    assert!(shown["operation"].is_string(), "{shown}");
    assert_eq!(shown["path"], "README.md");
}

/// A form whose required `path` names one file (`syntaxTree`) never inherits
/// the directory default `"."` of a sibling walk form (`tree`), which fails
/// with `notAFile` on replay; it shows the `PATH` placeholder instead.
#[test]
fn a_missing_file_path_is_a_placeholder_not_another_forms_walk_default() {
    let shown = shown_example("structureSearch", json!({"operation":"syntaxTree"}));
    assert_eq!(shown["operation"], "syntaxTree", "{shown}");
    assert_eq!(shown["path"], "PATH", "{shown}");
}
