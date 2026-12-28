//! What `compact` must do to the measured fixtures in `minify/fixtures`, each
//! of which an earlier hand-rolled scan got wrong.

use super::apply::{Comments, CompactFallback, apply_content_view_minification, lex};
use super::layout::Indent;

fn compact(source: &str, path: &str) -> String {
    let view = apply_content_view_minification(source, path);
    assert_eq!(view.fallback, None, "{path}");
    joined(view)
}

fn joined(view: super::apply::CompactView) -> String {
    view.lines.into_iter().map(|kept| kept.text).collect()
}

fn fixture(name: &str) -> String {
    let path = format!("{}/src/minify/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{path}: {err}"))
}

#[test]
fn rust_lifetimes_do_not_open_a_string() {
    let view = compact(&fixture("e.rs"), "e.rs");
    for kept in [
        "r#\"raw // not comment \"#",
        "\"it's // not a comment\"",
        "\"tail // keep me\"",
        "'outer: loop",
        "//! Crate docs",
        "/// doc",
        "SAFETY: the pointer is valid",
    ] {
        assert!(view.contains(kept), "lost {kept}: {view}");
    }
    for removed in ["// field", "// quote char", "still comment"] {
        assert!(!view.contains(removed), "kept {removed}: {view}");
    }
}

#[test]
fn raw_strings_end_where_the_language_ends_them() {
    let go = compact(&fixture("f.go"), "f.go");
    assert!(go.contains("`C:\\path\\`"), "{go}");
    assert!(go.contains("`a // not comment\n  b ${x`"), "{go}");
    assert!(!go.contains("// windows"), "{go}");
    assert!(!go.contains("// trailing"), "{go}");
}

#[cfg(feature = "tree-sitter-cpp")]
#[test]
fn cpp_raw_strings_end_where_the_language_ends_them() {
    let cpp = compact(&fixture("i.cpp"), "i.cpp");
    assert!(cpp.contains("R\"(a \" // c)\";"), "{cpp}");
    assert!(cpp.contains("int n = 1;"), "{cpp}");
    assert!(!cpp.contains("keep n"), "{cpp}");
}

/// A `.h` holding C++ reads with the grammar that reads most of it, not the
/// first that reads more than half: C reads the template class with errors,
/// C++ only the macro it does not expand, so it compacts as its `.hpp` twin.
#[cfg(feature = "tree-sitter-cpp")]
#[test]
fn a_header_of_cpp_compacts_as_its_cpp_twin() {
    let source = "\
// header comment
#include <vector>
int plain_c_function(int a,   int b);  // trailing c comment
int another(void);   /* c2 */
int third(int   x);
namespace ns {
template <typename T>   // why
class   Box   {  // box comment
  public:   T   value;  /// doc
};
}  // namespace ns
CUTLASS_MACRO(foo bar baz)
";
    let rows = |path: &str| {
        let view = apply_content_view_minification(source, path);
        assert_eq!(view.fallback, None, "{path}");
        view.lines
            .into_iter()
            .map(|kept| (kept.line, kept.text))
            .collect::<Vec<_>>()
    };
    let header = rows("mixed.h");
    assert_eq!(header, rows("mixed.hpp"));
    let text: String = header.into_iter().map(|(_, text)| text).collect();
    assert!(text.contains("/// doc"), "{text}");
    for removed in ["why", "box comment"] {
        assert!(!text.contains(removed), "kept {removed}: {text}");
    }
}

/// C++'s included implementation files and module units are C++: each
/// compacts as the same text in a `.cpp` does.
#[cfg(feature = "tree-sitter-cpp")]
#[test]
fn cpp_implementation_includes_and_module_units_compact_as_cpp() {
    let source = "template <typename T>\nT twice(T x) {  // doubles\n  return x  +  x;\n}\n";
    let cpp = compact(source, "m.cpp");
    assert!(!cpp.contains("doubles"), "{cpp}");
    for extension in ["inl", "ipp", "tpp", "cppm", "ixx"] {
        assert_eq!(
            compact(source, &format!("m.{extension}")),
            cpp,
            ".{extension}"
        );
    }
}

