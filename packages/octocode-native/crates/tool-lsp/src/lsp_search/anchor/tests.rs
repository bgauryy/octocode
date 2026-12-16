use super::*;
use octocode_test_support::json_fixture;

/// `config: target.config.clone()` spells `config` twice: the receipt
/// counts them and names the other by occurrence, column and qualified
/// name; a line with one occurrence says nothing more.
#[test]
fn a_repeated_name_on_the_line_names_its_alternatives() {
    let source = "fn f(target: T) -> L {\n    L { config: target.config.clone() }\n}\n";
    let query: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{
                "operation": "definition",
                "path": "/w/a.rs",
                "symbolName": "config",
                "line": 2
            }"#,
    ))
    .expect("query");
    let anchor = resolve_anchor(&query, "/w/a.rs", "file:///w/a.rs", Some(source)).expect("anchor");
    let symbol = anchor.resolved_symbol.expect("receipt");
    assert_eq!(symbol["occurrencesOnLine"], 2, "{symbol}");
    assert_eq!(
        symbol["alternatives"],
        json_fixture(
            r#"[
                    {
                        "occurrence": 1,
                        "foundAtColumn": 24,
                        "symbolName": "target.config"
                    }
                ]"#
        ),
        "{symbol}"
    );
    let single: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{
                "operation": "definition",
                "path": "/w/a.rs",
                "symbolName": "target",
                "line": 1
            }"#,
    ))
    .expect("query");
    let anchor =
        resolve_anchor(&single, "/w/a.rs", "file:///w/a.rs", Some(source)).expect("anchor");
    assert!(
        anchor
            .resolved_symbol
            .expect("receipt")
            .get("alternatives")
            .is_none()
    );
}

/// A name that is not on its line resolves to the nearest line that
/// spells it; the nearest one on the other side of the asked line is
/// named as the alternative, however far, and a name found on its own
/// line names none.
#[test]
fn a_name_off_its_line_names_the_nearest_line_on_the_other_side() {
    let source = format!(
        "function run() {{}}\n{}obj.run();\n",
        "// filler\n".repeat(8)
    );
    let receipt = |line: u32| {
        let query: LspSearchQuery = serde_json::from_value(json!({
            "operation": "definition", "path": "/w/a.ts", "symbolName": "run", "line": line
        }))
        .expect("query");
        resolve_anchor(&query, "/w/a.ts", "file:///w/a.ts", Some(&source))
            .expect("anchor")
            .resolved_symbol
            .expect("receipt")
    };
    // Line 7 is three lines from the call on line 10 and six from the
    // declaration on line 1.
    let off = receipt(7);
    assert_eq!(off["foundAtLine"], 10, "{off}");
    assert_eq!(off["lineDeviation"], 3, "{off}");
    assert_eq!(
        off["alternatives"],
        json_fixture(
            r#"[
                    {
                        "foundAtLine": 1,
                        "foundAtColumn": 10,
                        "lineDeviation": 6
                    }
                ]"#
        ),
        "{off}"
    );
    let other = receipt(3);
    assert_eq!(other["foundAtLine"], 1, "{other}");
    assert_eq!(
        other["alternatives"],
        json_fixture(
            r#"[
                    {
                        "foundAtLine": 10,
                        "foundAtColumn": 5,
                        "lineDeviation": 7
                    }
                ]"#
        ),
        "{other}"
    );
    assert!(receipt(10).get("alternatives").is_none());
    assert!(receipt(1).get("alternatives").is_none());
}

