//! C-family linking: header dialects, prototypes and definitions, linkage,
//! preprocessor recovery and assembly (C++ and CUDA idioms: `cpp.rs`).
use super::*;

pub(super) fn callers_at(root: &Path, target: &str, confidence: &str) -> Vec<String> {
    let out = ask_with(root, "callers", Some(target), |o| {
        o.confidence = Some(confidence.into());
    });
    assert_eq!(out.get("error"), None, "{out}");
    let mut ids = result_ids(&out)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

pub(super) fn callers(root: &Path, target: &str) -> Vec<String> {
    callers_at(root, target, "low")
}

fn language(root: &Path, file: &str) -> Value {
    ask(root, "node", Some(file))["node"]["language"].clone()
}

// ── Header dialect ──────────────────────────────────────────────────────────

/// CUTLASS shape: a `.h` header holding C++ (namespaces, a template) is read
/// as C++, so its template function is a declaration that `.cu` callers in
/// the same namespace reach, explicit template arguments and all.
#[test]
fn cpp_dot_h_headers_parse_as_cpp_and_link_template_calls() {
    let temp = fixture(&[
        (
            "src/reference/gemm_reference_operation.h",
            "#pragma once\nnamespace cutlass {\nnamespace library {\n\
             template <typename A, typename B = A>\n\
             void make_layouts(Manifest &manifest) {\n  make_gemm<A, B>(manifest);\n}\n\
             template <typename A, typename B>\nvoid make_gemm(Manifest &manifest) {}\n\
             }\n}\n",
        ),
        (
            "src/reference/gemm_f8.cu",
            "#include \"gemm_reference_operation.h\"\nnamespace cutlass {\nnamespace library {\n\
             void initialize_f8(Manifest &manifest) {\n  make_layouts<\n    float_e4m3_t,\n    float\n  >(manifest);\n}\n\
             }\n}\n",
        ),
        (
            "src/reference/gemm_s8.cu",
            "#include \"gemm_reference_operation.h\"\nnamespace cutlass {\nnamespace library {\n\
             void initialize_s8(Manifest &manifest) {\n  make_layouts<int8_t>(manifest);\n}\n\
             }\n}\n",
        ),
    ]);
    let root = ingested(&temp);
    let header = "src/reference/gemm_reference_operation.h";
    assert_eq!(language(root, header), "cpp");
    assert_eq!(
        callers(root, &format!("{header}#cutlass.library.make_layouts")),
        [
            "src/reference/gemm_f8.cu#cutlass.library.initialize_f8",
            "src/reference/gemm_s8.cu#cutlass.library.initialize_s8",
        ]
    );
    assert_eq!(
        callers(root, &format!("{header}#cutlass.library.make_gemm")),
        [format!("{header}#cutlass.library.make_layouts")]
    );
}

/// A plain C header stays C, even beside C++ sources.
#[test]
fn c_headers_stay_c() {
    let temp = fixture(&[
        (
            "api.h",
            "#ifdef __cplusplus\nextern \"C\" {\n#endif\nint compute(int x);\n#ifdef __cplusplus\n}\n#endif\n",
        ),
        (
            "lib.cpp",
            "#include \"api.h\"\nint run() { return compute(1); }\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(language(root, "api.h"), "c");
}

// ── C ───────────────────────────────────────────────────────────────────────

/// A `static` function has internal linkage: only its own translation unit
/// calls it. One in a header is visible to every file that includes it.
#[test]
fn c_static_functions_never_link_across_files() {
    let temp = fixture(&[
        (
            "a.c",
            "static int helper_one(void) { return 1; }\nint fa(void) { return helper_one(); }\n",
        ),
        ("sub/b.c", "int fb(void) { return helper_one(); }\n"),
        (
            "util.h",
            "static inline int clamp_it(int x) { return x; }\n",
        ),
        (
            "sub/c.c",
            "#include \"../util.h\"\nint fc(void) { return clamp_it(1); }\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(callers(root, "a.c#helper_one"), ["a.c#fa"]);
    assert_eq!(callers(root, "util.h#clamp_it"), ["sub/c.c#fc"]);
}

/// A header prototype and the definition in a `.c` file are one function:
/// callers in any directory, C or C++ (through `extern "C"`), reach the
/// definition, and the prototype is no second target. Two programs' `main`
/// make the same first call: each site links.
#[test]
fn c_calls_reach_the_definition_behind_a_header_prototype() {
    let temp = fixture(&[
        (
            "include/api.h",
            "#ifdef __cplusplus\nextern \"C\" {\n#endif\nint compute(int x);\n#ifdef __cplusplus\n}\n#endif\n",
        ),
        (
            "src/api.c",
            "#include \"../include/api.h\"\nint compute(int x) { return x; }\n",
        ),
        (
            "src/main.c",
            "#include \"../include/api.h\"\nint main(void) { return compute(1); }\n",
        ),
        (
            "app/tool.cpp",
            "#include \"../include/api.h\"\nint run_tool() { return compute(2); }\n",
        ),
        (
            "test/main.c",
            "#include \"../include/api.h\"\nint main(void) { return compute(3); }\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        callers(root, "src/api.c#compute"),
        [
            "app/tool.cpp#run_tool",
            "src/main.c#main",
            "test/main.c#main"
        ]
    );
    assert_eq!(callers(root, "include/api.h#compute"), Vec::<String>::new());
}

/// A forward `static` prototype in the same file is the same function as
/// its later definition: one target, high confidence.
#[test]
fn c_forward_declarations_link_their_own_definition() {
    let temp = fixture(&[(
        "x.c",
        "static int later(void);\nint first(void) { return later(); }\nstatic int later(void) { return 1; }\n",
    )]);
    let root = ingested(&temp);
    let callees = ask_with(root, "callees", Some("x.c#first"), |o| {
        o.confidence = Some("high".into());
    });
    assert_eq!(result_ids(&callees), ["x.c#later@2"], "{callees}");
}

/// Two programs each defining `usage`: each calls its own, and a third
/// file's call is ambiguous, so it links neither.
#[test]
fn c_same_extern_name_in_two_files_never_crosses() {
    let temp = fixture(&[
        (
            "tools/a.c",
            "void usage(void) {}\nint main_a(void) { usage(); return 0; }\n",
        ),
        (
            "tools2/b.c",
            "void usage(void) {}\nint main_b(void) { usage(); return 0; }\n",
        ),
        ("other/c.c", "int main_c(void) { usage(); return 0; }\n"),
    ]);
    let root = ingested(&temp);
    assert_eq!(callers(root, "tools/a.c#usage"), ["tools/a.c#main_a"]);
    assert_eq!(callers(root, "tools2/b.c#usage"), ["tools2/b.c#main_b"]);
}

/// Known limits, pinned: a call written inside a macro body is not expanded
/// at its use, and a call through a function pointer names no declaration.
#[test]
fn c_macro_bodies_and_function_pointers_link_nothing() {
    let temp = fixture(&[
        ("api.h", "int do_work(void);\n#define CALL_IT() do_work()\n"),
        ("api.c", "int do_work(void) { return 2; }\n"),
        (
            "main.c",
            "#include \"api.h\"\nstatic int local_only(void) { return 3; }\n\
             int main(void) { int (*cb)(void) = local_only; CALL_IT(); return cb(); }\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(callers(root, "api.c#do_work"), Vec::<String>::new());
    assert_eq!(callers(root, "main.c#local_only"), Vec::<String>::new());
}

/// A preprocessor branch tree-sitter cannot parse (`else` followed by an
/// `#ifdef`) is recovered locally: the other statements of the function
/// still link (libjpeg-turbo `djpeg.c` `main`).
#[test]
fn c_preprocessor_recovery_keeps_sibling_statements_linked() {
    let temp = fixture(&[
        ("err.c", "int std_error_init(int *e) { return *e; }\n"),
        (
            "main.c",
            "int main(int argc) {\n  int jerr = 0;\n  int r = std_error_init(&jerr);\n\
             if (argc > 1)\n    r = 1;\n  else\n#ifdef LOSSLESS\n    r = 2;\n#else\n    r = 3;\n#endif\n\
             return r;\n}\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(callers(root, "err.c#std_error_init"), ["main.c#main"]);
}

// ── Assembly ────────────────────────────────────────────────────────────────

/// Assembly shares the C family's linkage: a C prototype stands for the
/// `.globl` label an assembly file defines, and a label no directive
/// exports is never a target.
#[test]
fn c_calls_reach_exported_assembly_labels_through_their_prototype() {
    let temp = fixture(&[
        (
            "simd/jsimd_neon.S",
            ".text\n.globl jsimd_idct_neon\njsimd_idct_neon:\n    ret\nlocal_neon:\n    ret\n",
        ),
        (
            "simd/jsimd.c",
            "void jsimd_idct_neon(void);\nvoid local_neon(void);\nvoid jsimd_idct(void) { jsimd_idct_neon(); local_neon(); }\n",
        ),
    ]);
    let root = ingested(&temp);
    let ids = callees(root, "simd/jsimd.c#jsimd_idct")
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| id.starts_with("simd/jsimd_neon.S"))
        .collect::<Vec<_>>();
    assert_eq!(ids, ["simd/jsimd_neon.S#jsimd_idct_neon"]);
}

// ── Disabled preprocessor branches ──────────────────────────────────────────

/// `#if 0` is a comment in practice: nothing in it is compiled, so it adds
/// no include edge, no call edge and no link target; its `#else` is live.
#[test]
fn an_if_0_body_adds_no_edges() {
    let temp = fixture(&[
        ("never.h", "void never_fn(void);\n"),
        ("live.h", "void live_fn(void);\n"),
        ("off.h", "void off_fn(void);\n"),
        (
            "a.c",
            "#if 0\n#include \"never.h\"\nvoid dead(void) { never_fn(); }\n#else\n#include \"live.h\"\nvoid up(void) { live_fn(); }\n#endif\n#if 1\nvoid on(void) { live_fn(); }\n#else\n#include \"off.h\"\nvoid off(void) { off_fn(); }\n#endif\nvoid body(void) {\n#if 0\n  never_fn();\n#endif\n  up();\n}\nvoid after(void) { dead(); }\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(files(&ask(root, "deps", Some("a.c"))), ["live.h"]);
    let symbols = ask(root, "symbols", Some("a.c"));
    let names = result_ids(&symbols);
    for dead in ["a.c#dead", "a.c#off"] {
        assert!(!names.contains(&dead), "{symbols}");
    }
    for live in ["a.c#up", "a.c#on", "a.c#body"] {
        assert!(names.contains(&live), "{symbols}");
    }
    assert_eq!(callers(root, "never.h#never_fn"), Vec::<String>::new());
    assert_eq!(callers(root, "off.h#off_fn"), Vec::<String>::new());
    assert_eq!(callers(root, "a.c#up"), ["a.c#body"]);
}

/// A condition only a build can evaluate stays read: both branches are
/// candidates.
#[test]
fn an_undecided_if_keeps_both_branches() {
    let temp = fixture(&[
        ("x.h", "void x_fn(void);\n"),
        ("y.h", "void y_fn(void);\n"),
        (
            "a.c",
            "#if FEATURE\n#include \"x.h\"\n#else\n#include \"y.h\"\n#endif\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(files(&ask(root, "deps", Some("a.c"))), ["x.h", "y.h"]);
}

// ── Macro invocations ───────────────────────────────────────────────────────

/// C has no macro invocation syntax: `listLength(l)` invokes the
/// function-like `#define listLength(l)` with call syntax, so the call links
/// to the macro of the header the file includes, as it would to a function
/// (redis `adlist.h`). An object-like macro read as a value (`N + 1`) is no
/// call.
#[test]
fn a_function_like_macro_called_through_an_include_links_like_a_function() {
    let temp = fixture(&[
        (
            "src/adlist.h",
            "#define listLength(l) ((l)->len)\n#define N 3\nstruct list { int len; };\n",
        ),
        (
            "src/acl.c",
            "#include \"adlist.h\"\nint count(struct list *l) { return listLength(l); }\nint next(void) { return N + 1; }\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        callers(root, "src/adlist.h#listLength"),
        ["src/acl.c#count"]
    );
    assert_eq!(callers(root, "src/adlist.h#N"), Vec::<String>::new());
}

/// Rust gives macros their own invocation syntax, so the namespaces stay
/// apart beside C: `format!` expands only a macro, never `fn format`, and
/// `twice()` calls only a function, never `macro_rules! twice`.
#[test]
fn rust_macro_invocations_stay_apart_from_functions_beside_c_macros() {
    let temp = fixture(&[
        ("src/adlist.h", "#define twice(x) ((x) * 2)\n"),
        (
            "src/lib.rs",
            "macro_rules! twice { ($x:expr) => { $x * 2 }; }\npub fn format() -> u8 { 1 }\npub fn twice_fn() -> u8 { twice!(1) }\npub fn run() -> String { format!(\"{}\", 1) }\npub fn call() -> u8 { twice(2) }\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(callers(root, "src/lib.rs#format"), Vec::<String>::new());
    assert_eq!(callers(root, "src/lib.rs#twice"), ["src/lib.rs#twice_fn"]);
    assert_eq!(callers(root, "src/adlist.h#twice"), Vec::<String>::new());
}

/// A scan rooted inside the include root (`.../include/cute`) resolves an
/// include that spells the header from that root (`cute/tensor.hpp`); one
/// that names no file under the scan stays unresolved.
#[test]
fn c_includes_resolve_when_the_scan_root_lies_inside_the_include_root() {
    let temp = fixture(&[
        (
            "include/cute/tensor.hpp",
            "#pragma once\nint make_tensor(int n);\n",
        ),
        (
            "include/cute/algorithm/copy.hpp",
            "#pragma once\n#include <cute/tensor.hpp>\n#include <cute/missing.hpp>\ninline int copy(int n) { return make_tensor(n); }\n",
        ),
    ]);
    let root = temp.0.as_path();
    assert_eq!(
        ingest(root, &root.join("include/cute")).value.get("error"),
        None
    );
    let deps = super::imports::scoped_file_deps(
        root,
        Some("include/cute"),
        "include/cute/algorithm/copy.hpp",
    )
    .into_iter()
    .map(|(target, _, _)| target)
    .collect::<Vec<_>>();
    assert_eq!(deps, ["include/cute/tensor.hpp"]);
}

/// Assembly: `.globl`/`.global` labels are the symbols other files link; a
/// `bl`/`call`/`jmp` to one reaches it from the label the call sits under,
/// a label no directive exports stays in its file, and `.include` of an
/// assembly file is an import edge (`.inc` is no assembly extension: LLVM and
/// PHP use it too).
#[test]
fn assembly_calls_link_global_labels_across_files() {
    let temp = fixture(&[
        ("a.s", ".globl greet\ngreet:\n  ret\nhidden:\n  ret\n"),
        ("macros.s", ".set VALUE, 1\n"),
        ("other.s", "hidden:\n  ret\n"),
        (
            "main.s",
            ".globl main\nmain:\n  bl greet\n  call greet\n  bl hidden\n  jmp done\ndone:\n  ret\n.include \"macros.s\"\n",
        ),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        callees(root, "main.s#main"),
        [to("a.s#greet", "same-package"), to("main.s#done", "local")]
    );
    let deps = ask_with(root, "deps", Some("main.s"), |o| {
        o.edges = vec!["imports".into()];
    });
    assert_eq!(files(&deps), ["macros.s"], "{deps}");
}

/// Indirect register calls (`call rax`) are not label calls and must emit zero
/// false links even if another file defines a global label named `rax`.
#[test]
fn assembly_indirect_register_call_emits_zero_false_links() {
    let temp = fixture(&[
        ("decoy.s", ".globl rax\nrax:\n  ret\n"),
        ("boot.s", ".globl start\nstart:\n  call rax\n  ret\n"),
    ]);
    let root = ingested(&temp);
    assert_eq!(
        callees(root, "boot.s#start"),
        [],
        "indirect register `call rax` must emit 0 false links"
    );
}
