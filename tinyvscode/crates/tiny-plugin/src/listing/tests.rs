use super::*;

const MODULE: &str = r#"(module
    (import "host" "log" (func $log (param i32 i32)))
    (import "host" "limit" (global i64))
    (memory (export "memory") 1 4)
    (table (export "handlers") 2 funcref)
    (global $depth (export "depth") (mut i32) (i32.const 0))
    (func $tiny_alloc (export "tiny_alloc") (param i32) (result i32) (local i64)
        block (result i32)
            local.get 0
            i32.const 8
            i32.add
            i32.load offset=4
            br_if 0
            i32.const -1
        end
        call $log
        i32.const 7)
    (func (export "tick"))
    (data (i32.const 16) "abc")
    (@custom "producers" "abc"))"#;

#[test]
fn a_module_is_listed_with_its_functions_and_their_instructions() {
    let wasm = wat::parse_str(MODULE).unwrap();
    assert!(is_wasm(&wasm));
    let text = listing(&wasm).unwrap();
    let wanted = [
        format!("(module  ;; {} bytes", wasm.len()),
        "  (type 0 (func (param i32 i32)))".to_owned(),
        "  (type 1 (func (param i32) (result i32)))".to_owned(),
        "  (type 2 (func))".to_owned(),
        r#"  (import "host" "log" (func 0 $log (type 0) (param i32 i32)))"#.to_owned(),
        r#"  (import "host" "limit" (global i64))"#.to_owned(),
        "  (table 0 2 funcref)".to_owned(),
        "  (memory 0 1 4)  ;; 64 KiB pages".to_owned(),
        "  (global 0 (mut i32))".to_owned(),
        r#"  (export "memory" (memory 0))"#.to_owned(),
        r#"  (export "handlers" (table 0))"#.to_owned(),
        r#"  (export "depth" (global 1))"#.to_owned(),
        r#"  (export "tiny_alloc" (func 1 $tiny_alloc))"#.to_owned(),
        r#"  (export "tick" (func 2))"#.to_owned(),
    ];
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[..wanted.len()], wanted);
    let body = [
        "    (local i64)",
        "    block (result i32)",
        "      local.get 0",
        "      i32.const 8",
        "      i32.add",
        "      i32.load offset=4",
        "      br_if 0",
        "      i32.const -1",
        "    end",
        "    call 0 $log",
        "    i32.const 7",
        "  )",
    ];
    let start = lines
        .iter()
        .position(|line| {
            line.starts_with("  (func 1 $tiny_alloc (type 1) (param i32) (result i32)")
        })
        .expect("the function's header line");
    assert_eq!(lines[start + 1..=start + body.len()], body);
    assert!(lines.contains(&"  (data 0)  ;; 3 bytes"), "{text}");
    assert!(
        lines.contains(&r#"  ;; custom section "producers": 3 bytes"#),
        "{text}"
    );
    assert_eq!(lines.last(), Some(&")"));
}

/// Every instruction of the example plugins has a name of the text format: none falls
/// back to the parser's `visit_` spelling.
#[test]
fn the_example_plugins_are_listed_in_full() {
    for plugin in ["plugin-todo", "plugin-workbench"] {
        let path = format!(
            "{}/../../examples/{plugin}/plugin.wasm",
            env!("CARGO_MANIFEST_DIR")
        );
        let wasm = std::fs::read(&path).unwrap();
        let text = listing(&wasm).unwrap();
        assert!(
            !text.contains("visit_") && !text.contains("unknown"),
            "{plugin}"
        );
        assert!(text.contains("\n    local.get "), "{plugin}");
        assert!(
            text.lines().count() > 1000,
            "{plugin}: {} lines",
            text.lines().count()
        );
    }
}

#[test]
fn what_is_not_a_module_is_refused() {
    assert!(!is_wasm(b"plain text"));
    assert!(!is_wasm(b""));
    assert!(listing(b"plain text").is_err());
    // The magic alone, and a module cut short, are not modules.
    assert!(listing(b"\0asm").is_err());
    let wasm = wat::parse_str(MODULE).unwrap();
    assert!(listing(&wasm[..wasm.len() / 2]).is_err());
}