/// A stale line resolves to the nearest spelling the resolver accepts;
/// every other spelling it chose among is as likely the one meant, on
/// either side of the asked line, and the receipt names each (nearest
/// first), with the nearest one on the other side however far.
#[test]
fn a_name_off_its_line_names_every_spelling_the_resolver_chose_among() {
    let source = format!(
        "fn a() {{}}\nfn check() {{}}\nfn b() {{ check(); }}\n// filler\n// asked\n{}fn c() {{ check(); }}\n",
        "// filler\n".repeat(14)
    );
    let query: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{
                "operation": "hover",
                "path": "/w/a.rs",
                "symbolName": "check",
                "line": 5
            }"#,
    ))
    .expect("query");
    let receipt = resolve_anchor(&query, "/w/a.rs", "file:///w/a.rs", Some(&source))
        .expect("anchor")
        .resolved_symbol
        .expect("receipt");
    assert_eq!(receipt["foundAtLine"], 3, "{receipt}");
    assert_eq!(receipt["lineDeviation"], 2, "{receipt}");
    assert_eq!(
        receipt["alternatives"],
        json_fixture(
            r#"[
                    {
                        "foundAtLine": 2,
                        "foundAtColumn": 4,
                        "lineDeviation": 3
                    },
                    {
                        "foundAtLine": 20,
                        "foundAtColumn": 10,
                        "lineDeviation": 15
                    }
                ]"#
        ),
        "{receipt}"
    );
}

/// A line too far from every spelling resolves to the file's one
/// declaration, by that rule and not by nearness: the spelling nearest the
/// asked line, on each side, is as likely the one meant, and the receipt
/// names it however far.
#[test]
fn a_line_far_from_every_spelling_names_the_nearest_one_beside_the_declaration() {
    let source = format!(
        "fn check() {{}}\nfn a() {{ check(); }}\n{}fn b() {{ check(); }}\n{}",
        "// filler\n".repeat(20),
        "// filler\n".repeat(20)
    );
    let near = 23_u32;
    let asked = near + 2 * DEFAULT_RADIUS as u32 + 1;
    let anchor = resolve_anchor(
        &line_query("check", asked),
        "/w/a.rs",
        "file:///w/a.rs",
        Some(&source),
    )
    .expect("anchor");
    let receipt = anchor.resolved_symbol.expect("receipt");
    assert_eq!(receipt["foundAtLine"], 1, "{receipt}");
    let lines = alternative_lines(&receipt);
    assert_eq!(lines.first(), Some(&near), "{receipt}");
    // The anchor moved off the asked line: the row says so, names the line
    // used and the other spellings, since the answer may be another's.
    let warning = anchor.warning.expect("a moved anchor warns");
    assert!(warning.contains(&asked.to_string()), "{warning}");
    assert!(warning.contains("line 1"), "{warning}");
    assert!(warning.contains(&near.to_string()), "{warning}");
}

/// A name found on its own line is the anchor asked for: no warning, and no
/// line stated beyond the request's. One found off its line with no other
/// spelling warns of the line used and names no alternative.
#[test]
fn only_a_moved_anchor_warns() {
    let source = format!("fn only() {{}}\n{}", "// filler\n".repeat(6));
    let anchor = |line: u32| {
        resolve_anchor(
            &line_query("only", line),
            "/w/a.rs",
            "file:///w/a.rs",
            Some(&source),
        )
        .expect("anchor")
    };
    assert!(anchor(1).warning.is_none());
    let moved = anchor(3);
    let warning = moved.warning.expect("a moved anchor warns");
    assert!(
        warning.contains("line 3") && warning.contains("line 1"),
        "{warning}"
    );
    assert!(!warning.contains("alternatives"), "{warning}");
}

/// A `line` far from every spelling resolves to the file's one declaration;
/// the other lines that spell the name may belong to another symbol of that
/// name, so the row's warning names every one of them, not only the nearest
/// on each side.
#[test]
fn a_far_line_resolving_to_the_declaration_warns_of_every_other_spelling() {
    let source = format!(
        "fn check() {{}}\n{}fn a() {{ check(); }}\n{}fn b() {{ check(); }}\n{}fn c() {{ check(); }}\n",
        "// filler\n".repeat(30),
        "// filler\n".repeat(30),
        "// filler\n".repeat(30),
    );
    let calls: Vec<u32> = source
        .lines()
        .enumerate()
        .filter(|(index, line)| *index > 0 && line.contains("check()"))
        .map(|(index, _)| u32::try_from(index).expect("line") + 1)
        .collect();
    assert_eq!(calls.len(), 3);
    let asked = 1 + 2 * DEFAULT_RADIUS as u32 + 1;
    let anchor = resolve_anchor(
        &line_query("check", asked),
        "/w/a.rs",
        "file:///w/a.rs",
        Some(&source),
    )
    .expect("anchor");
    let warning = anchor.warning.expect("a moved anchor warns");
    for line in calls {
        assert!(warning.contains(&line.to_string()), "{line}: {warning}");
    }
}

