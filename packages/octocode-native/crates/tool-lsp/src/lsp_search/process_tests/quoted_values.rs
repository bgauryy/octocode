//! A server's hover and diagnostics quote values of files they do not name:
//! what a read of a linked file hides is hidden, what it shows stays, and a
//! value no judged file shows is hidden, with the reason, where it can be a
//! credential's. All secrets are fake.

use super::*;
use serde_json::{Value, json};

/// A secret only the name beside it in `cfg.ts` makes one.
const SECRET: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYZr0ub4dorX";
const FILES: [(&str, &str); 2] = [
    (
        "cfg.ts",
        "export const cfg = { mode: \"whole\", aws_secret_access_key: \"wJalrXUtnFEMI/K7MDENG/bPxRfiCYZr0ub4dorX\" } as const;\n",
    ),
    (
        "use.ts",
        "import { cfg } from \"./cfg\";\nexport const pw = cfg;\n",
    ),
];
const HOVER: &str = "```typescript\nconst pw: { mode: \"whole\"; key: \"wJalrXUtnFEMI/K7MDENG/bPxRfiCYZr0ub4dorX\" }\n```\nThe service's key.";

/// What a fake server answers: the hover text and its kind, and the
/// definition, type definition and diagnostic items as JS expressions.
#[derive(Clone, Copy)]
struct Server<'a> {
    hover: (&'a str, &'a str),
    definition: &'a str,
    types: &'a str,
    diagnostics: &'a str,
}

const SILENT: Server = Server {
    hover: ("markdown", HOVER),
    definition: "[]",
    types: "[]",
    diagnostics: "[]",
};

/// The row of `query` (its `path` a name of `files`) from `server`.
fn row(files: &[(&str, &str)], server: Server, mut query: Value) -> Value {
    let Server {
        hover: (kind, hover),
        definition,
        types,
        diagnostics,
    } = server;
    let hover = json!({"kind": kind, "value": hover});
    let answers = format!(
        r#"
  const fail = code => {{ send({{ jsonrpc: '2.0', id: msg.id, error: {{ code, message: 'broken' }} }}); return null; }};
  const failed = () => fail(-32603), refused = () => fail(-32602), notOffered = () => fail(-32601);
  const outside = [{{ uri: 'file:///usr/lib/other.ts', range: at(0, 0, 1) }}];
  const cfg = [{{ uri: file('cfg.ts'), range: at(0, 13, 3) }}];
  switch (msg.method) {{
    case 'initialize': return {{ capabilities: {{ textDocumentSync: 1, hoverProvider: true, definitionProvider: true, typeDefinitionProvider: true, diagnosticProvider: {{ interFileDependencies: false, workspaceDiagnostics: false }} }} }};
    case 'textDocument/hover': return {{ contents: {hover} }};
    case 'textDocument/diagnostic': return {{ kind: 'full', items: {diagnostics} }};
    case 'textDocument/definition': return {definition};
    case 'textDocument/typeDefinition': return {types};
    default: return null;
  }}"#
    );
    let (_dir, root, _opened, execution) =
        repository_fixture(files, &answers, (&[".ts", ".rs"], "plaintext"));
    query["path"] = json!(root.join(query["path"].as_str().expect("a file")));
    run_once(&root, &execution, query)
}

/// The hover of `pw` in `use.ts`.
fn hover(server: Server) -> Value {
    row(
        &FILES,
        server,
        json!({"operation": "hover", "path": "use.ts", "symbolName": "pw", "line": 2}),
    )
}

fn hover_text(row: &Value) -> &str {
    let text = row["hover"]["contents"]["value"].as_str();
    assert!(text.is_some(), "a hover: {row}");
    text.unwrap_or_default()
}

