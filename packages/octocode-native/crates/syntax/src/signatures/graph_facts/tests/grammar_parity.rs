//! Regression tests for `T6`, `T7`, and `T10` grammar parity, OXC fixes,
//! cancellation, and Go/C/Java outline body-skipping.

use super::*;
use crate::signatures::{
    GRAPH_FACTS_SCHEMA_VERSION, extract_declarations_document, extract_graph_facts as public_facts,
};

#[test]
fn syntax_adapters_publish_the_current_fact_schema() {
    for (file, source) in [
        ("m.ts", "export function f() {}"),
        ("m.py", "def f(): pass"),
    ] {
        let facts = public_facts(source, file).expect("graph facts");
        assert_eq!(facts.schema_version, GRAPH_FACTS_SCHEMA_VERSION, "{file}");
    }
}

#[test]
fn extensionless_files_do_not_route_to_oxc_as_typescript() {
    let makefile = "all:\n\techo hello\n";
    assert!(
        public_facts(makefile, "Makefile").is_none(),
        "Makefile must not route to OXC as TypeScript"
    );
    assert!(
        extract_declarations_document(makefile, "Dockerfile").is_none(),
        "Dockerfile must not route to OXC as TypeScript"
    );
}

#[test]
fn broken_typescript_populates_oxc_error_lines_and_diagnostic_line() {
    // Recoverable syntax error in TS handled by OXC (missing semicolon / bad token)
    // or fallback to tree-sitter: either path must populate `error_lines`.
    let broken = "export function good() { return 1; }\nexport const bad = ;\n";
    let doc = public_facts(broken, "broken.ts").expect("facts for broken ts");
    assert!(
        !doc.error_lines.is_empty(),
        "broken TS must populate error_lines: {:?}",
        doc.diagnostics
    );
    let outline = extract_declarations_document(broken, "broken.ts").expect("outline");
    assert!(
        !outline.error_lines.is_empty(),
        "broken TS outline must populate error_lines: {:?}",
        outline.diagnostics
    );
}

#[test]
fn typescript_import_equals_namespace_alias_emits_no_bare_import_and_tracks_arity_and_param_props()
{
    let src = r#"
namespace A { export namespace B { export const C = 1; } }
import Alias = A.B.C;
import Ext = require("./external");
export interface Greeter {
    greet(name: string, excited?: boolean): string;
}
export class User {
    constructor(public readonly id: number, private name: string, plain: boolean) {}
}
"#;
    let doc = public_facts(src, "Sample.TS").expect("TS facts (uppercase .TS)");
    assert_eq!(
        doc.imports.len(),
        1,
        "only ExternalModuleReference should emit GraphFactImport: {:?}",
        doc.imports
    );
    assert_eq!(doc.imports[0].specifier, "./external");
    assert_eq!(doc.imports[0].local_name.as_deref(), Some("Ext"));

    let greet = doc
        .declarations
        .iter()
        .find(|d| d.name == "greet")
        .expect("TSMethodSignature greet");
    assert_eq!(
        greet.arity,
        Some(octocode_engine::graph::GraphArity {
            required: 1,
            optional: 1,
            variadic: false,
            ..Default::default()
        }),
        "TSMethodSignature must carry arity on uppercase .TS"
    );

    let prop_names: Vec<&str> = doc
        .declarations
        .iter()
        .filter(|d| d.kind == "property")
        .map(|d| d.name.as_str())
        .collect();
    assert!(
        prop_names.contains(&"id") && prop_names.contains(&"name"),
        "constructor parameter properties must be declared: {prop_names:?}"
    );
    assert!(
        !prop_names.contains(&"plain"),
        "ordinary constructor param must not become a property: {prop_names:?}"
    );
}

#[test]
fn python_dunder_all_syncs_facts_exports_and_pep695_type_alias_is_declared() {
    let src = r#"
__all__ = ["public_fn", "_exported_private"]

type Point[T] = tuple[T, T]

def public_fn():
    pass

def unlisted_fn():
    pass

def _exported_private():
    pass
"#;
    let doc = public_facts(src, "mod.py").expect("py facts");
    let export_names: Vec<&str> = doc.exports.iter().map(|e| e.name.as_str()).collect();
    assert!(export_names.contains(&"public_fn"), "{export_names:?}");
    assert!(
        export_names.contains(&"_exported_private"),
        "{export_names:?}"
    );
    assert!(
        !export_names.contains(&"unlisted_fn"),
        "unlisted_fn must be removed from facts.exports: {export_names:?}"
    );

    let point = doc
        .declarations
        .iter()
        .find(|d| d.name == "Point")
        .expect("PEP 695 type alias Point");
    assert_eq!(point.kind, "type");
}

