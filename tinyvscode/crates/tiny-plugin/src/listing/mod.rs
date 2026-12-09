//! A `WebAssembly` module as text, for showing a `.wasm` file in the editor: its sections
//! and every function's instructions, in the notation of the text format. It is a listing
//! to read, not text to assemble again: indexes stand for names, alignment hints are left
//! out, and operands the listing does not spell follow their instruction as a comment.

mod ops;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt::Write as _;

use anyhow::{Context, Result};
use wasmparser::{
    ElementItems, ExternalKind, FuncType, KnownCustom, Name, Parser, Payload, TypeRef,
};

use ops::{Flow, OpPrinter, write_mnemonic};

/// The size of a listing past which function bodies are no longer listed (their header
/// lines still are), so a large module does not become hundreds of megabytes of text.
pub const MAX_LISTED_BODIES: usize = 8 << 20;

/// Whether `bytes` start as a binary `WebAssembly` module (`\0asm`).
pub fn is_wasm(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\0asm")
}

/// What the listing knows of the module before it prints: its function types and the names
/// of its functions (the name section follows the code it names).
#[derive(Default)]
struct Known {
    types: Vec<FuncType>,
    /// The type of every function, imported ones first.
    functions: Vec<u32>,
    names: HashMap<u32, String>,
}

