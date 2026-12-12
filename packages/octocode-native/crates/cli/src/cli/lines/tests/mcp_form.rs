//! The MCP form of the text ([`Form::MCP`]): the same renderer, with calls
//! as the call objects JSON holds, exact fractions and the notes after the
//! content. And the layouts both forms share that an MCP reader depends on:
//! one label per declaration, one layout for source lines and for the pieces
//! of a split text, one place for what a response states for every row.
use super::done_facts::commands;
use super::recorded_results::recorded;
use super::*;

fn mcp(tool: ToolId, structured: &Value, query: &Value) -> Lines {
    render_as(tool, structured, query, None, Form::MCP).expect("lines")
}

/// The value of each `# … label: value` line of `out`, for the calls a
/// reader runs: `(label, value)`.
fn call_lines(out: &str) -> Vec<(&str, &str)> {
    out.lines()
        .filter_map(|line| line.strip_prefix("# "))
        .filter_map(|line| line.split_once(": "))
        .filter(|(_, value)| value.starts_with('{'))
        .collect()
}

/// Every call a recorded result declares, as the JSON reply holds it.
fn declared_calls(tool: ToolId, structured: &Value) -> Vec<Value> {
    let mut calls = Vec::new();
    octocode_runtime_base::response::continuations::visit_calls(
        tool,
        structured,
        &mut |call, _| calls.push(call.clone()),
    )
    .expect("the result matches its schema");
    calls
}

/// Every call of every recorded result prints once in the MCP form as the
/// object the JSON reply holds, so a client sends its `input` unchanged; no
/// line is a shell command. The terminal form prints the same calls as
/// commands.
#[test]
fn every_recorded_call_prints_as_the_call_json_holds() {
    let mut checked = 0;
    for call in recorded() {
        let declared = declared_calls(call.tool, &call.result);
        let text = mcp(call.tool, &call.result, &call.query);
        assert_eq!(text.notes, "", "{}: notes are in the text", call.label);
        let mut printed: Vec<Value> = call_lines(&text.out)
            .into_iter()
            .filter_map(|(_, value)| serde_json::from_str(value).ok())
            .collect();
        for expected in &declared {
            let at = printed.iter().position(|call| call == expected);
            let at = at.unwrap_or_else(|| panic!("{}: {expected} in\n{}", call.label, text.out));
            printed.swap_remove(at);
            checked += 1;
        }
        let mut as_commands = Vec::new();
        commands(&call.result, &mut as_commands);
        for (command, _) in &as_commands {
            assert!(
                !text.out.contains(command.as_str()),
                "{}: {command} in\n{}",
                call.label,
                text.out
            );
        }
    }
    assert!(checked > 0, "the recordings hold calls");
}

