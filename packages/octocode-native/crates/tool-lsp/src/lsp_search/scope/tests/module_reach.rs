//! TS/JS module reach: a top-level declaration an ES module does not export
//! is named by no other file, so no importer scan runs and no other file is
//! a missed site.
use super::*;

/// The scope of `root` with its anchor at zero-based `(line, character)` of
/// `anchor`.
fn anchored(root: &Path, anchor: &Path, line: u32, character: u32) -> Scope {
    let scope = Scope::new(root.to_string_lossy().into_owned(), vec!["*.ts".into()]);
    scope.anchor_site(&anchor.to_string_lossy(), line, character);
    scope
}

const PRIVATE: &str = "import { octocode } from './lib';\n\nasync function tool(name: string) {\n  return octocode(name);\n}\n\nexport async function run() {\n  await tool('structureSearch');\n}\n";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_declaration_its_module_does_not_export_reaches_only_its_file() {
    let (_dir, root) = fixture();
    let anchor = root.join("src/preflight.ts");
    write(&anchor, PRIVATE);
    // Another module spells the name in code: its own `tool`.
    write(
        &root.join("src/other.ts"),
        "import { tool } from './tools';
export const y = tool('a');
",
    );
    let scope = anchored(&root, &anchor, 2, 15);
    assert!(
        scope.confined("tool"),
        "a module-private function is confined"
    );
    let cancel = octocode_runtime_base::execution::cancel::NeverCancel;
    scope
        .text_files("tool", &workspace_policy(&root), &cancel)
        .await
        .expect("scan")
        .expect("files");
    scope.answer([anchor.to_string_lossy().into_owned()]);
    scope
        .check_code_uses("tool", &cancel)
        .await
        .expect("checked");
    assert_eq!(scope.text_only_files("tool"), Some(Vec::new()));
    let out = scope.out_of_reach("tool").expect("out of reach");
    assert_eq!(out.files, 1, "{out:?}");
    assert!(out.bound.contains("src/preflight.ts"), "{out:?}");
}

#[test]
fn an_exported_or_leaked_declaration_keeps_every_file() {
    let (_dir, root) = fixture();
    let declared = "async function tool(name: string) {\n  return name;\n}\n";
    for (file, tail) in [
        // Exported by a clause, as the default, or by CommonJS.
        ("a.ts", "export { tool };\n"),
        ("b.ts", "export default tool;\n"),
        ("c.ts", "export { tool as run };\n"),
        (
            "d.js",
            "import x from './x.js';\nmodule.exports = { tool };\n",
        ),
        // A shorthand property is the same symbol: an exported object
        // carries it to whoever reads that member.
        ("e.ts", "export const api = { tool };\n"),
        // A script (no import or export) declares a global.
        ("f.ts", "tool('x');\n"),
        // A declaration file's module declarations are exported implicitly.
        ("g.d.ts", "export declare const other: number;\n"),
    ] {
        let anchor = root.join(file);
        write(&anchor, &format!("{declared}{tail}"));
        let scope = anchored(&root, &anchor, 0, 15);
        assert!(!scope.confined("tool"), "{file} keeps every file in reach");
    }
    // A use of an imported name is no declaration this module owns.
    let anchor = root.join("h.ts");
    write(
        &anchor,
        "import { tool } from './lib';\n\nexport const x = () => tool('a');\n",
    );
    let scope = anchored(&root, &anchor, 2, 23);
    assert!(!scope.confined("tool"), "an imported name keeps every file");
}