#[cfg(feature = "tree-sitter-asm")]
#[test]
fn assembly_globl_exports_local_labels_jal_and_ignores_register_calls() {
    let src = r#"
.globl start
start:
    call rax
    call helper
    jal ra, target_fn
.loop:
    jmp .loop
    ret
"#;
    let doc = public_facts(src, "boot.s").expect("asm facts");
    assert!(
        doc.exports.iter().any(|e| e.name == "start"),
        ".globl start must appear in facts.exports: {:?}",
        doc.exports
    );
    assert!(
        doc.declarations.iter().any(|d| d.name == ".loop"),
        "local label .loop must be declared: {:?}",
        doc.declarations
    );
    let callees: Vec<&str> = doc.calls.iter().map(|c| c.callee.as_str()).collect();
    assert!(
        !callees.contains(&"rax"),
        "call rax is indirect register, not symbol: {callees:?}"
    );
    assert!(callees.contains(&"helper"), "{callees:?}");
    assert!(
        callees.contains(&"target_fn"),
        "2-operand jal must emit target_fn: {callees:?}"
    );
    assert!(callees.contains(&".loop"), "{callees:?}");
}

#[cfg(feature = "tree-sitter-cpp")]
#[test]
fn cpp_template_prototypes_aliases_concepts_and_cppm_disclosure() {
    let src = r#"
template <typename T>
T add(T a, T b);

template <typename T>
constexpr T kZero = T(0);

extern "C" void c_entry(int n);

using MyInt = int;

template <typename T>
concept Addable = requires(T a, T b) { a + b; };
"#;
    let doc = public_facts(src, "api.hpp").expect("cpp facts");
    let add = doc
        .declarations
        .iter()
        .find(|d| d.name == "add")
        .expect("template prototype add");
    assert_eq!(add.kind, "function");
    assert_eq!(add.returns.as_deref(), Some("T"));
    assert!(doc.declarations.iter().any(|d| d.name == "kZero"));
    assert!(doc.declarations.iter().any(|d| d.name == "c_entry"));
    let alias = doc
        .declarations
        .iter()
        .find(|d| d.name == "MyInt")
        .expect("using alias MyInt");
    assert_eq!(alias.kind, "type");
    let concept = doc
        .declarations
        .iter()
        .find(|d| d.name == "Addable")
        .expect("concept Addable");
    assert_eq!(concept.kind, "interface");

    // `.cppm` C++20 module file discloses recovery cleanly without panicking.
    let cppm = "export module demo;\nexport int answer() { return 42; }\n";
    let cppm_doc = public_facts(cppm, "demo.cppm").expect("cppm facts");
    assert!(
        cppm_doc.diagnostics.iter().any(|d| {
            d.code == octocode_engine::graph::GraphFactCode::RecoveredParse
                && d.message.contains("C++20 module")
        }),
        "cppm recovery should disclose C++20 module limitation: {:?}",
        cppm_doc.diagnostics
    );
}

#[cfg(feature = "tree-sitter-c-sharp")]
#[test]
fn csharp_foreach_binds_without_poisoning_method_and_record_struct_implements() {
    let src = r#"
public interface IFoo {}
public record struct MyRec(int X) : IFoo;
public class Worker {
    public void Run(int[] items, int outer) {
        foreach (var item in items) {
            Use(item);
        }
        Use(outer);
    }
    void Use(int x) {}
}
"#;
    let doc = public_facts(src, "Worker.cs").expect("cs facts");
    let rec = doc
        .declarations
        .iter()
        .find(|d| d.name == "MyRec")
        .expect("record struct MyRec");
    assert_eq!(rec.kind, "struct");
    assert!(
        doc.edges
            .iter()
            .any(|e| e.from == rec.id && e.to == "IFoo" && e.relation == "implements"),
        "record struct : IFoo must emit implements: {:?}",
        doc.edges
    );

    // Both `item` (inside `foreach`) and `outer` (outside `foreach`) must bind
    // cleanly without poisoning the enclosing method to `notAssessed`!
    let sites_json = serde_json::to_value(&doc.argument_sites).expect("argument sites json");
    let obs_for = |name: &str| -> Vec<&Value> {
        sites_json
            .as_array()
            .expect("sites array")
            .iter()
            .flat_map(|site| site["groups"].as_array().into_iter().flatten())
            .flat_map(|group| {
                group["observation"]["slots"]
                    .as_array()
                    .into_iter()
                    .flatten()
            })
            .map(|slot| &slot["observation"])
            .filter(|obs| obs["target_name"] == name)
            .collect()
    };
    let item_obs = obs_for("item");
    let outer_obs = obs_for("outer");
    assert!(!item_obs.is_empty(), "expected slot for item: {sites_json}");
    assert!(
        !outer_obs.is_empty(),
        "expected slot for outer: {sites_json}"
    );
    assert!(
        item_obs
            .iter()
            .chain(outer_obs.iter())
            .all(|obs| obs["binding"]["kind"] == "unrepresented"),
        "foreach_statement must bind `item` and preserve `outer` in enclosing method: item={item_obs:?} outer={outer_obs:?}"
    );
}