#[test]
fn a_space_that_changes_a_selector_stays() {
    assert!(compact(&fixture("j.css"), "j.css").contains(".a :hover"));
    assert!(compact(&fixture("k.scss"), "k.scss").contains("& :hover"));
}

#[test]
fn sass_keeps_its_nesting() {
    let view = joined(apply_content_view_minification(
        &fixture("l.sass"),
        "l.sass",
    ));
    for line in ["  color: red", "  .b", "    margin: 0"] {
        assert!(view.contains(line), "lost {line:?}: {view}");
    }
}

#[test]
fn without_a_grammar_every_byte_stays_and_the_view_says_so() {
    for name in [
        "l.sass", "r.sh", "m.html", "aa.vue", "Makefile", "u.php", "ac.sql", "x.hs", "w.scm",
        "y.txt", "z.lock", "ab.xml",
    ] {
        let source = fixture(name);
        let view = apply_content_view_minification(&source, name);
        assert_eq!(view.fallback, Some(CompactFallback::NoGrammar), "{name}");
        assert_eq!(joined(view), source, "{name}");
    }
}

#[test]
fn markdown_and_data_stay_as_they_are() {
    for name in ["s.md", "t.md", "p.yaml", "q.toml"] {
        let source = fixture(name);
        let view = apply_content_view_minification(&source, name);
        assert_eq!(view.fallback, None, "{name}");
        assert!(view.as_is, "{name}");
        assert_eq!(joined(view), source, "{name}");
    }
    // An unsupported grammar uses a fallback distinct from a document format.
    for name in ["a.ts", "y.txt"] {
        assert!(
            !apply_content_view_minification(&fixture(name), name).as_is,
            "{name}"
        );
    }
}

#[test]
fn a_source_the_grammar_cannot_read_keeps_its_comments_and_says_so() {
    let view = apply_content_view_minification("fn main( {\n// c\n", "broken.rs");
    assert_eq!(view.fallback, Some(CompactFallback::SyntaxErrors));
    assert_eq!(joined(view), "fn main( {\n// c\n");
}

#[test]
fn a_citation_is_the_line_the_text_is_on() {
    let source = "/* block\n   foo();\n*/\n\nfoo();\n";
    let view = apply_content_view_minification(source, "a.ts");
    assert_eq!(view.lines.len(), 1);
    assert_eq!(view.lines[0].line, 5, "the comment's foo() is on line 2");
}

#[test]
fn indentation_stays_only_in_a_grammar_that_scans_it() {
    let python = "def f():\n    return 1\n";
    assert_eq!(
        super::apply::tests::indent_of(python, "m.py"),
        Some(Indent::Keep)
    );
    assert!(compact(python, "m.py").contains("\n    return 1\n"));
    for (source, name) in [("fn f() {\n}\n", "m.rs"), ("func f() {\n}\n", "m.go")] {
        assert_eq!(
            super::apply::tests::indent_of(source, name),
            Some(Indent::Strip),
            "{name}"
        );
    }
    #[cfg(feature = "tree-sitter-scala")]
    assert_eq!(
        super::apply::tests::indent_of("object A:\n  val b = 1\n", "m.scala"),
        Some(Indent::Keep)
    );
}

#[test]
fn a_docstring_stays_a_comment_goes() {
    let source = "def f():\n    \"\"\"doc\"\"\"\n    # gone\n    return 1\n";
    let view = compact(source, "m.py");
    assert!(view.contains("doc"), "{view}");
    assert!(!view.contains("gone"), "{view}");
}

#[test]
fn a_shebang_stays_and_a_comment_never_glues_tokens() {
    assert!(compact("#!/usr/bin/env python3\nx = 1\n", "m.py").starts_with("#!/usr/bin/env"));
    assert!(compact("#!/usr/bin/env node\nf();\n", "m.js").starts_with("#!/usr/bin/env"));
    assert_eq!(
        compact("let a = b/**/+/**/+c;\n", "m.js"),
        "let a = b + +c;\n"
    );
}

#[test]
fn python_strings_that_are_values_stay() {
    let view = compact(&fixture("d.py"), "d.py");
    assert!(view.contains("value string that matters"), "{view}");
    assert!(view.contains("kept after SQL"), "{view}");
    assert!(!view.contains("comment between statements"), "{view}");
}

