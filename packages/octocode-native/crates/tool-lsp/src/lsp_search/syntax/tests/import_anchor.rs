//! A line that imports or re-exports a name anchors the name's declaration:
//! the syntax rung's hierarchy operations resolve it there, or say that the
//! line is an import and which call asks from the declaration.
use super::*;

/// A workspace of `files` (relative path, text) whose `.rs`, `.ts` and `.py`
/// servers do not exist; `anchor` is the file the first query names.
fn project(
    files: &[(&str, &str)],
) -> (
    (
        octocode_runtime_base::test_support::Fixture,
        octocode_runtime_base::test_support::Fixture,
    ),
    std::path::PathBuf,
    super::super::super::LspExecutionConfig,
) {
    let (dirs, first, execution) = fixture(files[0].0, files[0].1, ".rs");
    let root = first.parent().expect("root").to_path_buf();
    let mut servers = serde_json::Map::new();
    for extension in [".rs", ".ts", ".py"] {
        servers.insert(
            extension.to_owned(),
            json!({"command": dirs.1.0.join("missing-server").to_string_lossy(), "args": [],
                   "languageId": "plaintext"}),
        );
    }
    std::fs::write(
        dirs.1.0.join("lsp-servers.json"),
        json!({"languageServers": servers}).to_string(),
    )
    .expect("config");
    for (name, text) in &files[1..] {
        std::fs::write(root.join(name), text).expect("source");
    }
    octocode_engine::stamp::settle_written_so_far();
    (dirs, root, execution)
}

async fn answer(
    root: &std::path::Path,
    execution: &super::super::super::LspExecutionConfig,
    operation: &str,
    file: &str,
    name: &str,
    line: u32,
) -> Value {
    let query = json!({"operation": operation, "path": root.join(file).to_string_lossy(),
        "symbolName": name, "line": line});
    walk(root, execution, query, None).await.remove(0)
}

fn names(row: &Value) -> String {
    row.to_string()
}

const DECL_RS: &str = "pub fn target() { helper(); }\nfn helper() {}\n";
const REEXPORT_RS: &str = "pub use crate::decl::target;\n";
const CALLER_RS: &str = "fn caller_of_target() { target(); }\n";

/// The same operations from a Rust `pub use` line and from the declaration
/// answer alike.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn rust_import_lines_answer_callers_and_callees_from_the_declaration() {
    let (_dirs, root, execution) = project(&[
        ("reexport.rs", REEXPORT_RS),
        ("Cargo.toml", "[package]\nname = \"demo\"\n"),
        ("decl.rs", DECL_RS),
        ("caller.rs", CALLER_RS),
    ]);
    let from_declaration = answer(&root, &execution, "callers", "decl.rs", "target", 1).await;
    assert!(
        names(&from_declaration).contains("caller_of_target"),
        "{from_declaration}"
    );
    let from_import = answer(&root, &execution, "callers", "reexport.rs", "target", 1).await;
    assert_syntax(&from_import);
    assert_ne!(from_import["status"], "empty", "{from_import}");
    assert!(
        names(&from_import).contains("caller_of_target"),
        "{from_import}"
    );
    assert!(
        from_import["warnings"].to_string().contains("import"),
        "the line is named an import: {from_import}"
    );
    let callees = answer(&root, &execution, "callees", "reexport.rs", "target", 1).await;
    assert!(names(&callees).contains("helper"), "{callees}");
}

/// TypeScript `import` and `export … from` lines, and a Python `from … import`
/// line, resolve like the Rust one.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn typescript_and_python_import_lines_answer_from_the_declaration() {
    let (_dirs, root, execution) = project(&[
        (
            "decl.ts",
            "export function target() { helper(); }\nfunction helper() {}\nexport class Base {}\n",
        ),
        (
            "use.ts",
            "import { target, Base } from './decl';\nexport function user() { target(); }\nclass Child extends Base {}\n",
        ),
        ("barrel.ts", "export { target, Base } from './decl';\n"),
        (
            "decl.py",
            "def target():\n    helper()\n\ndef helper():\n    pass\n",
        ),
        (
            "use.py",
            "from decl import target\n\ndef user():\n    target()\n",
        ),
    ]);
    for (file, line) in [("use.ts", 1), ("barrel.ts", 1)] {
        let row = answer(&root, &execution, "callers", file, "target", line).await;
        assert_ne!(row["status"], "empty", "{file}: {row}");
        assert!(names(&row).contains("user"), "{file}: {row}");
        let row = answer(&root, &execution, "callees", file, "target", line).await;
        assert!(names(&row).contains("helper"), "{file}: {row}");
        let row = answer(&root, &execution, "subtypes", file, "Base", line).await;
        assert!(names(&row).contains("Child"), "{file}: {row}");
    }
    let row = answer(&root, &execution, "supertypes", "use.ts", "Child", 3).await;
    assert!(names(&row).contains("Base"), "{row}");
    let row = answer(&root, &execution, "callers", "use.py", "target", 1).await;
    assert_ne!(row["status"], "empty", "{row}");
    assert!(names(&row).contains("user"), "{row}");
    let row = answer(&root, &execution, "callees", "use.py", "target", 1).await;
    assert!(names(&row).contains("helper"), "{row}");
}

/// Definition and implementation from an import line already name the
/// declaration.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn definition_and_implementation_from_an_import_line_find_the_declaration() {
    let (_dirs, root, execution) = project(&[
        (
            "use.ts",
            "import { Base } from './decl';\nclass Child extends Base {}\n",
        ),
        ("decl.ts", "export class Base {}\n"),
    ]);
    let row = answer(&root, &execution, "definition", "use.ts", "Base", 1).await;
    assert!(names(&row).contains("decl.ts"), "{row}");
    let row = answer(&root, &execution, "implementation", "use.ts", "Base", 1).await;
    assert!(names(&row).contains("Child"), "{row}");
}

/// A name no file of the scope declares, or several do: the empty answer
/// says the line is an import and gives the call on each declaration, never
/// "no callers".
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn an_import_that_resolves_to_no_single_declaration_says_so() {
    let (_dirs, root, execution) = project(&[
        (
            "external.ts",
            "import { fetchIt } from 'elsewhere';\nexport function use() { fetchIt(); }\n",
        ),
        ("a.ts", "export function twice() {}\n"),
        ("b.ts", "export function twice() {}\n"),
        (
            "both.ts",
            "import { twice } from './a';\nexport function user() { twice(); }\n",
        ),
    ]);
    let missing = answer(&root, &execution, "callers", "external.ts", "fetchIt", 1).await;
    assert_eq!(missing["status"], "empty", "{missing}");
    let said = missing["reason"].as_str().unwrap_or_default();
    assert!(said.contains("import"), "{missing}");
    assert!(!said.contains("no results"), "{missing}");
    let many = answer(&root, &execution, "callers", "both.ts", "twice", 1).await;
    assert_eq!(many["status"], "empty", "{many}");
    assert!(
        many["reason"]
            .as_str()
            .unwrap_or_default()
            .contains("import"),
        "{many}"
    );
    let related = many["related"].to_string();
    assert!(
        related.contains("a.ts") && related.contains("b.ts"),
        "{many}"
    );
    assert!(related.contains("callers"), "{many}");
}
