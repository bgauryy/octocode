//! What the example beside a refusal shows, and which coercions warn: the
//! example keeps a valid value where the row's own cannot stand, invents no
//! real-looking value, and a coercion is always said.
use super::repair_tests::{answered, shown_example};
use crate::contracts::normalized_input;
use serde_json::{Value, json};

fn example_line(lines: &[String]) -> Option<&String> {
    lines.iter().find(|line| line.starts_with("Example: "))
}

/// A text outside an enum that no sibling or near spelling explains is shown
/// as the allowed member nearest to it in spelling, never dropped with its
/// field: `merged` for an issue search is nearest to `closed`.
#[test]
fn a_refused_enum_text_is_shown_as_its_nearest_member() {
    let shown = shown_example(
        "ghSearchHistory",
        json!({"operation":"issue","owner":"pallets","repo":"flask","filters":{"state":"merged"}}),
    );
    assert_eq!(shown["filters"]["state"], "closed", "{shown}");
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
        "astSearch",
        json!({"operation":"match","path":".","rule":"identifier"}),
    );
    let rule = shown["rule"].as_object().expect("an object rule");
    assert!(rule.values().any(|value| value == "identifier"), "{shown}");
}

/// A number written as an integral float is read as the integer, silently:
/// the reading changes no value.
#[test]
fn an_integral_float_for_an_integer_is_read_silently() {
    let sent = json!({"queries":[{"path":".","matchString":["a"],"limit":3.0}]});
    let (read, warnings) = normalized_input("localSearch", sent);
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
            lines[0].contains("localSearch or astSearch"),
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
    // A field the other operation refuses (search sorts by no `pushedAt`)
    // is left out; the redirected filter stays.
    let shown = shown_example(
        "ghSearchRepo",
        json!({"operation":"list","owner":"pallets","filters":{"language":"Python"},
               "sort":{"by":"pushedAt","order":"desc"}}),
    );
    assert_eq!(
        shown,
        json!({"operation":"search","owner":"pallets","filters":{"language":"Python"}})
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
    // Every history key is pickable now, so the entry becomes its nearest key
    // the list lacks: never the bad name, never a held value twice.
    assert_eq!(
        shown["fields"],
        json!(["number", "title", "author", "mergedAt", "createdAt"]),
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
        ("localSearch", json!({"path":".","matchString":["x"]})),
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
    // Another host is no GitHub repository.
    let shown = shown_example(
        "ghGetFileContent",
        json!({"repo":"https://gitlab.com/group/project","path":"README.md"}),
    );
    assert_ne!(shown["owner"], "group", "{shown}");
}

/// A required choice the row never sent has no value the example may pick:
/// the first literal reads as a real choice and can contradict what was sent
/// (`parser: "typescript"` beside a Rust snippet). No example is shown; the
/// refusal names the field and every value it takes (2026-12-05 truth
/// audit).
#[test]
fn a_missing_required_choice_is_listed_not_picked() {
    let sent = json!({"queries":[{"operation":"syntaxTree","content":"fn main(){}"}]});
    let (_, lines) = answered("astSearch", &sent);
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