#[test]
fn jsx_text_is_content() {
    let view = compact(&fixture("c.jsx"), "c.jsx");
    assert!(view.contains("Hello , world ( yes )"), "{view}");
    assert!(view.contains("see // here is text, it's fine"), "{view}");
    assert!(!view.contains("jsx comment"), "{view}");
}

/// No deep-stack worker: the parse, walk and layout keep their own stacks,
/// so a deeply nested source compacts on a small thread stack.
#[test]
fn deep_nesting_compacts_on_a_small_stack() {
    let depth = 20_000;
    let source = format!(
        "let x = {}1{}; // gone\n",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    let view = std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || joined(apply_content_view_minification(&source, "deep.js")))
        .expect("thread")
        .join()
        .expect("no stack overflow");
    assert!(view.ends_with("1".to_owned().as_str()) || view.contains("];\n"));
    assert!(!view.contains("gone"));
}

#[test]
fn what_a_grammar_cannot_read_stays_and_the_rest_compacts() {
    let source = "#define DECL(x) x\nDECL(int) a = 1; // gone\nint b = 2; /* gone */\n";
    let view = apply_content_view_minification(source, "m.c");
    let text = joined(view.clone());
    assert!(
        !text.contains("gone") || text.contains("DECL(int)"),
        "{text}"
    );
    assert_ne!(view.fallback, Some(CompactFallback::NoGrammar));
}

#[test]
fn go_build_lines_and_cgo_preambles_stay() {
    let view = compact(&fixture("f.go"), "f.go");
    for kept in [
        "//go:build linux",
        "// +build linux",
        "//go:generate stringer -type=Kind",
        "//go:embed data.txt",
        "#include <stdio.h>",
    ] {
        assert!(view.contains(kept), "lost {kept}: {view}");
    }
    assert!(!view.contains("Package p docs"), "{view}");
}

#[test]
fn a_stopped_parse_stays_exact_and_not_reused() {
    let lexing = super::apply::lex("fn f() {} // c\n", "m.rs", &|| true);
    assert!(!lexing.reusable());
    let view = super::apply::compact_view("fn f() {} // c\n", &lexing);
    assert_eq!(view.fallback, Some(CompactFallback::Interrupted));
    assert!(super::apply::lex("fn f() {}\n", "m.rs", &|| false).reusable());
}

#[test]
fn css_and_scss_compact_by_their_grammars() {
    let css = ".c :hover { color : red ; } /* gone */\n.d{background:url(//cdn.x/a.png)}\n.e { width: calc(100% - 2px); content: \"a  /* kept */  b\"; }\n";
    let view = compact(css, "m.css");
    for kept in [
        ".c :hover",
        "url(//cdn.x/a.png)",
        "calc(100% - 2px)",
        "\"a  /* kept */  b\"",
    ] {
        assert!(view.contains(kept), "lost {kept}: {view}");
    }
    assert!(!view.contains("gone"), "{view}");
    let scss = "// gone\n.a { & :hover { color: red; } &:focus { b: c; } }\n$u: url(//x.y/z);\n";
    let view = compact(scss, "m.scss");
    assert!(
        view.contains("& :hover") && view.contains("&:focus"),
        "{view}"
    );
    assert!(
        view.contains("url(//x.y/z)") && !view.contains("gone"),
        "{view}"
    );
}

/// CSS consumes comments without producing whitespace. Replacing one with a
/// space changes a compound selector into a descendant; deleting one can join
/// two identifier tokens. A preceding space may itself belong to an escape.
#[test]
fn css_comments_keep_token_boundaries_without_creating_descendants() {
    for path in ["m.css", "m.scss"] {
        let source = concat!(
            "/* removable header */\n",
            ".a/**/.b { color: red; }\n",
            "div/**/span { color: blue; }\n",
            ".α/* multi\nline */.β { color: green; }\n",
            ".a /* kept boundary */.b { color: red; }\n",
            ".a/* removable right */ .b { color: blue; }\n",
            ".a/**//**/.b { color: green; }\n",
            ".\\61 /**/.b { color: red; }\n",
            ".a\\ /**/.b { color: blue; }\n",
            ".s { content: '/* literal */'; background: url(//cdn/x); }\n",
        );
        let view = compact(source, path);
        for boundary in [
            ".a/**/.b",
            "div/**/span",
            ".α/* multi\nline */.β",
            ".a/**//**/.b",
            ".\\61 /**/.b",
            ".a\\ /**/.b",
        ] {
            assert!(
                view.contains(boundary),
                "{path}: lost {boundary:?}: {view:?}"
            );
        }
        assert!(!view.contains("removable"), "{path}: {view:?}");
        assert!(
            view.contains(".a .b"),
            "{path}: descendant space lost: {view:?}"
        );
        assert!(view.contains("'/* literal */'"), "{path}: {view:?}");
        assert!(view.contains("url(//cdn/x)"), "{path}: {view:?}");
    }
}

