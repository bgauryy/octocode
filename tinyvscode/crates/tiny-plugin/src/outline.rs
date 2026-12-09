//! A `WebAssembly` module's interface as text, for showing a `.wasm` file in the editor: what
//! it imports, what it exports and its custom sections. Function bodies are not listed.

use std::fmt::Write as _;

use anyhow::Result;
use wasmi::{Engine, ExternType, Module, ValType};

use crate::running::wasm_error;

/// Whether `bytes` start as a binary `WebAssembly` module (`\0asm`).
pub fn is_wasm(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\0asm")
}

/// The interface of the module in `wasm`, in the notation of the text format: one line for
/// each import (in the module's order), each export (by name) and each custom section.
/// Validates the module, so one that is not valid is an error, and runs none of it. Reads
/// the whole module: call it off the UI thread.
pub fn outline(wasm: &[u8]) -> Result<String> {
    let module = Module::new(&Engine::default(), wasm).map_err(wasm_error)?;
    let mut text = format!("(module  ;; {} bytes\n", wasm.len());
    let _ = writeln!(text, "  ;; imports: {}", module.imports().count());
    for import in module.imports() {
        let (from, name, kind) = (import.module(), import.name(), extern_type(import.ty()));
        let _ = writeln!(text, "  (import {from:?} {name:?} {kind})");
    }
    let _ = writeln!(text, "  ;; exports: {}", module.exports().count());
    for export in module.exports() {
        let (name, kind) = (export.name(), extern_type(export.ty()));
        let _ = writeln!(text, "  (export {name:?} {kind})");
    }
    for section in module.custom_sections() {
        let (name, size) = (section.name(), section.data().len());
        let _ = writeln!(text, "  ;; custom section {name:?}: {size} bytes");
    }
    text.push_str(")\n");
    Ok(text)
}

/// A function's signature, or the limits of a table or memory, or a global's type.
fn extern_type(kind: &ExternType) -> String {
    let limits = |least: u64, most: Option<u64>| match most {
        Some(most) => format!("{least} {most}"),
        None => least.to_string(),
    };
    match kind {
        ExternType::Func(func) => {
            let mut text = String::from("(func");
            for (word, types) in [("param", func.params()), ("result", func.results())] {
                if !types.is_empty() {
                    let _ = write!(text, " ({word}");
                    for ty in types {
                        let _ = write!(text, " {}", val_type(*ty));
                    }
                    text.push(')');
                }
            }
            text.push(')');
            text
        }
        ExternType::Memory(memory) => {
            format!("(memory {})", limits(memory.minimum(), memory.maximum()))
        }
        ExternType::Table(table) => {
            let element = val_type(table.element().into());
            format!(
                "(table {} {element})",
                limits(table.minimum(), table.maximum())
            )
        }
        ExternType::Global(global) => {
            let content = val_type(global.content());
            if global.mutability().is_mut() {
                format!("(global (mut {content}))")
            } else {
                format!("(global {content})")
            }
        }
    }
}

fn val_type(ty: ValType) -> &'static str {
    match ty {
        ValType::I32 => "i32",
        ValType::I64 => "i64",
        ValType::F32 => "f32",
        ValType::F64 => "f64",
        ValType::V128 => "v128",
        ValType::FuncRef => "funcref",
        ValType::ExternRef => "externref",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODULE: &str = r#"(module
        (import "host" "log" (func (param i32 i32)))
        (import "host" "limit" (global i64))
        (memory (export "memory") 1 4)
        (table (export "handlers") 2 funcref)
        (global (export "depth") (mut i32) (i32.const 0))
        (func (export "tiny_alloc") (param i32) (result i32) local.get 0)
        (func (export "tick"))
        (@custom "producers" "abc"))"#;

    #[test]
    fn a_module_is_outlined_by_its_imports_exports_and_sections() {
        let wasm = wat::parse_str(MODULE).unwrap();
        assert!(is_wasm(&wasm));
        let text = outline(&wasm).unwrap();
        let wanted = [
            format!("(module  ;; {} bytes", wasm.len()),
            "  ;; imports: 2".to_owned(),
            r#"  (import "host" "log" (func (param i32 i32)))"#.to_owned(),
            r#"  (import "host" "limit" (global i64))"#.to_owned(),
            "  ;; exports: 5".to_owned(),
            r#"  (export "depth" (global (mut i32)))"#.to_owned(),
            r#"  (export "handlers" (table 2 funcref))"#.to_owned(),
            r#"  (export "memory" (memory 1 4))"#.to_owned(),
            r#"  (export "tick" (func))"#.to_owned(),
            r#"  (export "tiny_alloc" (func (param i32) (result i32)))"#.to_owned(),
            r#"  ;; custom section "producers": 3 bytes"#.to_owned(),
            ")".to_owned(),
        ];
        assert_eq!(text.lines().collect::<Vec<_>>(), wanted);
    }

    #[test]
    fn what_is_not_a_valid_module_is_refused() {
        assert!(!is_wasm(b"plain text"));
        assert!(!is_wasm(b""));
        assert!(outline(b"plain text").is_err());
        // The magic alone, and a module cut short, are not modules.
        assert!(outline(b"\0asm").is_err());
        let wasm = wat::parse_str(MODULE).unwrap();
        assert!(outline(&wasm[..wasm.len() / 2]).is_err());
    }
}
