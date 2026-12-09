//! Streaming instruction visitor formatting WebAssembly operators without materializing
//! `wasmparser::Operator` or invoking its `Debug` formatter.

use std::fmt::Write as _;

use wasmparser::{
    BlockType, BrTable, HeapType, Ieee32, Ieee64, MemArg, Ordering, RefType, ResumeTable, TryTable,
    ValType, VisitOperator,
};

use super::Known;

/// The first word of an instruction that the text format joins to the rest with a dot
/// (`i32.add`, `local.get`); any other keeps its underscore (`br_if`, `call_indirect`).
const DOTTED: [&str; 12] = [
    "i32", "i64", "f32", "f64", "v128", "local", "global", "table", "memory", "ref", "data", "elem",
];

#[derive(Clone, Copy)]
pub(super) enum Flow {
    Open,
    Else,
    End,
    Step,
}

trait FmtOperand {
    fn write_op(&self, out: &mut String);
}

macro_rules! impl_display_operand {
    ($($ty:ty),* $(,)?) => {
        $(
            impl FmtOperand for $ty {
                fn write_op(&self, out: &mut String) {
                    let _ = write!(out, "{self}");
                }
            }
        )*
    };
}

impl_display_operand!(u8, u32, u64, i32, i64, bool, ValType, RefType);

impl FmtOperand for HeapType {
    fn write_op(&self, out: &mut String) {
        if let Some(rt) = RefType::new(false, *self) {
            let _ = write!(out, "{rt}");
        } else {
            out.push_str("heap");
        }
    }
}

impl FmtOperand for Ieee32 {
    fn write_op(&self, out: &mut String) {
        let _ = write!(out, "{}", f32::from_bits(self.bits()));
    }
}

impl FmtOperand for Ieee64 {
    fn write_op(&self, out: &mut String) {
        let _ = write!(out, "{}", f64::from_bits(self.bits()));
    }
}

impl FmtOperand for MemArg {
    fn write_op(&self, out: &mut String) {
        let _ = write!(out, "offset={}", self.offset);
    }
}

impl FmtOperand for BlockType {
    fn write_op(&self, out: &mut String) {
        match self {
            Self::Empty => {}
            Self::Type(ty) => {
                let _ = write!(out, "(result {ty})");
            }
            Self::FuncType(ty) => {
                let _ = write!(out, "(type {ty})");
            }
        }
    }
}

impl FmtOperand for Ordering {
    fn write_op(&self, out: &mut String) {
        out.push_str(match self {
            Self::SeqCst => "seqcst",
            Self::AcqRel => "acqrel",
        });
    }
}

impl FmtOperand for TryTable {
    fn write_op(&self, out: &mut String) {
        self.ty.write_op(out);
    }
}

impl FmtOperand for ResumeTable {
    fn write_op(&self, out: &mut String) {
        let _ = write!(out, "{} handlers", self.handlers.len());
    }
}

impl FmtOperand for BrTable<'_> {
    fn write_op(&self, out: &mut String) {
        for target in self.targets().flatten() {
            let _ = write!(out, "{target} ");
        }
        let _ = write!(out, "{}", self.default());
    }
}

impl<T: FmtOperand> FmtOperand for Vec<T> {
    fn write_op(&self, out: &mut String) {
        for (i, item) in self.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            item.write_op(out);
        }
    }
}

/// Writes the instruction's name in the text format: `visit_i32_add` becomes `i32.add`.
pub(super) fn write_mnemonic(out: &mut String, visit: &str) {
    let name = visit.trim_start_matches("visit_");
    if name == "typed_select" || name == "typed_select_multi" {
        out.push_str("select");
        return;
    }
    match name.split_once('_') {
        Some((head, rest)) if DOTTED.contains(&head) => {
            out.push_str(head);
            out.push('.');
            if let Some(after) = rest.strip_prefix("atomic_") {
                out.push_str("atomic.");
                out.push_str(after);
            } else {
                out.push_str(rest);
            }
        }
        _ => out.push_str(name),
    }
}

pub(super) struct OpPrinter<'a> {
    pub(super) known: &'a Known,
    pub(super) args: String,
}

impl OpPrinter<'_> {
    fn block_arg(&mut self, blockty: BlockType) -> Flow {
        match blockty {
            BlockType::Empty => {}
            BlockType::Type(ty) => {
                let _ = write!(self.args, " (result {ty})");
            }
            BlockType::FuncType(ty) => {
                let _ = write!(self.args, " (type {ty})");
            }
        }
        Flow::Open
    }

    fn func_arg(&mut self, idx: u32) {
        self.args.push(' ');
        self.known.write_function(&mut self.args, idx);
    }

    fn call_indirect_arg(&mut self, type_index: u32, table_index: u32) {
        if table_index == 0 {
            let _ = write!(self.args, " (type {type_index})");
        } else {
            let _ = write!(self.args, " {table_index} (type {type_index})");
        }
    }

    fn mem_arg(&mut self, offset: u64) {
        if offset != 0 {
            let _ = write!(self.args, " offset={offset}");
        }
    }

    fn named_comment(&mut self, items: &[(&str, &dyn FmtOperand)]) {
        self.args.push_str("  ;; { ");
        for (i, (key, val)) in items.iter().enumerate() {
            if i > 0 {
                self.args.push_str(", ");
            }
            self.args.push_str(key);
            self.args.push_str(": ");
            val.write_op(&mut self.args);
        }
        self.args.push_str(" }");
    }
}