/// A line past the end of the file names no line of it: the read is
/// refused, stating the file's length and the lines that spell the name, so
/// no identity is chosen by name alone.
#[test]
fn a_line_past_the_end_is_refused_naming_the_length_and_the_spellings() {
    let source = "fn check() {}\nfn a() { check(); }\nfn b() { check(); }\n";
    let length = source.lines().count();
    let asked = u32::try_from(length).expect("lines") + 1_000;
    let refused = resolve_anchor(
        &line_query("check", asked),
        "/w/a.rs",
        "file:///w/a.rs",
        Some(source),
    )
    .expect_err("a line outside the file anchors nothing")
    .to_string();
    assert!(refused.contains(&asked.to_string()), "{refused}");
    assert!(refused.contains(&format!("{length} lines")), "{refused}");
    for line in 1..=length {
        assert!(refused.contains(&line.to_string()), "{line}: {refused}");
    }
    // The file's last line is still a line of it.
    let last = u32::try_from(length).expect("lines");
    assert!(
        resolve_anchor(
            &line_query("check", last),
            "/w/a.rs",
            "file:///w/a.rs",
            Some(source)
        )
        .is_ok()
    );
}

fn line_query(name: &str, line: u32) -> LspSearchQuery {
    serde_json::from_value(serde_json::json!({
        "operation": "references",
        "path": "/w/a.rs",
        "symbolName": name,
        "line": line
    }))
    .expect("query")
}

fn alternative_lines(receipt: &Value) -> Vec<u32> {
    receipt["alternatives"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|alternative| alternative["foundAtLine"].as_u64())
        .filter_map(|line| u32::try_from(line).ok())
        .collect()
}

#[test]
fn a_stored_anchor_never_answers_for_edited_text() {
    let path = "/memo/anchor.ts";
    let before = "export function moved() {}\n";
    let after = "\n\nexport function moved() {}\n";
    let first = resolve_symbol(path, before, "moved", Some(1), None).expect("first");
    let again = resolve_symbol(path, before, "moved", Some(1), None).expect("again");
    assert_eq!(
        (again.found_at_line, again.position.character),
        (first.found_at_line, first.position.character)
    );
    let edited = resolve_symbol(path, after, "moved", Some(1), None).expect("edited");
    assert_eq!(edited.found_at_line, 3);
    assert_ne!(edited.position.line, first.position.line);
}

/// A Rust impl row's name (structureSearch `Trait for Type`, rust-analyzer's
/// `impl Trait for Type` / `impl Type`) anchors on the implementing
/// type, the identifier an inherent impl row names.
#[test]
fn impl_block_names_anchor_on_the_self_type() {
    let source =
        "struct Wrap<T>(T);\nimpl<T: Clone> std::fmt::Debug for Wrap<T> {}\nimpl Wrap<u8> {}\n";
    let type_column = source.lines().nth(1).unwrap().find("Wrap").unwrap() as u32;
    for name in [
        "std::fmt::Debug for Wrap",
        "impl<T: Clone> std::fmt::Debug for Wrap<T>",
        "Debug for Wrap",
    ] {
        let resolved = resolve_symbol("/a.rs", source, name, Some(2), None)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            (resolved.found_at_line, resolved.position.character),
            (2, type_column),
            "{name}"
        );
    }
    let inherent =
        resolve_symbol("/a.rs", source, "impl Wrap<u8>", Some(3), None).expect("inherent impl");
    assert_eq!(
        (inherent.found_at_line, inherent.position.character),
        (3, 5)
    );
}

