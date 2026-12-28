//! Outlines skip what a Rust body declares nothing in, and read the same.

use super::*;
use crate::signatures::tests::{READ_EVERY_BODY, VISITED_NODES};
use std::cell::Cell;

/// Reads every body while held, as a graph walk does.
struct EveryBody;

impl EveryBody {
    fn hold() -> Self {
        READ_EVERY_BODY.with(|read| read.set(true));
        Self
    }
}

impl Drop for EveryBody {
    fn drop(&mut self) {
        READ_EVERY_BODY.with(|read| read.set(false));
    }
}

/// The outline of `source` and the nodes its walk entered.
fn outline(source: &str, path: &str) -> (Option<GraphFactsDocument>, usize) {
    VISITED_NODES.with(|count| count.set(0));
    let document = crate::signatures::extract_declarations_document(source, path);
    (document, VISITED_NODES.with(Cell::get))
}

/// The outline with bodies skipped and with every body read; both must
/// agree, and the skipping walk must enter no more nodes.
fn both(source: &str, path: &str) -> (usize, usize) {
    let (skipped, entered) = outline(source, path);
    let (read, every) = {
        let _every = EveryBody::hold();
        outline(source, path)
    };
    assert_eq!(skipped, read, "{path}");
    assert!(entered <= every, "{path}: {entered} > {every}");
    (entered, every)
}

const ITEMS_IN_BODIES: &str = r##"//! Items, labels, attributes and macros inside function bodies.
#![allow(dead_code)]
use std::fmt;
extern crate alloc;
mod outer { pub fn inner() {} }
macro_rules! make { ($n:ident) => { fn $n() {} }; }
make!(generated);
pub struct Plain { pub a: u8, b: Vec<u8> }
enum Shape { Dot, Line(u8), Box { w: u8, h: u8 } }
impl fmt::Display for Plain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let total = self.a as usize + self.b.len();
        'outer: for i in 0..total {
            for j in 0..i { if j == 3 { continue 'outer; } if j > 9 { break 'outer; } }
        }
        let c = 'x';
        let s = "fn struct enum use mod in a string";
        // a comment that says type and impl
        #[cfg(test)]
        let only_in_tests = 1;
        let built = Plain { #[cfg(test)] a: 1, b: Vec::new() };
        {
            #![cfg(test)]
            let inner = 2;
        }
        fn nested(x: u8) -> u8 { x + 1 }
        struct Local { field: u8 }
        enum LocalEnum { One, Two { named: u8 } }
        impl Local { make!(in_impl); const K: u8 = 1; type T = u8; fn m(&self) {} }
        trait LocalTrait { fn t(&self); type A; }
        mod local_mod { pub fn deep() {} }
        use std::collections::HashMap;
        extern "C" { fn ext(x: i32) -> i32; make!(in_extern); }
        static S: u8 = 0;
        const C: u8 = 1;
        type Alias = u8;
        union U { a: u8, b: u16 }
        macro_rules! local_macro { () => {} }
        let data = include_str!("data.txt");
        let bytes = std::include_bytes!("data.bin");
        let closure = |x: u8| { let y = x * 2; y };
        let r#type = 5;
        let matched = match total { 0 => { 1 } _ => { fn in_arm() {} 2 } };
        unsafe { let p = 3; }
        async { let q = 4; };
        loop { break; }
        write!(f, "{}", total + data.len() + bytes.len() + closure(1) as usize + matched)
    }
}
#[cfg(test)]
mod tests { #[test] fn t() { let x = 1; assert_eq!(x, 1); } }
"##;

#[test]
fn an_outline_reads_no_body_statement_that_declares_nothing() {
    let source = |statements: usize| {
        format!(
            "pub fn run(input: u32) -> u32 {{\n{}    input\n}}\n",
            "    let value = input.wrapping_mul(3) + helper(input, [1, 2, 3]);\n"
                .repeat(statements)
        )
    };
    let (small, small_every) = both(&source(4), "lib.rs");
    let (large, large_every) = both(&source(400), "lib.rs");
    // Reading every body grows with the body; the outline walk does not.
    assert!(large_every > small_every);
    assert_eq!(small, large);
}

#[test]
fn an_outline_skipping_bodies_keeps_every_item_label_attribute_and_macro() {
    let (entered, every) = both(ITEMS_IN_BODIES, "src/lib.rs");
    assert!(entered < every, "{entered} of {every}");
    let (document, _) = outline(ITEMS_IN_BODIES, "src/lib.rs");
    let names: Vec<_> = document
        .expect("outline")
        .declarations
        .into_iter()
        .map(|declaration| declaration.name)
        .collect();
    for name in [
        "nested",
        "Local",
        "field",
        "LocalEnum",
        "named",
        "K",
        "T",
        "m",
        "LocalTrait",
        "local_mod",
        "deep",
        "ext",
        "S",
        "C",
        "Alias",
        "U",
        "local_macro",
        "in_arm",
        "outer",
    ] {
        assert!(
            names.iter().any(|declared| declared == name),
            "{name}: {names:?}"
        );
    }
}

#[test]
fn a_recovered_parse_reads_every_body() {
    let broken = format!("{ITEMS_IN_BODIES}\nfn broken( {{ let x = 1;");
    let (entered, every) = both(&broken, "src/lib.rs");
    assert_eq!(entered, every);
}

#[test]
fn outlines_of_this_crate_read_the_same_with_bodies_skipped() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![root];
    let mut files = 0;
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).expect("source directory") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let source = std::fs::read_to_string(&path).expect("source");
                both(&source, &path.to_string_lossy());
                files += 1;
            }
        }
    }
    assert!(files > 0);
}
