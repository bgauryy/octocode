//! The client against real language servers: rust-analyzer and gopls.
//!
//! Ignored by default (they need the servers installed and take a while to index):
//!
//! ```text
//! cargo test -p tiny-lsp --test real_servers -- --ignored --nocapture
//! ```
//!
//! Each test makes a scratch project, starts the server through a `tee` on both pipes (so
//! the raw traffic is kept), opens one file and checks hover, completion (and resolve),
//! signature help, definition, diagnostic ranges and cancel. Readiness is a bounded retry
//! on the answer itself: servers answer `null` (or "content modified") while they index.
//!
//! Every line that a request asks about starts with `/* 😀 */`, so a column counted in
//! characters instead of UTF-16 units is off by one and fails the check.
//!
//! The raw traffic and the parsed server messages go to `<base>/<server>/`, where `<base>`
//! is the repository's `.octocode/tmp/te-lsp-real/` when this workspace sits inside it, else
//! the system's temporary folder.

#[cfg(test)]
mod all_languages;
#[cfg(test)]
mod checks;
#[cfg(test)]
mod navigation;
#[cfg(test)]
mod support;
#[cfg(test)]
mod web_languages;

use std::path::PathBuf;

use checks::{Case, check};
use support::{Session, base, home, installed};

#[test]
#[ignore = "needs rust-analyzer; run with --ignored"]
fn rust_analyzer() {
    let Some(program) = installed(&[home().join(".cargo/bin/rust-analyzer")], "rust-analyzer")
    else {
        return;
    };
    let base = base();
    let project = tempfile::Builder::new()
        .prefix("rust-")
        .tempdir_in(&base)
        .unwrap();
    let root = project.path().to_path_buf();
    // `[workspace]` keeps cargo from looking for a workspace in the folders above.
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"scratch\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    let mut session = Session::start(&program, &[], &root, base.join("rust-analyzer"));
    check(
        &mut session,
        &root,
        "src/main.rs",
        &Case {
            language: "rust",
            base: "use std::collections::HashMap;\n\
                   \n\
                   /// Adds a text's length to a number.\n\
                   fn foo(a: u32, b: &str) -> usize {\n\
                   \x20   a as usize + b.len()\n\
                   }\n\
                   \n\
                   fn main() {\n\
                   \x20   /* 😀 */ let map: HashMap<u32, u32> = HashMap::new();\n\
                   \x20   /* 😀 */ let wrong: u32 = \"text\";\n\
                   \x20   /* 😀 */ let _ = (map.len(), wrong, foo(1, \"x\"));\n\
                   }\n",
            completing: "\nfn completing() {\n    /* 😀 */ let _ = std::collections::Ha",
            completion_label: "HashMap",
            signing: "\nfn signing() {\n    /* 😀 */ foo(1, ",
            active_parameter: "b: &str",
            hover_at: ("HashMap::new()", 9),
            hover_fence: "rust",
            hover_mentions: "HashMap",
            definition_at: ("foo(1, \"x\")", 0),
            defined_at: "fn foo",
            wrong: "\"text\"",
        },
    );
}

#[test]
#[ignore = "needs gopls; run with --ignored"]
fn gopls() {
    let Some(program) = installed(
        &[
            PathBuf::from("/opt/homebrew/bin/gopls"),
            home().join("go/bin/gopls"),
            PathBuf::from("/usr/local/bin/gopls"),
        ],
        "gopls",
    ) else {
        return;
    };
    let base = base();
    let project = tempfile::Builder::new()
        .prefix("go-")
        .tempdir_in(&base)
        .unwrap();
    let root = project.path().to_path_buf();
    std::fs::write(root.join("go.mod"), "module scratch\n\ngo 1.21\n").unwrap();
    let mut session = Session::start(&program, &[], &root, base.join("gopls"));
    check(
        &mut session,
        &root,
        "main.go",
        &Case {
            language: "go",
            base: "package main\n\
                   \n\
                   import (\n\
                   \t\"fmt\"\n\
                   \t\"strings\"\n\
                   )\n\
                   \n\
                   // foo adds a text's length to a number.\n\
                   func foo(a int, b string) int {\n\
                   \treturn a + len(b)\n\
                   }\n\
                   \n\
                   func main() {\n\
                   \t/* 😀 */ s := strings.ToUpper(\"x\")\n\
                   \t/* 😀 */ var wrong int = \"text\"\n\
                   \t/* 😀 */ fmt.Println(s, wrong, foo(1, \"x\"))\n\
                   }\n",
            completing: "\nfunc completing() {\n\t/* 😀 */ _ = strings.ToU",
            completion_label: "ToUpper",
            signing: "\nfunc signing() {\n\t/* 😀 */ foo(1, ",
            active_parameter: "b string",
            hover_at: ("ToUpper(", 2),
            hover_fence: "go",
            hover_mentions: "ToUpper",
            definition_at: ("foo(1, \"x\")", 0),
            defined_at: "func foo",
            wrong: "\"text\"",
        },
    );
}

#[test]
#[ignore = "needs sourcekit-lsp; run with --ignored"]
fn sourcekit_lsp_swift() {
    let Some(program) = installed(&[PathBuf::from("/usr/bin/sourcekit-lsp")], "sourcekit-lsp")
    else {
        return;
    };
    let base = base();
    let project = tempfile::Builder::new()
        .prefix("swift-")
        .tempdir_in(&base)
        .unwrap();
    let root = project.path().to_path_buf();
    std::fs::write(
        root.join("Package.swift"),
        "// swift-tools-version: 5.9\nimport PackageDescription\nlet package = Package(name: \"Scratch\", targets: [.executableTarget(name: \"Scratch\", path: \"Sources\")])\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("Sources")).unwrap();
    let mut session = Session::start(&program, &[], &root, base.join("sourcekit-lsp"));
    let swift_file = root.join("Sources/main.swift");
    let src = "func addSwift(_ a: Int, _ b: Int) -> Int {\n    return a + b\n}\nlet total = addSwift(4, 5)\n";
    std::fs::write(&swift_file, src).unwrap();
    session.server().open(&swift_file, "swift", src).unwrap();
    let pos = tiny_lsp::position_of(src, support::index_of(src, "addSwift(4", 2));
    let (loc, _) = support::until("sourcekit-lsp definition", || {
        session
            .server()
            .definition(&swift_file, pos.line + 1, pos.character + 1)
            .ok()
            .flatten()
    });
    assert_eq!(loc.line, 1);
    session.server().close(&swift_file).unwrap();
}