/// The anchored request `fields` adds to: `symbolName` in `/w/a.rs`.
fn named(fields: &str) -> LspSearchQuery {
    serde_json::from_value(json_fixture(&format!(
        r#"{{"operation": "callers", "path": "/w/a.rs", "symbolName": "run"{fields}}}"#
    )))
    .expect("query")
}

/// Without `line` the name anchors at its one declaration, and the anchor
/// (position, receipt, no warning) is the one the request sending that line
/// gets: uses of the name on other lines are not candidates.
#[test]
fn a_name_without_a_line_anchors_at_its_one_declaration() {
    let source = "fn main() {\n    run();\n}\n\nfn run() {}\n";
    let declared = source
        .lines()
        .zip(1u32..)
        .find_map(|(text, line)| text.starts_with("fn run").then_some(line))
        .expect("declaration line");
    let by_name = resolve_anchor(&named(""), "/w/a.rs", "file:///w/a.rs", Some(source));
    let by_line = resolve_anchor(
        &named(&format!(r#", "line": {declared}"#)),
        "/w/a.rs",
        "file:///w/a.rs",
        Some(source),
    );
    let by_name = by_name.expect("anchor by name");
    assert_eq!(by_name.line + 1, declared, "{by_name:?}");
    assert_eq!(by_name.warning, None);
    assert_eq!(Ok(by_name), by_line);
}

/// Several declarations of the name are several identities: the request is
/// refused with every candidate's line and kind, and each listed line
/// anchors when sent.
#[test]
fn a_name_declared_several_times_is_refused_with_each_line() {
    let source = "struct A;\nstruct B;\nimpl A {\n    fn run(&self) {}\n}\nimpl B {\n    fn run(&self) {}\n}\n";
    let lines = source
        .lines()
        .zip(1u32..)
        .filter_map(|(text, line)| text.contains("fn run").then_some(line))
        .collect::<Vec<_>>();
    assert!(
        lines.len() > 1,
        "the fixture declares the name more than once"
    );
    let refusal = resolve_anchor(&named(""), "/w/a.rs", "file:///w/a.rs", Some(source))
        .expect_err("several declarations never anchor")
        .to_string();
    for line in &lines {
        assert!(refusal.contains(&format!("line {line} (")), "{refusal}");
        let sent = named(&format!(r#", "line": {line}"#));
        let anchor = resolve_anchor(&sent, "/w/a.rs", "file:///w/a.rs", Some(source));
        assert_eq!(anchor.expect("listed line anchors").line + 1, *line);
    }
    assert!(
        refusal.contains(&format!("{} times", lines.len())),
        "{refusal}"
    );
    // Each candidate names the type that holds it, never a path or an id.
    for holder in ["A", "B"] {
        assert!(
            refusal.contains(&format!("(method in {holder})")),
            "{refusal}"
        );
    }
    assert!(!refusal.contains("/w/a.rs"), "{refusal}");
}

/// A file that only uses the name declares no anchor for it: the refusal
/// says so and names `line` and the search that finds it, never the use.
#[test]
fn a_name_the_file_does_not_declare_is_refused() {
    let source = "fn main() {\n    run();\n}\n";
    let refusal = resolve_anchor(&named(""), "/w/a.rs", "file:///w/a.rs", Some(source))
        .expect_err("a use is no declaration")
        .to_string();
    assert!(refusal.contains("`run` was not found in path"), "{refusal}");
    // The request names the file: the refusal does not echo it, least of
    // all as the absolute path it resolved to.
    assert!(!refusal.contains("/w/a.rs"), "{refusal}");
    assert!(
        refusal.contains("line")
            && refusal.contains("search the file")
            && !refusal.contains("localSearch"),
        "{refusal}"
    );
}

/// A name the file imports, not declares, anchors on its import binding:
/// the one place the file names what it uses.
#[test]
fn an_imported_name_anchors_on_its_import_binding() {
    let source = "import { helper, run } from './lib';\n\nexport function main() {\n  run();\n}\n";
    let query: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{"operation": "references", "path": "/w/a.ts", "symbolName": "run"}"#,
    ))
    .expect("query");
    let anchor = resolve_anchor(&query, "/w/a.ts", "file:///w/a.ts", Some(source))
        .expect("the import binding anchors");
    assert_eq!((anchor.line, anchor.character), (0, 17));
}

/// An `impl` block names its type and declares nothing: a type with impls
/// has one declaration.
#[test]
fn an_impl_block_is_no_second_declaration_of_its_type() {
    let source = "struct Runner;\n\nimpl Runner {\n    fn go(&self) {}\n}\n";
    let query: LspSearchQuery = serde_json::from_value(json_fixture(
        r#"{"operation": "references", "path": "/w/a.rs", "symbolName": "Runner"}"#,
    ))
    .expect("query");
    let anchor = resolve_anchor(&query, "/w/a.rs", "file:///w/a.rs", Some(source));
    assert_eq!(anchor.expect("one declaration").line, 0);
}

/// The request a rung reads carries the declaration's line, so every rung
/// answers the request that sends it; one with a line is left as sent.
#[test]
fn a_request_without_a_line_is_rewritten_to_the_declaration_line() {
    let directory = tempfile::tempdir().expect("directory");
    let file = directory.path().join("a.rs");
    std::fs::write(&file, "fn main() {\n    run();\n}\n\nfn run() {}\n").expect("write");
    let path = file.to_string_lossy();
    let rewritten = anchored_by_name(&named(""), &path)
        .expect("one declaration")
        .expect("rewritten");
    assert_eq!(lsp_search_query::anchor_line(&rewritten), Some(5));
    assert_eq!(
        lsp_search_query::to_row(&rewritten),
        lsp_search_query::to_row(&named(r#", "line": 5"#))
    );
    assert_eq!(anchored_by_name(&rewritten, &path), Ok(None));
    std::fs::write(&file, "fn main() {\n    run();\n}\n").expect("write");
    assert!(anchored_by_name(&named(""), &path).is_err());
}

/// Drift within `DEFAULT_RADIUS` stays concise; drift past `DEFAULT_RADIUS`
/// (where nearness search gave way to declaration fallback) states `lineDeviation`.
#[test]
fn moved_anchor_discloses_line_deviation_past_default_radius() {
    let filler = "// filler\n".repeat(DEFAULT_RADIUS + 4);
    let source = format!("fn only() {{}}\n{filler}");
    let within = u32::try_from(1 + DEFAULT_RADIUS).expect("within");
    let beyond = within + 1;
    let within_warning = resolve_anchor(
        &line_query("only", within),
        "/w/a.rs",
        "file:///w/a.rs",
        Some(&source),
    )
    .expect("within radius")
    .warning
    .expect("moved warning");
    assert!(
        !within_warning.contains("lineDeviation:"),
        "{within_warning}"
    );
    let beyond_warning = resolve_anchor(
        &line_query("only", beyond),
        "/w/a.rs",
        "file:///w/a.rs",
        Some(&source),
    )
    .expect("beyond radius")
    .warning
    .expect("moved warning");
    let expected = format!("(lineDeviation: {})", DEFAULT_RADIUS + 1);
    assert!(beyond_warning.contains(&expected), "{beyond_warning}");
}

/// Two classes and a namespace each declaring `area`, a static `unit`, and
/// overloads of `scale`: the outline paths the name path tests address.
const SHAPES: &str = "export class Circle {\n  radius = 1;\n  area(): number {\n    return this.radius;\n  }\n  static unit(): Circle {\n    return new Circle();\n  }\n}\n\nexport class Square {\n  side = 1;\n  area(): number {\n    return this.side;\n  }\n  scale(by: number): void;\n  scale(by: string): void;\n  scale(by: unknown): void {}\n}\n\nexport namespace Outer {\n  export class Inner {\n    area(): number {\n      return 0;\n    }\n  }\n}\n";

/// The 1-based lines of `SHAPES` that hold `needle`, in order.
fn shape_lines(needle: &str) -> Vec<u32> {
    SHAPES
        .lines()
        .zip(1u32..)
        .filter_map(|(text, line)| text.contains(needle).then_some(line))
        .collect()
}

/// An anchored request on `SHAPES` (`/w/shapes.ts`) naming `symbol`, with
/// the `fields` it adds.
fn shape_query(symbol: &str, fields: serde_json::Value) -> LspSearchQuery {
    let mut query =
        json!({"operation": "definition", "path": "/w/shapes.ts", "symbolName": symbol});
    for (key, value) in fields.as_object().into_iter().flatten() {
        query[key] = value.clone();
    }
    serde_json::from_value(query).expect("query")
}

fn shape_anchor(query: &LspSearchQuery) -> Result<Anchor, AnchorError> {
    resolve_anchor(query, "/w/shapes.ts", "file:///w/shapes.ts", Some(SHAPES))
}

/// `Class/method` anchors, without a line, at the member that class
/// declares, on its last name: the anchor a request sending that member's
/// name and line gets. Each class's `area` is its own.
#[test]
fn a_name_path_anchors_at_the_member_it_names() {
    let areas = shape_lines("area()");
    assert_eq!(areas.len(), 3, "the fixture declares area three times");
    for (path, line) in [
        ("Circle/area", areas[0]),
        ("Square/area", areas[1]),
        ("Outer/Inner/area", areas[2]),
        ("Inner/area", areas[2]),
    ] {
        let by_path = shape_anchor(&shape_query(path, json!({}))).expect(path);
        let by_line = shape_anchor(&shape_query("area", json!({ "line": line })));
        assert_eq!(by_path.line + 1, line, "{path}");
        assert_eq!(Ok(by_path), by_line, "{path}");
    }
}

/// A leading `/` names the path from the file's top level: a class nested
/// in a namespace is not there.
#[test]
fn a_rooted_name_path_matches_only_from_the_top_level() {
    let inner = shape_lines("area()")[2];
    assert_eq!(
        shape_anchor(&shape_query("/Outer/Inner/area", json!({})))
            .expect("rooted path")
            .line
            + 1,
        inner
    );
    let refusal = shape_anchor(&shape_query("/Inner/area", json!({})))
        .expect_err("Inner is not top level")
        .to_string();
    assert!(refusal.contains("Outer/Inner/area"), "{refusal}");
}

/// A path several declarations end with (overloads) is refused naming each
/// candidate by its line and path; sending one's line anchors on it.
#[test]
fn an_ambiguous_name_path_names_each_candidate_and_its_line() {
    let scales = shape_lines("scale(");
    assert!(scales.len() > 1, "the fixture overloads scale");
    let error = shape_anchor(&shape_query("Square/scale", json!({})))
        .expect_err("several declarations never anchor");
    let AnchorError::AmbiguousDeclarations { lines, .. } = &error else {
        panic!("not an ambiguity: {error}");
    };
    assert_eq!(lines, &scales);
    let refusal = error.to_string();
    for line in &scales {
        assert!(refusal.contains(&format!("line {line} (")), "{refusal}");
        let sent = shape_query("Square/scale", json!({ "line": line }));
        assert_eq!(
            shape_anchor(&sent).expect("a listed line anchors").line + 1,
            *line
        );
    }
    assert!(refusal.contains("Square/scale"), "{refusal}");
}

/// A path no declaration ends with is refused naming where the file does
/// declare its last name; one with an empty name is malformed.
#[test]
fn a_name_path_the_outline_lacks_names_where_its_member_is() {
    let refusal = shape_anchor(&shape_query("Triangle/area", json!({})))
        .expect_err("no Triangle")
        .to_string();
    for path in ["Circle/area", "Square/area", "Outer/Inner/area"] {
        assert!(refusal.contains(path), "{refusal}");
    }
    let none = shape_anchor(&shape_query("Circle/perimeter", json!({})))
        .expect_err("no perimeter")
        .to_string();
    assert!(none.contains("declares no `perimeter`"), "{none}");
    assert_eq!(
        shape_anchor(&shape_query("Circle//area", json!({}))),
        Err(AnchorError::MalformedNamePath {
            name: "Circle//area".to_owned()
        })
    );
    // An operator's spelling holds `/` between no names: a plain name.
    for operator in ["operator/", "operator/=", "/", "a / b"] {
        assert_eq!(NamePath::of(operator), Ok(None), "{operator}");
    }
}

/// A Rust method's path goes through its impl block's type.
#[test]
fn a_rust_name_path_reaches_a_method_through_its_impl_type() {
    let source = "struct A;\nstruct B;\nimpl A {\n    fn run(&self) {}\n}\nimpl B {\n    fn run(&self) {}\n}\n";
    let query: LspSearchQuery = serde_json::from_value(json!({
        "operation": "callers", "path": "/w/a.rs", "symbolName": "B/run"
    }))
    .expect("query");
    let anchor = resolve_anchor(&query, "/w/a.rs", "file:///w/a.rs", Some(source)).expect("B/run");
    assert_eq!(anchor.line + 1, 7);
}

/// The request every rung reads names the member's last name at its
/// declaration line; an ambiguous path becomes a row with one related call
/// per candidate, each sending its line.
#[test]
fn a_name_path_request_is_rewritten_to_its_member_and_line() {
    let directory = tempfile::tempdir().expect("directory");
    let file = directory.path().join("shapes.ts");
    std::fs::write(&file, SHAPES).expect("write");
    let path = file.to_string_lossy();
    let query = |symbol: &str| -> LspSearchQuery {
        serde_json::from_value(
            json!({"operation": "definition", "path": path, "symbolName": symbol}),
        )
        .expect("query")
    };
    let square = shape_lines("area()")[1];
    let rewritten = anchored_by_name(&query("Square/area"), &path)
        .expect("one declaration")
        .expect("rewritten");
    assert_eq!(lsp_search_query::symbol_name(&rewritten), Some("area"));
    assert_eq!(lsp_search_query::anchor_line(&rewritten), Some(square));
    let error = anchored_by_name(&query("Square/scale"), &path).expect_err("overloads");
    let row = ambiguous_row(&query("Square/scale"), &error).expect("ambiguity row");
    assert_eq!(row["errorCode"], json!("invalidInput"), "{row}");
    let leads = row["related"]
        .as_array()
        .expect("related calls")
        .iter()
        .map(|lead| lead["input"]["queries"][0]["line"].as_u64().expect("line"))
        .collect::<Vec<_>>();
    let scales = shape_lines("scale(")
        .into_iter()
        .map(u64::from)
        .collect::<Vec<_>>();
    assert_eq!(leads, scales, "{row}");
}

/// The anchor receipt names a column as every tool does (`column`, one-based
/// UTF-16, with a role prefix beside `foundAtLine`): no field of it or of its
/// alternatives is named in LSP characters.
#[test]
fn the_anchor_receipt_names_its_columns_as_every_tool_does() {
    let source = "fn f(target: T) -> L {\n    L { config: target.config.clone() }\n}\n";
    let mut checked = 0;
    for (name, line) in [("config", 2), ("target", 2), ("config", 1)] {
        let query: LspSearchQuery = serde_json::from_value(json!({
            "operation": "definition",
            "path": "/w/a.rs",
            "symbolName": name,
            "line": line
        }))
        .expect("query");
        let Ok(anchor) = resolve_anchor(&query, "/w/a.rs", "file:///w/a.rs", Some(source)) else {
            continue;
        };
        let Some(symbol) = anchor.resolved_symbol else {
            continue;
        };
        let text = symbol.to_string();
        assert!(!text.contains("Character"), "{name}@{line}: {symbol}");
        assert!(
            symbol["foundAtColumn"]
                .as_u64()
                .is_some_and(|column| column >= 1),
            "{name}@{line}: {symbol}"
        );
        for alternative in symbol["alternatives"].as_array().into_iter().flatten() {
            assert!(
                alternative["foundAtColumn"]
                    .as_u64()
                    .is_some_and(|column| column >= 1),
                "{symbol}"
            );
        }
        checked += 1;
    }
    assert!(checked >= 2, "{checked} receipts checked");
}
