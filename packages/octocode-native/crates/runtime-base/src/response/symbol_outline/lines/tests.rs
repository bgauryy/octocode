//! Q5 outline strings: one string per declaration, members after their
//! parent, and every field reads back.
use super::*;
use crate::response::numbered::fixture_rows;
use serde_json::json;

fn outline() -> Vec<Value> {
    vec![
        json!({"symbolName": "drop_answered_leads", "kind": "function", "line": 15, "endLine": 67,
            "docStartLine": 8, "exported": true}),
        json!({"symbolName": "Pager", "kind": "struct", "line": 70, "endLine": 120, "exportedAs": ["Pager", "default"],
        "members": [
            {"symbolName": "new", "kind": "method", "line": 74, "endLine": 80, "startLine": 73,
                "members": [{"symbolName": "inner", "kind": "function", "line": 76, "column": 9}]},
            {"symbolName": "reads_twice", "kind": "function", "line": 90, "testIdentity": {"framework": "rust"}},
        ]}),
        json!({"symbolName": "impl Display for (A, B)", "kind": "impl", "line": 130, "endLine": 140}),
        json!({"symbolName": "orphan", "kind": "method", "line": 150, "parent": "Hidden", "parentLine": 149}),
        json!({"symbolName": "loose", "line": 160, "parent": "Gone"}),
        json!({"symbolName": "case", "kind": "function", "line": 170,
            "testIdentity": {"framework": "jest", "name": "renders, then (updates)", "parameterized": true},
            "occurrenceId": "o-1", "sourceDigest": "abc"}),
    ]
}

/// The form bh-code measured: the line first (`<start>-<end>` for a
/// declaration over several lines, the span every outline row states), then
/// the kind and name, and the declaration's other facts in one tag group.
#[test]
fn each_declaration_is_one_line_first_string_with_its_members_after_it() {
    let lines = outline_lines(&outline());
    assert_eq!(
        lines[0],
        fixture_rows("15-67\tfunction drop_answered_leads (doc 8, exported)")
    );
    assert_eq!(
        lines[1],
        fixture_rows("70-120\tstruct Pager (as Pager|default)")
    );
    assert_eq!(lines[2], fixture_rows("74-80\t  method new (start 73)"));
    assert_eq!(lines[3], fixture_rows("76\t    function inner (col 9)"));
    assert_eq!(
        lines[4],
        fixture_rows("90\t  function reads_twice (test rust)")
    );
    assert_eq!(
        lines[5],
        fixture_rows("130-140\timpl impl Display for (A, B)")
    );
    assert_eq!(
        lines[6],
        fixture_rows("150\tmethod orphan (parent Hidden at 149)")
    );
    assert_eq!(lines[7], fixture_rows("160\t- loose (parent Gone)"));
    assert!(
        lines[8].starts_with(&fixture_rows("170\tfunction case (more {")),
        "{}",
        lines[8]
    );
    assert_eq!(lines.len(), 9, "one string per declaration");
    // One span form: no row states its end as a tag.
    assert!(
        lines
            .iter()
            .all(|line| !line.contains("(end ") && !line.contains(", end "))
    );
}

/// A one-line declaration is `<line>:<text>`: an `endLine` equal to its line
/// states nothing the line does not, so it reads back without one; an end
/// before the line (no span can state it) stays a tag.
#[test]
fn a_one_line_declaration_states_its_line_alone() {
    let one = json!({"symbolName": "f", "kind": "function", "line": 5, "endLine": 5});
    let lines = outline_lines(std::slice::from_ref(&one));
    assert_eq!(lines[0], fixture_rows("5\tfunction f"));
    assert_eq!(
        outline_row(&lines[0]).map(|(_, row)| row),
        Some(json!({"symbolName": "f", "kind": "function", "line": 5}))
    );
    let odd = json!({"symbolName": "g", "kind": "function", "line": 9, "endLine": 7});
    let lines = outline_lines(std::slice::from_ref(&odd));
    assert_eq!(lines[0], fixture_rows("9\tfunction g (end 7)"));
    assert_eq!(outline_row(&lines[0]).map(|(_, row)| row), Some(odd));
}