macro_rules! emit_visit_fn {
    (Block { blockty: $bt:ty } => $visit:ident) => {
        fn $visit(&mut self, blockty: $bt) -> Self::Output {
            (stringify!($visit), self.block_arg(blockty))
        }
    };
    (Loop { blockty: $bt:ty } => $visit:ident) => {
        fn $visit(&mut self, blockty: $bt) -> Self::Output {
            (stringify!($visit), self.block_arg(blockty))
        }
    };
    (If { blockty: $bt:ty } => $visit:ident) => {
        fn $visit(&mut self, blockty: $bt) -> Self::Output {
            (stringify!($visit), self.block_arg(blockty))
        }
    };
    (Else => $visit:ident) => {
        fn $visit(&mut self) -> Self::Output {
            (stringify!($visit), Flow::Else)
        }
    };
    (End => $visit:ident) => {
        fn $visit(&mut self) -> Self::Output {
            (stringify!($visit), Flow::End)
        }
    };
    (Br { relative_depth: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, relative_depth: $t) -> Self::Output {
            let _ = write!(self.args, " {relative_depth}");
            (stringify!($visit), Flow::Step)
        }
    };
    (BrIf { relative_depth: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, relative_depth: $t) -> Self::Output {
            let _ = write!(self.args, " {relative_depth}");
            (stringify!($visit), Flow::Step)
        }
    };
    (BrTable { targets: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, targets: $t) -> Self::Output {
            for target in targets.targets().flatten() {
                let _ = write!(self.args, " {target}");
            }
            let _ = write!(self.args, " {}", targets.default());
            (stringify!($visit), Flow::Step)
        }
    };
    (Call { function_index: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, function_index: $t) -> Self::Output {
            self.func_arg(function_index);
            (stringify!($visit), Flow::Step)
        }
    };
    (RefFunc { function_index: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, function_index: $t) -> Self::Output {
            self.func_arg(function_index);
            (stringify!($visit), Flow::Step)
        }
    };
    (CallIndirect { type_index: $t1:ty, table_index: $t2:ty } => $visit:ident) => {
        fn $visit(&mut self, type_index: $t1, table_index: $t2) -> Self::Output {
            self.call_indirect_arg(type_index, table_index);
            (stringify!($visit), Flow::Step)
        }
    };
    ($op:ident { local_index: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, local_index: $t) -> Self::Output {
            let _ = write!(self.args, " {local_index}");
            (stringify!($visit), Flow::Step)
        }
    };
    ($op:ident { global_index: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, global_index: $t) -> Self::Output {
            let _ = write!(self.args, " {global_index}");
            (stringify!($visit), Flow::Step)
        }
    };
    ($op:ident { value: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, value: $t) -> Self::Output {
            self.args.push(' ');
            value.write_op(&mut self.args);
            (stringify!($visit), Flow::Step)
        }
    };
    (MemorySize { mem: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, mem: $t) -> Self::Output {
            if mem != 0 {
                self.named_comment(&[("mem", &mem)]);
            }
            (stringify!($visit), Flow::Step)
        }
    };
    (MemoryGrow { mem: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, mem: $t) -> Self::Output {
            if mem != 0 {
                self.named_comment(&[("mem", &mem)]);
            }
            (stringify!($visit), Flow::Step)
        }
    };
    ($op:ident { memarg: $t:ty } => $visit:ident) => {
        fn $visit(&mut self, memarg: $t) -> Self::Output {
            self.mem_arg(memarg.offset);
            (stringify!($visit), Flow::Step)
        }
    };
    ($op:ident => $visit:ident) => {
        fn $visit(&mut self) -> Self::Output {
            (stringify!($visit), Flow::Step)
        }
    };
    ($op:ident { $($arg:ident: $argty:ty),+ } => $visit:ident) => {
        fn $visit(&mut self, $($arg: $argty),+) -> Self::Output {
            self.named_comment(&[$((stringify!($arg), &$arg)),+]);
            (stringify!($visit), Flow::Step)
        }
    };
}

macro_rules! define_visitor_methods {
    ($( @$proposal:ident $op:ident $({ $($arg:ident: $argty:ty),* })? => $visit:ident ($($ann:tt)*) )*) => {
        $( emit_visit_fn!($op $({ $($arg: $argty),* })? => $visit); )*
    };
}

impl<'a> VisitOperator<'a> for OpPrinter<'_> {
    type Output = (&'static str, Flow);

    wasmparser::for_each_visit_operator!(define_visitor_methods);
}