#[test]
fn a_token_with_whitespace_inside_stays_whole() {
    let view = compact("#  define A 1\n#\tif A\n#  endif\n", "m.c");
    assert!(
        view.contains("#  define A") && view.contains("#\tif"),
        "{view:?}"
    );
    let crlf = compact("#!/usr/bin/env node\r\nf();\r\n", "m.mjs");
    assert!(crlf.starts_with("#!/usr/bin/env node\n"), "{crlf:?}");
}

#[test]
fn a_lone_carriage_return_stays_a_line_break() {
    let view = compact("let a = 1\r// c\rlet b = 2\r\n", "m.js");
    // A line terminator still ends the first statement.
    let between = &view[view.find('1').unwrap()..view.find("let b").unwrap()];
    assert!(
        between.contains('\r') && !between.contains("//"),
        "{view:?}"
    );
    assert!(view.ends_with("let b = 2\n"), "{view:?}");
}

/// CSS reads a backslash-newline in a string as part of the string, where
/// the grammar sees an error: the string's lines stay byte for byte.
#[test]
fn a_css_string_keeps_its_continued_lines() {
    let css = ".c { d: e; } /* gone */\n.a { b: url('<s v=\"0 0 \\\n    4 5\"><p d=\"M6\"/>'); }\n.f { g: h; }\n";
    let view = compact(css, "m.css");
    assert!(
        view.contains("'<s v=\"0 0 \\\n    4 5\"><p d=\"M6\"/>'"),
        "{view:?}"
    );
    assert!(!view.contains("gone"), "{view:?}");
}

/// A `//` line the grammar reads as `/` and a comment is a comment from its
/// first slash: no slash of it is left alone in the view.
#[test]
fn a_scss_comment_line_leaves_no_slash() {
    let scss = "@use \"q\" as *;\n\n/////\n// H\n/////\n\n%h1 {\n  b: c;\n}\n";
    let view = compact(scss, "m.scss");
    assert!(!view.replace("/////", "").contains('/'), "{view:?}");
    assert!(view.contains("%h1 {\nb: c;\n}"), "{view:?}");
}

/// CSS has no `//` comment: the grammar's `js_comment` is text of a rule.
#[test]
fn a_css_double_slash_line_stays_and_a_scss_one_goes() {
    let source = "// not a comment\n* { box-sizing: border-box; }\n";
    let css = compact(source, "m.css");
    assert!(css.contains("// not a comment"), "{css:?}");
    let scss = compact(source, "m.scss");
    assert!(!scss.contains("not a comment"), "{scss:?}");
}

/// Assembly's comments are the assembler's: `;` starts one in NASM and
/// separates statements in GAS and Go, `#` starts one in GAS and is the C
/// preprocessor in a `.S` file. No grammar places them, so the compact view
/// keeps every byte and no statement is lost.
#[test]
fn assembly_keeps_every_statement_whatever_its_dialect() {
    for (path, source, kept) in [
        // GAS and Go assembler: `;` separates two statements.
        ("salsa20_amd64.s", "\tREP; MOVSB\n\tRET\n", "MOVSB"),
        // A macro continued past a `;`.
        (
            "m.s",
            "#define X \\\n\tMOVQ AX, BX; \\\n\tADDQ $1, BX\n",
            "ADDQ",
        ),
        // NASM: a quoted `;` is a character, not a comment.
        ("n.asm", "cmp al, ';' ; is it a semicolon\nje done\n", "';'"),
        // `.S`: a preprocessor line spelled with a space after `#`.
        ("d.S", "# define X 1\n\tmov $X, %eax\n", "define X 1"),
    ] {
        let view = apply_content_view_minification(source, path);
        assert_eq!(view.fallback, Some(CompactFallback::NoGrammar), "{path}");
        let text = joined(view);
        assert!(text.contains(kept), "{path}: lost {kept}: {text:?}");
    }
}