/// Every field of every declaration, members at any depth, reads back from
/// the strings: the form loses nothing.
#[test]
fn every_declaration_reads_back_from_its_string() {
    let rows = outline();
    let lines = outline_lines(&rows)
        .into_iter()
        .map(Value::from)
        .collect::<Vec<_>>();
    assert_eq!(rows_of_lines(&lines), Some(rows));
    // The strings are shorter than the objects they state.
    let size = |value: &[Value]| serde_json::to_string(value).expect("json").len();
    assert!(size(&lines) < size(&outline()));
}

/// A string a reader cannot read as an outline line is refused, not guessed.
#[test]
fn a_string_that_is_not_an_outline_line_is_refused() {
    for text in [
        "no gutter",
        "x\tfunction f",
        "5\t function odd indent",
        "5\tfunction f (end x)",
        // A declaration's row is a selected row, never a context row.
        "5-\tfunction f",
    ] {
        let text = fixture_rows(text);
        assert_eq!(outline_row(&text), None, "{text}");
    }
    // A span ends after its start.
    assert_eq!(outline_row("9-5:function f"), None);
    assert_eq!(
        rows_of_lines(&[json!(fixture_rows("5\t  function orphan member"))]),
        None,
        "a member needs a parent before it"
    );
    // A name holding ` (` that is not a tag group stays the name.
    assert_eq!(
        outline_row(&fixture_rows("9\tfunction f (x)")),
        Some((
            0,
            json!({"symbolName": "f (x)", "kind": "function", "line": 9})
        ))
    );
}

/// A row an outline lists at its `maxDepth` counts the members it does not
/// list (`membersUnlisted`) as `members N`, and the count reads back.
#[test]
fn a_row_at_the_depth_bound_counts_its_unlisted_members() {
    let rows = vec![
        json!({"symbolName": "Server", "kind": "class", "line": 15, "endLine": 67,
            "exported": true, "membersUnlisted": 14}),
        json!({"symbolName": "main", "kind": "function", "line": 70}),
    ];
    let lines = outline_lines(&rows);
    let row = outline_row(&lines[0]).expect("an outline line").1;
    assert_eq!(row["membersUnlisted"], rows[0]["membersUnlisted"]);
    assert!(!lines[0].contains("more {"), "{}", lines[0]);
    assert!(!lines[1].contains("members"), "{}", lines[1]);
    let strings = lines.into_iter().map(Value::from).collect::<Vec<_>>();
    assert_eq!(rows_of_lines(&strings), Some(rows));
}

/// A declaration stated without its name (a code search states one whose
/// line is a listed hit line by kind and lines alone) leaves no empty name
/// slot: `"17-60:function"`, and it reads back with its empty name.
#[test]
fn a_nameless_declaration_leaves_no_empty_name_slot() {
    let rows = vec![
        json!({"symbolName": "", "kind": "function", "line": 17, "endLine": 60}),
        json!({"symbolName": "", "kind": "section", "line": 70}),
        json!({"symbolName": "(anonymous)", "kind": "function", "line": 80, "endLine": 90}),
    ];
    let lines = outline_lines(&rows);
    assert_eq!(lines[0], fixture_rows("17-60\tfunction"));
    assert_eq!(lines[2], fixture_rows("80-90\tfunction (anonymous)"));
    for (line, row) in lines.iter().zip(&rows) {
        assert_eq!(
            outline_row(line).map(|(_, row)| row).as_ref(),
            Some(row),
            "{line}"
        );
    }
    let strings = lines.into_iter().map(Value::from).collect::<Vec<_>>();
    assert_eq!(rows_of_lines(&strings), Some(rows));
}