#[test]
fn rust_json_macro_shaper_handles_char_raw_string_and_struct_blocks() {
    let src = r##"
fn build() {
    let _ = serde_json::json!({
        "quote": '"',
        "raw": r#"{"not_a_key": 1}"#,
        "nested": Foo { a: helper_struct() },
        "block": { let x = helper_block(); x },
    });
}
"##;
    let doc = public_facts(src, "json_case.rs").expect("rs facts");
    let callees: Vec<&str> = doc.calls.iter().map(|c| c.callee.as_str()).collect();
    assert!(
        callees.contains(&"helper_struct"),
        "struct literal inside json! must preserve call: {callees:?}"
    );
    assert!(
        callees.contains(&"helper_block"),
        "block expression inside json! must preserve call: {callees:?}"
    );
}

#[test]
fn rust_implicit_pub_variants_and_trait_items_respect_owner_visibility() {
    let src = r#"
pub enum Color { Red, Blue }
enum Secret { Hidden }
pub trait Runner { fn run(&self); }
trait Internal { fn step(&self); }
"#;
    let doc = public_facts(src, "vis.rs").expect("rs facts");
    let exported = |name: &str| {
        doc.declarations
            .iter()
            .find(|d| d.name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
            .exported
    };
    assert!(exported("Red"));
    assert!(exported("run"));
    assert!(!exported("Hidden"));
    assert!(!exported("step"));
}

#[test]
fn java_compact_constructor_module_c_receivers_and_pure_comment_star_code() {
    let java = "public record Pair(int a) { public Pair { } }\n";
    let java_doc = public_facts(java, "Pair.java").expect("java facts");
    assert!(
        java_doc
            .declarations
            .iter()
            .any(|d| d.name == "Pair" && d.kind == "constructor"),
        "compact_constructor_declaration must be emitted: {:?}",
        java_doc.declarations
    );
    let mod_java = "module com.example.app {}\n";
    let mod_doc = public_facts(mod_java, "module-info.java").expect("module-info facts");
    assert!(
        mod_doc.declarations.iter().any(|d| d.kind == "module"),
        "Java module_declaration must be emitted: {:?}",
        mod_doc.declarations
    );

    // Plain C ReceiverTypes
    let c_src = "struct Box { void (*run)(void); };\nvoid go(struct Box *b) { b->run(); }\n";
    let c_doc = public_facts(c_src, "box.c").expect("c facts");
    let call = c_doc
        .calls
        .iter()
        .find(|c| c.callee.contains("run"))
        .expect("c call");
    assert_eq!(call.receiver_type.as_deref(), Some("Box"));

    // is_pure_comment must not flag `*ptr = 0;` or `*gen() {}`
    assert!(!crate::signatures::renderer::is_pure_comment(
        "*ptr = 0;",
        crate::signatures::languages::CommentStyle::C
    ));
    assert!(!crate::signatures::renderer::is_pure_comment(
        "*gen() {}",
        crate::signatures::languages::CommentStyle::C
    ));
    assert!(crate::signatures::renderer::is_pure_comment(
        " * doc line",
        crate::signatures::languages::CommentStyle::C
    ));
}

#[test]
fn go_c_and_java_outline_body_skipping_matches_full_walk() {
    let cases = [
        (
            "main.go",
            "package main\nfunc Plain(x int) int {\n  y := x + 1\n  return y\n}\nfunc WithLocal() {\n  type Local struct { A int }\n  const K = 1\n}\n",
        ),
        (
            "main.c",
            "int plain(int x) { int y = x + 1; return y; }\nvoid with_struct(void) { struct Inner { int a; }; }\n",
        ),
        (
            "Main.java",
            "public class Main {\n  int plain(int x) { int y = x + 1; return y; }\n  void withLocal() { class Local { void m() {} } }\n}\n",
        ),
    ];
    for (path, src) in cases {
        let skipped = extract_declarations_document(src, path).expect("skipped outline");
        crate::signatures::tests::READ_EVERY_BODY.with(|flag| flag.set(true));
        let full = extract_declarations_document(src, path).expect("full outline");
        crate::signatures::tests::READ_EVERY_BODY.with(|flag| flag.set(false));
        let names = |doc: &GraphFactsDocument| -> Vec<(String, String)> {
            doc.declarations
                .iter()
                .map(|d| (d.name.clone(), d.kind.clone()))
                .collect()
        };
        assert_eq!(
            names(&skipped),
            names(&full),
            "body-skip mismatch on {path}"
        );
    }
}

#[test]
fn cancelled_job_returns_none_instead_of_empty_parse_deadline_doc() {
    let doc = octocode_engine::deep_stack::run_as_cancelled_job(|| {
        public_facts("pub fn alpha() {}\n", "cancel.rs")
    });
    assert!(
        doc.is_none(),
        "interrupted parse under cancellation must not fabricate an empty ParseDeadline doc: {doc:?}"
    );
}