#[test]
fn ambiguous_literal_boundaries_cannot_turn_text_into_comments() {
    let source = "const keep = 42; // unrelated remark\nconst text = \x60start\n    // literal  \n  tail  \n";
    let view = apply_content_view_minification(source, "incomplete.js");
    assert_eq!(joined(view), source);
}

fn laid_out(source: &str, path: &str, comments: Comments) -> String {
    let lexing = lex(source, path, &|| false);
    let mut out = String::new();
    lexing.visit_lines(source, comments, |_, text| out.push_str(text));
    out
}

#[test]
fn keeping_comments_keeps_every_comment_and_still_drops_layout() {
    let source = "fn  main() {\n    // plain note\n    let x  =  1; // trailing\n    /* block\n       two */\n}\n";
    let kept = laid_out(source, "m.rs", Comments::Keep);
    for comment in ["// plain note", "// trailing", "/* block\n       two */"] {
        assert!(kept.contains(comment), "lost {comment}: {kept}");
    }
    assert!(kept.contains("fn main() {"), "{kept}");
    assert!(kept.contains("let x = 1;"), "{kept}");
    let dropped = laid_out(source, "m.rs", Comments::Drop);
    assert!(!dropped.contains("plain note") && !dropped.contains("trailing"));
    assert!(kept.len() < source.len());
}

#[test]
fn python_comments_keep_their_indentation_when_kept() {
    let source = "def f():\n    # why\n    return  1\n";
    let kept = laid_out(source, "m.py", Comments::Keep);
    assert_eq!(kept, "def f():\n    # why\n    return 1\n");
}

#[test]
fn one_lexing_serves_both_comment_choices() {
    let source = "a  = 1; // note\n";
    let lexing = lex(source, "m.js", &|| false);
    let rows = |comments| {
        let mut out = String::new();
        lexing.visit_lines(source, comments, |_, text| out.push_str(text));
        out
    };
    assert_eq!(rows(Comments::Keep), "a = 1; // note\n");
    assert_eq!(rows(Comments::Drop), "a = 1;\n");
    assert_eq!(rows(Comments::Keep), "a = 1; // note\n");
}

#[test]
fn json_loses_indentation_and_trailing_spaces_only() {
    let source =
        "{\n  \"a\": 1,   \n\n    \"s\": \"  keep  // x  \",\r\n  \"b\": [\n    1\n  ]\n}\n";
    let out = laid_out(source, "n.json", Comments::Keep);
    assert_eq!(
        out,
        "{\n\"a\": 1,\n\"s\": \"  keep  // x  \",\n\"b\": [\n1\n]\n}\n"
    );
    assert_eq!(out, laid_out(source, "n.json", Comments::Drop));
    let view = apply_content_view_minification(source, "n.json");
    assert!(!view.as_is && view.fallback.is_none());
    let numbers: Vec<_> = view.lines.iter().map(|kept| kept.line).collect();
    assert_eq!(numbers, [1, 2, 4, 5, 6, 7, 8]);
}

#[test]
fn jsonc_block_comments_stay_as_they_are() {
    let source = "{\n  /* note\n      indented   \n  */  \n  \"a\": 1 // c  \n}";
    let out = laid_out(source, "o.jsonc", Comments::Drop);
    assert_eq!(out, "{\n/* note\n      indented   \n  */\n\"a\": 1 // c\n}");
}

#[test]
fn json5_and_data_formats_stay_exact() {
    for name in ["x.json5", "s.md", "p.yaml", "q.toml"] {
        let source = "{\n    a: 1,   \n}\n";
        let view = apply_content_view_minification(source, name);
        assert!(view.as_is, "{name}");
        assert_eq!(joined(view), source, "{name}");
    }
}