/// The MCP form adds nothing and drops nothing: with its calls and its
/// fractions as the terminal prints them, its text is the terminal's stdout
/// followed by the terminal's stderr notes.
#[test]
fn the_mcp_text_is_the_terminal_content_then_its_notes() {
    let terminal_calls = Form {
        notes_inline: true,
        ..Form::TERMINAL
    };
    let mut with_notes = 0;
    for call in recorded() {
        let terminal = render(call.tool, &call.result, &call.query, None).expect("lines");
        let inline =
            render_as(call.tool, &call.result, &call.query, None, terminal_calls).expect("lines");
        let expected: Vec<&str> = [terminal.out.as_str(), terminal.notes.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        assert_eq!(inline.out, expected.join("\n"), "{}", call.label);
        assert_eq!(inline.notes, "", "{}", call.label);
        with_notes += usize::from(!terminal.notes.is_empty());
        // Each form parameter is independent: the MCP form has as many lines.
        let mcp = mcp(call.tool, &call.result, &call.query);
        assert_eq!(
            mcp.out.lines().count(),
            inline.out.lines().count(),
            "{}",
            call.label
        );
    }
    assert!(with_notes > 0, "the recordings hold notes");
}

/// A fraction prints as JSON holds it in the MCP form, and rounded on a
/// terminal.
#[test]
fn a_fraction_is_exact_in_the_mcp_form() {
    let exact = 0.040_510_453_413_945_17_f64;
    let result = json!({"results": [{"index": 0, "data": {"score": exact}}]});
    let printed = |text: &str| -> f64 {
        let line = text.lines().find(|line| line.starts_with("score: "));
        line.and_then(|line| line["score: ".len()..].parse().ok())
            .unwrap_or_else(|| panic!("a score in\n{text}"))
    };
    let text = mcp(ToolId::LocalFetch, &result, &json!({}));
    assert_eq!(
        printed(&text.out).to_bits(),
        exact.to_bits(),
        "{}",
        text.out
    );
    let terminal = render(ToolId::LocalFetch, &result, &json!({}), None).expect("lines");
    assert_ne!(printed(&terminal.out).to_bits(), exact.to_bits());
}

/// A call's `reason` stays inside the call object, so the whole value
/// still parses; the terminal prints it after the command.
#[test]
fn a_call_keeps_its_reason_in_the_call() {
    fn first_related(value: &mut Value) -> Option<&mut Value> {
        match value {
            Value::Object(fields) => {
                if fields
                    .get("related")
                    .is_some_and(|related| related[0].is_object())
                {
                    return fields.get_mut("related")?.get_mut(0);
                }
                fields.values_mut().find_map(first_related)
            }
            Value::Array(items) => items.iter_mut().find_map(first_related),
            _ => None,
        }
    }
    let mut call = recorded()
        .into_iter()
        .find(|call| call.result.to_string().contains("\"related\":[{"))
        .expect("a recorded lead");
    let lead = first_related(&mut call.result).expect("the lead");
    lead["reason"] = json!("why this lead");
    let lead = lead.clone();
    let text = mcp(call.tool, &call.result, &call.query);
    let printed = call_lines(&text.out)
        .into_iter()
        .filter_map(|(_, value)| serde_json::from_str::<Value>(value).ok())
        .any(|printed| printed == lead);
    assert!(printed, "{lead} in\n{}", text.out);
    let terminal = render(call.tool, &call.result, &call.query, None).expect("lines");
    assert!(
        terminal.notes.contains("  # why this lead"),
        "{}",
        terminal.notes
    );
}

/// One file's hits in the declarations the tool states as line-first
/// strings (`N:kind name (end M)`), as `localSearch` returns them.
fn hits_in_two_declarations() -> Value {
    published(json!({"results": [{"index": 0, "data": {"files": [{
        "path": "a.rs",
        "declarations": [
            "1-5\tfunction first",
            "6-9\tfunction second",
            "2\tfunction nested"
        ],
        "matches": [
            {"line": 2, "value": "needle();", "enclosing": 0, "declaration": 2},
            {"line": 3, "value": "needle();", "enclosing": 0},
            {"line": 4, "value": "needle();", "enclosing": 0},
            {"line": 7, "value": "needle();", "enclosing": 1},
            {"line": 8, "value": "needle();", "enclosing": 1}
        ]
    }]}}]}))
}

/// L12: a declaration is stated once for the run of hits it encloses, in
/// whichever form the tool states it, and every hit still prints.
#[test]
fn a_declaration_is_stated_once_for_the_hits_it_encloses() {
    let result = hits_in_two_declarations();
    let declarations = result["results"][0]["data"]["files"][0]["declarations"]
        .as_array()
        .expect("declarations")
        .clone();
    for form in [Form::TERMINAL, Form::MCP] {
        let text = render_as(ToolId::LocalSearch, &result, &json!({}), None, form).expect("lines");
        for declaration in &declarations {
            let label = declaration.as_str().expect("a line-first string");
            assert_eq!(
                text.out.matches(label).count(),
                1,
                "{label} in\n{}",
                text.out
            );
        }
        // The label sits on the first hit of its run.
        let first_of_second = text.out.lines().find(|line| line.starts_with("7:"));
        assert!(
            first_of_second.is_some_and(|line| line.contains("function second")),
            "{}",
            text.out
        );
        for line in [2, 3, 4, 7, 8] {
            let hit = format!("{line}:needle();");
            assert_eq!(text.out.matches(&hit).count(), 1, "{hit} in\n{}", text.out);
        }
        // The declaring hit states the declaration it declares, after the
        // one around it.
        let declaring = text.out.lines().find(|line| line.starts_with("2:"));
        assert!(
            declaring.is_some_and(|line| line.ends_with(&format!(
                "[{} declares {}]",
                fixture_rows("1-5\tfunction first"),
                fixture_rows("2\tfunction nested")
            ))),
            "{}",
            text.out
        );
    }
}

/// A declaring hit's declaration prints as words in either row form, one
/// per declaring hit of a merged window; no index is left for the reader
/// to resolve.
#[test]
fn a_declaring_hit_states_the_declaration_it_declares() {
    let result = json!({"results": [{"index": 0, "data": {"files": [{
        "path": "a.rs",
        "declarations": [
            {"symbolName": "first", "kind": "function", "line": 1, "endLine": 5},
            fixture_rows("6-9\tfunction second")
        ],
        "matches": [
            {"line": 1, "value": "fn first() {", "declaration": 0},
            {"line": 6, "value": "fn second() {", "declaration": [1, 0]}
        ]
    }]}}]});
    for form in [Form::TERMINAL, Form::MCP] {
        let text = render_as(ToolId::LocalSearch, &result, &json!({}), None, form).expect("lines");
        assert!(
            text.out.contains("[declares function first 1-5]"),
            "{}",
            text.out
        );
        assert!(
            text.out.contains(&format!(
                "[declares {}, function first 1-5]",
                fixture_rows("6-9\tfunction second")
            )),
            "{}",
            text.out
        );
        assert!(!text.out.contains("declaration "), "{}", text.out);
    }
}

/// A row that only calls something declares nothing: where its line opens
/// several declarations, or another row shows the same line, only an index
/// says what a row declares. What no row claims still prints.
#[test]
fn a_row_on_a_crowded_line_claims_no_declaration_it_does_not_name() {
    let result = json!({"results": [{"index": 0, "data": {"files": [
        {
            "path": "min.js",
            "declarations": ["1:function alpha", "1:function beta"],
            "matches": [
                "1:function alpha(){ (declares 0, col 10)",
                "1:return NEEDLE()} (in 1, col 6051)"
            ]
        },
        {
            "path": "k.ts",
            "declarations": ["2:class K", "2:method run"],
            "matches": ["2:class K { run() { return NEEDLE; } } (in 1)"]
        },
        {
            "path": "one.js",
            "declarations": ["3-9:function gamma"],
            "matches": [
                "3:NEEDLE(); (col 1)",
                "3:function gamma(){ (declares 0, col 900)"
            ]
        }
    ]}}]});
    for form in [Form::TERMINAL, Form::MCP] {
        let text = render_as(ToolId::LocalSearch, &result, &json!({}), None, form).expect("lines");
        let row = |needle: &str| {
            text.out
                .lines()
                .find(|line| line.contains(needle))
                .unwrap_or_else(|| panic!("{needle} in\n{}", text.out))
        };
        assert!(
            row("function alpha(){").contains("declares 1:function alpha"),
            "{}",
            text.out
        );
        for calls in ["return NEEDLE()}", "class K {", "3:NEEDLE();"] {
            assert!(!row(calls).contains("declares"), "{calls}\n{}", text.out);
        }
        assert!(
            row("function gamma(){").contains("declares 3-9:function gamma"),
            "{}",
            text.out
        );
        // Held by nothing a row names, and still told.
        assert!(text.out.contains("2:class K"), "{}", text.out);
        assert_eq!(text.out.matches("2:class K").count(), 1 + 1, "{}", text.out);
    }
}

/// L12: a later part of a file names its declarations by index alone (an
/// earlier part stated them): the index too is stated once per run.
#[test]
fn an_index_of_a_declaration_stated_earlier_is_stated_once_per_run() {
    let mut result = hits_in_two_declarations();
    result["results"][0]["data"]["files"][0]
        .as_object_mut()
        .expect("file")
        .shift_remove("declarations");
    let text = mcp(ToolId::LocalSearch, &result, &json!({}));
    for index in [0, 1] {
        let label = format!("enclosing {index}");
        assert_eq!(
            text.out.matches(&label).count(),
            1,
            "{label} in\n{}",
            text.out
        );
    }
}

/// A hit outside every declaration ends the run, so a later hit of the
/// same declaration states it again: no hit reads as enclosed by default.
#[test]
fn a_hit_outside_every_declaration_ends_the_run() {
    let result = json!({"results": [{"index": 0, "data": {"files": [{
        "path": "a.rs",
        "declarations": [fixture_rows("1-9\tclass Outer")],
        "matches": [
            {"line": 2, "value": "needle();", "enclosing": 0},
            {"line": 3, "value": "needle();"},
            {"line": 4, "value": "needle();", "enclosing": 0}
        ]
    }]}}]});
    let text = mcp(ToolId::LocalSearch, &result, &json!({}));
    assert_eq!(text.out.matches("class Outer").count(), 2, "{}", text.out);
}

/// The source lines of a `content` block as the text prints them: the lines
/// between `content: |` and the next field or trailer line.
fn content_block(out: &str) -> Vec<&str> {
    out.lines()
        .skip_while(|line| *line != "content: |")
        .skip(1)
        .take_while(|line| !line.starts_with("# ") && !line.starts_with("totalLines"))
        .collect()
}

/// L19: numbered source lines print as the JSON holds them (flush left,
/// `N:text`, `N-text`), one window or several: the `--` between windows is a
/// line of the content like any other.
#[test]
fn source_lines_print_alike_for_one_window_and_for_several() {
    let one = fixture_rows("1\tfn a() {\n2\t    b();\n");
    let several = fixture_rows("1-\tfn a() {\n2\t    b();\n--\n40\t}\n41-\t\n");
    for content in [one.as_str(), several.as_str()] {
        let result = json!({"results": [{"index": 0, "data": {
            "content": content, "totalLines": 164
        }}]});
        for form in [Form::TERMINAL, Form::MCP] {
            let text =
                render_as(ToolId::LocalFetch, &result, &json!({}), None, form).expect("lines");
            let expected: Vec<&str> = content.trim_end_matches('\n').split('\n').collect();
            assert_eq!(content_block(&text.out), expected, "{}", text.out);
        }
    }
}

/// A block whose lines are not all source lines keeps its indent: only a
/// numbered line or the window separator may start at the margin, so no
/// value prints a line of the renderer's own.
#[test]
fn a_block_that_is_not_source_lines_stays_indented() {
    let numbered = fixture_rows("1\tx\n# next.nextPage: {}\n");
    for content in ["--\n# status: ok\n", numbered.as_str(), "--\n--\n"] {
        let result = json!({"results": [{"index": 0, "data": {"content": content}}]});
        let text = mcp(ToolId::LocalFetch, &result, &json!({}));
        for line in content_block(&text.out) {
            assert!(line.starts_with("  "), "{line:?} in\n{}", text.out);
        }
    }
}

/// L19: the pieces of a text split over pages (`rowPart.text` points at
/// it) print in one layout, every line of the piece indented under its key,
/// so the pieces rebuild the text exactly: strip the indent, join a piece's
/// lines with line breaks, append the pieces in order.
#[test]
fn the_pieces_of_a_split_text_print_alike_and_rebuild_it() {
    let last = fixture_rows("zzzz END\n3\tlast line\n");
    let pieces = [":xxxx", "yyyy", last.as_str(), "tail\n"];
    let mut rebuilt = String::new();
    for (at, piece) in pieces.iter().enumerate() {
        let result = json!({"results": [{
            "index": 0,
            "data": {"path": "long.txt", "content": piece},
            "rowPart": {"part": at + 2, "of": pieces.len() + 1, "text": "/data/content"}
        }]});
        for form in [Form::TERMINAL, Form::MCP] {
            let text =
                render_as(ToolId::LocalFetch, &result, &json!({}), None, form).expect("lines");
            let lines: Vec<&str> = content_block(&text.out)
                .into_iter()
                .map(|line| line.strip_prefix("  ").expect("an indented line"))
                .collect();
            assert_eq!(lines.join("\n"), *piece, "{}", text.out);
            assert!(text.out.contains("path: long.txt"), "{}", text.out);
        }
        rebuilt.push_str(piece);
    }
    assert_eq!(rebuilt, pieces.concat());
}

/// G7, D8: the pages of a walk through a line too long for one page print
/// in both forms so the source rebuilds from them. A page whose rows all
/// start a source line prints them at the margin, `N:text`; a page that
/// opens inside the long line states `continuesLine` and prints its content
/// in the one layout of a split text, whatever it holds (the middle of the
/// line, or its end and the lines after): every line indented under its
/// key, so stripping the indent and joining the lines gives the page's
/// content exactly. Dropping each gutter and joining in page order gives the
/// source.
#[test]
fn the_pages_of_a_long_line_walk_print_their_lines_and_rebuild_the_source() {
    let long = "w ".repeat(60);
    let (head, rest) = long.split_at(40);
    let (middle, tail) = rest.split_at(40);
    let source = format!("one\ntwo\n{long}\nfour\n");
    // (content as published, continuesLine, unit)
    let pages = [
        (
            fixture_rows(&format!("1\tone\n2\ttwo\n3\t{head}")),
            None,
            "bytes",
        ),
        (middle.to_owned(), Some(3), "bytes"),
        (
            fixture_rows(&format!("{tail}\n4\tfour\n")),
            Some(3),
            "bytes",
        ),
    ];
    for form in [Form::TERMINAL, Form::MCP] {
        let mut rebuilt = String::new();
        for (content, continues, unit) in &pages {
            let mut data = json!({"content": content,
                "pagination": {"unit": unit, "offset": 0, "length": 1}});
            if let Some(line) = continues {
                data["continuesLine"] = json!(line);
            }
            let result = json!({"results": [{"index": 0, "data": data}]});
            let text =
                render_as(ToolId::LocalFetch, &result, &json!({}), None, form).expect("lines");
            assert_eq!(
                text.out.contains("continuesLine: 3"),
                continues.is_some(),
                "{}",
                text.out
            );
            let block: Vec<&str> = text
                .out
                .lines()
                .skip_while(|line| *line != "content: |")
                .skip(1)
                .take_while(|line| {
                    !line.starts_with("# ")
                        && !line.starts_with("continuesLine")
                        && !line.starts_with("pagination")
                })
                .collect();
            let lines: Vec<&str> = match continues {
                // One layout for every continued page: each line indented.
                Some(_) => {
                    let lines: Vec<&str> = block
                        .iter()
                        .map(|line| line.strip_prefix("  ").expect("an indented line"))
                        .collect();
                    assert_eq!(lines.join("\n"), *content, "{}", text.out);
                    lines
                }
                None => block,
            };
            let texts: Vec<&str> = lines
                .iter()
                .enumerate()
                .map(|(at, row)| {
                    // The first row of a continued page is the rest of a line.
                    if (at == 0 && continues.is_some()) || row.is_empty() {
                        return *row;
                    }
                    octocode_runtime_base::response::numbered::numbered_row(row)
                        .expect("a gutter")
                        .text
                })
                .collect();
            rebuilt.push_str(&texts.join("\n"));
            // A margin page's last line break ends its last line.
            if continues.is_none() && content.ends_with('\n') {
                rebuilt.push('\n');
            }
        }
        assert_eq!(rebuilt, source, "{form:?}");
    }
}

/// G5: an incomplete mark the response states once for every row
/// (`shared.data.partialReasons`) prints where a row's own does and under
/// the same label: one `# partialReasons: …` trailer line, never a bare
/// block above the first row.
#[test]
fn a_shared_incomplete_mark_prints_as_a_trailer_line() {
    let row = |index: u64| {
        json!({"index": index, "data": {
            "issues": [{"number": index + 1, "title": "t"}],
            "pagination": {"offset": 0, "total": 1000}
        }})
    };
    let shared = json!({"data": {"partialReasons": ["providerResultCap"], "commitSha": "fdf7a1"}});
    let own = json!({"results": [{"index": 0, "data": {
        "issues": [{"number": 1, "title": "t"}],
        "partialReasons": ["providerResultCap"]
    }}]});
    let own = render(ToolId::GhSearchHistory, &own, &json!({}), None).expect("lines");
    let own_line = own
        .out
        .lines()
        .find(|line| line.contains("partialReasons"))
        .expect("a row's own mark");
    assert!(own_line.starts_with("# "), "{}", own.out);
    for rows in [vec![row(0)], vec![row(0), row(1)]] {
        let result = json!({"results": rows, "shared": shared});
        for form in [Form::TERMINAL, Form::MCP] {
            let text =
                render_as(ToolId::GhSearchHistory, &result, &json!({}), None, form).expect("lines");
            let marks: Vec<&str> = text
                .out
                .lines()
                .filter(|line| line.contains("partialReasons"))
                .collect();
            assert_eq!(marks, [own_line], "{}", text.out);
            assert!(!text.out.contains("- providerResultCap"), "{}", text.out);
            // What identifies the source stays stated once, first.
            assert!(text.out.starts_with("commitSha: fdf7a1"), "{}", text.out);
        }
    }
}

/// In a batch, the MCP text prints a row's `related[]` leads right after
/// that row, not after the last row; the terminal keeps every note for
/// stderr.
#[test]
fn a_rows_related_leads_follow_that_row_in_a_batch() {
    let lead = json!({"kind":"related","tool":"ghSearchRepo","input":{"queries":[{"operation":"list","owner":"o","limit":10}]}});
    let structured = json!({"results":[
        {"index":0,"data":{"errorCode":"notFound","errorClass":"correctInput","error":"gone","related":[lead]}},
        {"index":1,"data":{"errorCode":"notFound","errorClass":"correctInput","error":"also gone"}},
    ]});
    let query = json!({"queries":[{"owner":"o","repo":"a"},{"owner":"o","repo":"b"}]});
    let text = mcp(ToolId::GhCloneRepo, &structured, &query).out;
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle} in {text}"))
    };
    assert!(at("## results[0]") < at("results[0] related[0]"), "{text}");
    assert!(at("results[0] related[0]") < at("## results[1]"), "{text}");
    let terminal = render(ToolId::GhCloneRepo, &structured, &query, None).expect("lines");
    assert!(!terminal.out.contains("related[0]"), "{}", terminal.out);
    assert!(
        terminal.notes.contains("results[0] related[0]"),
        "{}",
        terminal.notes
    );
}