impl Known {
    fn read(wasm: &[u8]) -> Result<Self> {
        let mut known = Self::default();
        for payload in Parser::new(0).parse_all(wasm) {
            match payload? {
                Payload::TypeSection(types) => {
                    for ty in types.into_iter_err_on_gc_types() {
                        known.types.push(ty?);
                    }
                }
                Payload::ImportSection(imports) => {
                    for import in imports {
                        if let TypeRef::Func(ty) = import?.ty {
                            known.functions.push(ty);
                        }
                    }
                }
                Payload::FunctionSection(functions) => {
                    for ty in functions {
                        known.functions.push(ty?);
                    }
                }
                Payload::CustomSection(section) => {
                    if let KnownCustom::Name(names) = section.as_known() {
                        // A name section that does not parse costs the names, not the listing.
                        for name in names.into_iter().flatten() {
                            if let Name::Function(map) = name {
                                for naming in map.into_iter().flatten() {
                                    known.names.insert(naming.index, naming.name.to_owned());
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(known)
    }

    /// ` (param i32 i32) (result i64)` for a type index, or nothing for one out of range.
    fn signature(&self, ty: u32) -> String {
        let mut text = String::new();
        if let Some(ty) = self.types.get(ty as usize) {
            for (word, types) in [("param", ty.params()), ("result", ty.results())] {
                if !types.is_empty() {
                    let _ = write!(text, " ({word}");
                    for ty in types {
                        let _ = write!(text, " {ty}");
                    }
                    text.push(')');
                }
            }
        }
        text
    }

    fn write_function(&self, out: &mut String, index: u32) {
        match self.names.get(&index) {
            Some(name) => {
                let _ = write!(out, "{index} ${name}");
            }
            None => {
                let _ = write!(out, "{index}");
            }
        }
    }

    /// `12 $tiny_alloc` when the function has a name, `12` otherwise.
    fn function(&self, index: u32) -> String {
        let mut out = String::new();
        self.write_function(&mut out, index);
        out
    }
}

fn limits(least: u64, most: Option<u64>) -> String {
    most.map_or_else(|| least.to_string(), |most| format!("{least} {most}"))
}

/// One function of the code section: its header line, then its locals and instructions,
/// indented by their nesting, unless the listing is past [`MAX_LISTED_BODIES`].
fn function(
    text: &mut String,
    known: &Known,
    index: u32,
    body: &wasmparser::FunctionBody<'_>,
) -> Result<()> {
    let ty = known.functions.get(index as usize).copied().unwrap_or(0);
    let (name, signature) = (known.function(index), known.signature(ty));
    let size = body.range().len();
    if text.len() > MAX_LISTED_BODIES {
        let _ = writeln!(
            text,
            "  (func {name} (type {ty}){signature})  ;; {size} bytes, not listed"
        );
        return Ok(());
    }
    let _ = writeln!(
        text,
        "  (func {name} (type {ty}){signature}  ;; {size} bytes"
    );
    let mut locals = String::new();
    for local in body.get_locals_reader()? {
        let (count, ty) = local?;
        for _ in 0..count.min(64) {
            let _ = write!(locals, " {ty}");
        }
        if count > 64 {
            let _ = write!(locals, " (;{} more {ty};)", count - 64);
        }
    }
    if !locals.is_empty() {
        let _ = writeln!(text, "    (local{locals})");
    }
    let mut reader = body.get_operators_reader()?;
    let mut printer = OpPrinter {
        known,
        args: String::with_capacity(32),
    };
    let mut depth = 0_usize;
    while !reader.eof() {
        printer.args.clear();
        let (visit, flow) = reader.visit_operator(&mut printer)?;
        if matches!(flow, Flow::End | Flow::Else) {
            depth = depth.saturating_sub(1);
        }
        // The last `end` closes the function itself: its bracket says so.
        if !(reader.eof() && matches!(flow, Flow::End)) {
            let indent = 4 + 2 * depth.min(40);
            let _ = write!(text, "{:indent$}", "");
            write_mnemonic(text, visit);
            text.push_str(&printer.args);
            text.push('\n');
        }
        if matches!(flow, Flow::Open | Flow::Else) {
            depth += 1;
        }
    }
    text.push_str("  )\n");
    Ok(())
}

/// What an import brings in, as the text format writes it; a function takes the next of
/// the function indexes, which imports come first in.
fn import_kind(known: &Known, ty: TypeRef, imported: &mut u32) -> String {
    match ty {
        TypeRef::Func(ty) => {
            *imported += 1;
            let name = known.function(*imported - 1);
            format!("(func {name} (type {ty}){})", known.signature(ty))
        }
        TypeRef::Table(table) => format!(
            "(table {} {})",
            limits(table.initial, table.maximum),
            table.element_type
        ),
        TypeRef::Memory(memory) => format!("(memory {})", limits(memory.initial, memory.maximum)),
        TypeRef::Global(global) if global.mutable => {
            format!("(global (mut {}))", global.content_type)
        }
        TypeRef::Global(global) => format!("(global {})", global.content_type),
        TypeRef::Tag(tag) => format!("(tag (type {}))", tag.func_type_idx),
    }
}

/// The module in `wasm` as text. A module the parser cannot read is an error; nothing of it
/// runs. Reads the whole module: call it off the UI thread.
pub fn listing(wasm: &[u8]) -> Result<String> {
    let known = Known::read(wasm).context("not a WebAssembly module")?;
    let mut text = format!("(module  ;; {} bytes\n", wasm.len());
    let (mut imported, mut defined) = (0_u32, 0_u32);
    for payload in Parser::new(0).parse_all(wasm) {
        match payload? {
            Payload::TypeSection(_) => {
                for (index, _) in (0_u32..).zip(&known.types) {
                    let _ = writeln!(text, "  (type {index} (func{}))", known.signature(index));
                }
            }
            Payload::ImportSection(imports) => {
                for import in imports {
                    let import = import?;
                    let kind = import_kind(&known, import.ty, &mut imported);
                    let (from, name) = (import.module, import.name);
                    let _ = writeln!(text, "  (import {from:?} {name:?} {kind})");
                }
            }
            Payload::TableSection(tables) => {
                for (index, table) in (0_u32..).zip(tables) {
                    let ty = table?.ty;
                    let size = limits(ty.initial, ty.maximum);
                    let _ = writeln!(text, "  (table {index} {size} {})", ty.element_type);
                }
            }
            Payload::MemorySection(memories) => {
                for (index, memory) in (0_u32..).zip(memories) {
                    let memory = memory?;
                    let pages = limits(memory.initial, memory.maximum);
                    let _ = writeln!(text, "  (memory {index} {pages})  ;; 64 KiB pages");
                }
            }
            Payload::GlobalSection(globals) => {
                for (index, global) in (0_u32..).zip(globals) {
                    let ty = global?.ty;
                    let content = ty.content_type;
                    let _ = if ty.mutable {
                        writeln!(text, "  (global {index} (mut {content}))")
                    } else {
                        writeln!(text, "  (global {index} {content})")
                    };
                }
            }
            Payload::ExportSection(exports) => {
                for export in exports {
                    let export = export?;
                    let what = match export.kind {
                        ExternalKind::Func => format!("func {}", known.function(export.index)),
                        ExternalKind::Table => format!("table {}", export.index),
                        ExternalKind::Memory => format!("memory {}", export.index),
                        ExternalKind::Global => format!("global {}", export.index),
                        ExternalKind::Tag => format!("tag {}", export.index),
                    };
                    let _ = writeln!(text, "  (export {:?} ({what}))", export.name);
                }
            }
            Payload::StartSection { func, .. } => {
                let _ = writeln!(text, "  (start {})", known.function(func));
            }
            Payload::ElementSection(elements) => {
                for (index, element) in (0_u32..).zip(elements) {
                    let count = match element?.items {
                        ElementItems::Functions(items) => items.count(),
                        ElementItems::Expressions(_, items) => items.count(),
                    };
                    let _ = writeln!(text, "  (elem {index})  ;; {count} entries");
                }
            }
            Payload::CodeSectionEntry(body) => {
                function(&mut text, &known, imported + defined, &body)?;
                defined += 1;
            }
            Payload::DataSection(data) => {
                for (index, segment) in (0_u32..).zip(data) {
                    let size = segment?.data.len();
                    let _ = writeln!(text, "  (data {index})  ;; {size} bytes");
                }
            }
            Payload::CustomSection(section) => {
                let (name, size) = (section.name(), section.data().len());
                let _ = writeln!(text, "  ;; custom section {name:?}: {size} bytes");
            }
            _ => {}
        }
    }
    text.push_str(")\n");
    Ok(text)
}
