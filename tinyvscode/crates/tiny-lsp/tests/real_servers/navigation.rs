//! The requested navigation and viewport-hint slice against a real Rust server.
use crate::support::{Session, answer, base, home, index_of, until};
use tiny_lsp::{NavTarget, Position, Range, position_of};

#[test]
#[ignore = "needs rust-analyzer; run explicitly"]
fn rust_type_implementation_and_viewport_hints() {
    let program = home().join(".cargo/bin/rust-analyzer");
    assert!(
        program.is_file(),
        "rust-analyzer must be installed for this explicit check"
    );
    let base = base();
    let dir = tempfile::Builder::new()
        .prefix("navigation-")
        .tempdir_in(&base)
        .unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname=\"navigation_probe\"\nversion=\"0.1.0\"\nedition=\"2021\"\n[workspace]\n",
    )
    .unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    let file = root.join("src/main.rs");
    let text = "trait Measure { fn value(&self) -> i32; }\nstruct Thing;\nimpl Measure for Thing { fn value(&self) -> i32 { 41 } }\nfn main() {\n    let item = Thing;\n    let answer = item.value();\n    println!(\"{}\", answer);\n}\n";
    std::fs::write(&file, text).unwrap();
    let mut session = Session::start(&program, &[], root, base.join("navigation"));
    session.server().open(&file, "rust", text).unwrap();
    for (target, needle, offset, expected_line) in [
        (NavTarget::TypeDefinition, "item.value", 0, 2),
        (NavTarget::Implementation, "trait Measure", 6, 3),
    ] {
        let at = position_of(text, index_of(text, needle, offset));
        let (locations, _) = until(target.method(), || {
            answer(|sent| {
                session.server().navigate(target, &file, at, move |reply| {
                    let _ = sent.send(reply);
                })
            })
            .and_then(Result::ok)
            .filter(|locations| !locations.is_empty())
        });
        assert!(
            locations
                .iter()
                .any(|location| location.path == file && location.line == expected_line),
            "{locations:?}"
        );
    }
    let range = Range {
        start: Position {
            line: 5,
            character: 0,
        },
        end: Position {
            line: 6,
            character: 0,
        },
    };
    let (hints, _) = until("viewport inlay hints", || {
        answer(|sent| {
            session.server().inlay_hints(&file, range, move |reply| {
                let _ = sent.send(reply);
            })
        })
        .and_then(Result::ok)
        .filter(|hints| !hints.is_empty())
    });
    assert!(
        hints
            .iter()
            .any(|hint| hint.position.line == range.start.line && hint.label.contains("i32")),
        "{hints:?}"
    );
    assert!(
        hints
            .iter()
            .all(|hint| hint.position.line >= range.start.line
                && hint.position.line < range.end.line)
    );
    let (tokens, _) = until("Rust semantic tokens", || {
        answer(|tx| {
            session
                .server()
                .semantic_tokens(&file, (0, 8), move |r| drop(tx.send(r)))
        })?
        .ok()
        .filter(|tokens| !tokens.is_empty())
    });
    assert!(
        tokens
            .iter()
            .any(|token| matches!(token.kind.as_ref(), "function" | "method" | "struct"))
    );
    assert!(tokens.iter().all(|token| token.line < 8));
    session.server().close(&file).unwrap();
}