/// The warnings of `row` about its quoted values, and whether they ask for
/// another try.
fn said(row: &Value) -> Vec<bool> {
    row["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|warning| warning.contains("quoted values") || warning.contains("Quoted values"))
        .map(|warning| warning.contains("Ask again"))
        .collect()
}

#[test]
fn a_hover_is_judged_with_the_files_that_declare_its_symbol() {
    if !require_node() {
        return;
    }
    // Definition and type definition answers; whether `whole` stays; what
    // the row says.
    let cases: [(&str, &str, bool, &[bool]); 5] = [
        ("cfg", "[]", true, &[]),
        ("[]", "cfg", true, &[]),
        ("[]", "[]", false, &[false]),
        ("outside", "[]", false, &[false]),
        ("failed()", "failed()", false, &[true]),
    ];
    for (definition, types, shows_harmless, says) in cases {
        let row = hover(Server {
            definition,
            types,
            ..SILENT
        });
        let shown = hover_text(&row);
        assert!(!row.to_string().contains(SECRET), "{definition}: {row}");
        assert_eq!(row["redacted"], true, "{definition} {types}: {row}");
        assert_eq!(
            shown.contains("\"whole\""),
            shows_harmless,
            "{definition} {types}: {shown}"
        );
        assert!(
            shown.contains("key: \"[REDACTED") && shown.ends_with("The service's key."),
            "{definition} {types}: {shown}"
        );
        assert_eq!(said(&row), says, "{definition} {types}: {row}");
    }
}

/// A hover whose linked file could not be looked up says so even where it
/// quotes nothing to hide, and asks for another try only when one can help. A
/// server without the lookup links no file, so nothing was missed.
#[test]
fn a_hover_says_when_its_linked_file_could_not_be_looked_up() {
    if !require_node() {
        return;
    }
    let cases: [(&str, &[bool]); 4] = [
        ("[]", &[]),
        ("notOffered()", &[]),
        ("refused()", &[false]),
        ("failed()", &[true]),
    ];
    for (definition, says) in cases {
        let row = hover(Server {
            hover: ("markdown", "```typescript\nconst pw: string\n```"),
            definition,
            ..SILENT
        });
        assert!(hover_text(&row).contains("const pw: string"), "{row}");
        assert_eq!(said(&row), says, "{definition}: {row}");
    }
}

/// The declaration loses the names its values had: any value there no judged
/// file shows is hidden. Documentation keeps its labels, in a code block of
/// its own too: only a value a credential's name can label is hidden there.
/// A hover that marks no declaration is judged as one.
#[test]
fn a_hovers_documentation_keeps_the_strings_no_credential_name_is_beside() {
    if !require_node() {
        return;
    }
    let declared = "```typescript\nfunction join(by: \"dash\"): string\n```";
    let example = "Joins the parts:\n```typescript\njoin(\"hello\") === \"other world\"\n```";
    let labelled = format!(
        "Signs in:\n```typescript\nconnect({{ aws_secret_access_key: \"{SECRET}\" }})\n```"
    );
    let trailing =
        "### function `join`\n\n---\nJoins \"hello\"\n\n---\n```cpp\njoin(\"dash\")\n```";
    // The hover, its kind, the strings that stay and those that go.
    let cases: [(String, &str, &[&str], &[&str]); 5] = [
        (
            format!("{declared}\n\n---\n\n{example}"),
            "markdown",
            &["\"hello\"", "\"other world\""],
            &["\"dash\""],
        ),
        (
            format!("{declared}\n\n---\n\n{labelled}"),
            "markdown",
            &["aws_secret_access_key: \"[REDACTED"],
            &["\"dash\"", SECRET],
        ),
        (
            trailing.to_owned(),
            "markdown",
            &["\"hello\""],
            &["\"dash\""],
        ),
        (
            "join(by: \"dash\"): string\nJoins \"hello\"".to_owned(),
            "plaintext",
            &["Joins"],
            &["\"dash\"", "\"hello\""],
        ),
        (
            "join(by: \"dash\"): string\nJoins \"hello\"".to_owned(),
            "markdown",
            &["Joins"],
            &["\"dash\"", "\"hello\""],
        ),
    ];
    for (text, kind, stays, goes) in &cases {
        let row = hover(Server {
            hover: (kind, text),
            ..SILENT
        });
        let shown = hover_text(&row);
        for value in *stays {
            assert!(shown.contains(value), "{value} stays: {shown}");
        }
        for value in *goes {
            assert!(
                !row.to_string().contains(&value.replace('"', "\\\"")),
                "{value}: {row}"
            );
        }
        assert_eq!(row["redacted"], true, "{row}");
    }
}

/// A Rust `'` opens a lifetime or a character, never a string.
#[test]
fn a_rust_hover_keeps_its_lifetimes_and_characters() {
    if !require_node() {
        return;
    }
    let text =
        "```rust\nfn cut<'a>(name: &'static str, at: Is<'x'>, text: &'a str) -> &'a str\n```";
    let row = row(
        &[("cut.rs", "fn cut() {}\n")],
        Server {
            hover: ("markdown", text),
            ..SILENT
        },
        json!({"operation": "hover", "path": "cut.rs", "symbolName": "cut", "line": 1}),
    );
    assert_eq!(hover_text(&row), text, "{row}");
    assert!(row.get("redacted").is_none(), "{row}");
}

/// `use.ts` of [`TYPE_ERRORS`].
const TYPED: &str = "import { cfg, connect } from \"./cfg\";
export const mine: typeof cfg.aws_secret_access_key = \"wrong\";
export const mode: typeof cfg.mode = \"loud\";
const typed = \"guess\" as const;
connect({ password: typed });
export const pair = connect(typed);
";

/// The type errors of [`TYPED`], as TypeScript words them: line, code,
/// message (`KEY` for the secret), and the message with what is hidden as
/// `HIDDEN`.
const TYPE_ERRORS: [(u32, u32, &str, &str); 4] = [
    (
        2,
        2322,
        "Type '\"wrong\"' is not assignable to type '\"KEY\"'.",
        "Type '\"HIDDEN\"' is not assignable to type '\"HIDDEN\"'.",
    ),
    (
        3,
        2820,
        "Type '\"loud\"' is not assignable to type '\"whole\" | \"partial\"'. Did you mean '\"whole\"'?",
        "Type '\"loud\"' is not assignable to type '\"whole\" | \"partial\"'. Did you mean '\"whole\"'?",
    ),
    (
        5,
        2322,
        "Type '\"guess\"' is not assignable to type '\"KEY\" | \"KEY2\"'.",
        "Type '\"guess\"' is not assignable to type '\"HIDDEN\" | \"HIDDEN\"'.",
    ),
    (
        6,
        2345,
        "Argument of type '{ mode: \"partial\"; }' is not assignable.\n  Types of property 'secret_key' are incompatible.\n    Type '\"guess\"' is not assignable to type '\"KEY\"'.",
        "Argument of type '{ mode: \"HIDDEN\"; }' is not assignable.\n  Types of property 'secret_key' are incompatible.\n    Type '\"guess\"' is not assignable to type '\"HIDDEN\"'.",
    ),
];

fn type_errors() -> String {
    json!(
        TYPE_ERRORS
            .map(|(line, code, message, _)| json!({
                "range": {"start": {"line": line - 1, "character": 0}, "end": {"line": line - 1, "character": 5}},
                "severity": 1,
                "code": code,
                "source": "typescript",
                "message": message.replace("KEY", SECRET),
            }))
    )
    .to_string()
}

/// `text` with each redaction placeholder as `HIDDEN`.
fn hidden_as_word(text: &str) -> String {
    let mut words = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("[REDACTED") {
        words.push_str(before);
        words.push_str("HIDDEN");
        rest = after.split_once(']').expect("a closed placeholder").1;
    }
    words + rest
}

/// A type error quotes the declared literal of another file. Beside a
/// credential's name (on the reported line, or in the message) a value no
/// judged file shows is hidden; the rest of the message, what the file
/// itself writes, the code and the place stay.
#[test]
fn a_type_error_hides_the_credential_it_compares_and_keeps_the_rest() {
    if !require_node() {
        return;
    }
    let row = row(
        &[FILES[0], ("use.ts", TYPED)],
        Server {
            diagnostics: &type_errors(),
            ..SILENT
        },
        json!({"operation": "diagnostic", "path": "use.ts"}),
    );
    let listed = row["matches"]
        .as_array()
        .unwrap_or_else(|| panic!("diagnostics: {row}"));
    assert_eq!(listed.len(), TYPE_ERRORS.len(), "{row}");
    for (item, (line, code, _, shown)) in listed.iter().zip(TYPE_ERRORS) {
        assert_eq!(item["line"], line, "{item}");
        assert_eq!(item["code"], code, "{item}");
        assert_eq!(item["severity"], "error", "{item}");
        let message = item["message"].as_str().expect("a message");
        assert_eq!(hidden_as_word(message), shown, "line {line}");
    }
    assert!(!row.to_string().contains(SECRET), "{row}");
    assert_eq!(row["redacted"], true, "{row}");
    assert_eq!(said(&row), [false], "{row}");
}

/// The warning of an empty answer quotes the error on its line: the same
/// values are hidden there.
#[test]
fn an_empty_answers_warning_hides_the_credential_its_error_compares() {
    if !require_node() {
        return;
    }
    let row = row(
        &[FILES[0], ("use.ts", TYPED)],
        Server {
            diagnostics: &type_errors(),
            ..SILENT
        },
        json!({"operation": "typeDefinition", "path": "use.ts", "symbolName": "mine", "line": 2}),
    );
    assert_eq!(row["status"], "empty", "{row}");
    let warnings = row["warnings"].to_string();
    assert!(
        warnings.contains("reports an error on line 2") && warnings.contains("[REDACTED"),
        "{row}"
    );
    assert!(!row.to_string().contains(SECRET), "{row}");
    assert_eq!(row["redacted"], true, "{row}");
}
