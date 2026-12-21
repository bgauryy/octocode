//! Which declaration of its own file a bare name names, by the lexical
//! scopes around the site: the innermost enclosing scope that declares it,
//! then the file's top level. A declaration of any other scope (another
//! function's nested function, another class's member) is out of reach, and
//! the name goes on to the file's imports.
//!
//! - A function's body sees the functions and types nested in it. A type's
//!   body is no scope of the functions in it: Python, JS/TS, Rust and Go
//!   reach a member through a receiver. Only code written directly in a
//!   Python class body sees the names that body declares.
//! - A Python or Rust import written in an enclosing function, class or
//!   inline module binds before any scope outside it.
//! - Rust reaches an item of an inline module it is not in through a `use`
//!   of this file that names the module.
//! - C, C++ and CUDA: [`super::c_family`].
use super::linker::{Linked, Linker, Site};
use super::*;

/// Whether `kind` is a type's body (or a Rust `impl` block): its functions are
/// members, which no bare name in them reaches.
fn type_body(kind: &str) -> bool {
    TYPE_DECLARATION_KINDS.contains(&kind) || kind == "impl"
}

/// An import of the site's name written in an enclosing scope.
enum Nearer {
    /// It names another file, or a package: no declaration here.
    Elsewhere,
    /// It names an item of this file (Rust `use super::a::f`).
    Here(Vec<u32>),
}

impl Linker<'_> {
    pub(super) fn enclosing(&self, site: &Site) -> Option<Linked> {
        let declared = site.accepted(site.index.by_name.get(site.name)?.iter().copied());
        if declared.is_empty() {
            return None;
        }
        // A name cut from a written path (`Outer.Inner`) is spelled in full
        // there: its scope is the path's, not the site's.
        if !site.scoped {
            let confidence = confidence_for(&declared, Confidence::High);
            return Some((declared, "local", confidence));
        }
        let family = self.scope.families.get(self.file_of(site.caller) as usize);
        if family == Some(&"system") {
            return self.c_enclosing(site, declared);
        }
        let mut in_function = false;
        for scope in self.chain(Some(site.caller)) {
            let kind = self.kind_of(scope);
            let visible = !type_body(kind) || (family == Some(&"pypi") && !in_function);
            if visible {
                let found = self.declared_in(&declared, Some(scope));
                if !found.is_empty() {
                    return Some(local(found));
                }
                match self.nearer_import(site, scope, &declared) {
                    Some(Nearer::Elsewhere) => return None,
                    Some(Nearer::Here(found)) => return Some(local(found)),
                    None => {}
                }
            }
            in_function |= matches!(kind, "function" | "method");
        }
        let found = self.declared_in(&declared, None);
        if !found.is_empty() {
            return Some(local(found));
        }
        self.rust_inline_item(site, &declared)
    }

    /// The `declared` whose scope is `scope` (`None`: the file's top level). A
    /// TypeScript namespace the file opens again is the same scope.
    fn declared_in(&self, declared: &[u32], scope: Option<u32>) -> Vec<u32> {
        let scope = scope.unwrap_or(NONE);
        declared
            .iter()
            .copied()
            .filter(|id| self.same_scope(self.nodes[*id as usize].parent, scope))
            .collect()
    }

    fn same_scope(&self, a: u32, b: u32) -> bool {
        if a == b {
            return true;
        }
        if a == NONE || b == NONE || [a, b].iter().any(|id| self.kind_of(*id) != "namespace") {
            return false;
        }
        let (first, second) = (&self.nodes[a as usize], &self.nodes[b as usize]);
        first.name == second.name && self.same_scope(first.parent, second.parent)
    }

    /// The import that binds the site's name directly in `scope`, when one is
    /// written there.
    fn nearer_import(&self, site: &Site, scope: u32, declared: &[u32]) -> Option<Nearer> {
        let import = site
            .bindings
            .scoped_imports
            .iter()
            .filter(|import| import.local == site.name)
            .find(|import| {
                *import
                    .scope
                    .get_or_init(|| self.scope_at(site, import.line))
                    == Some(scope)
            })?;
        let own = self.scope.path(self.file_of(site.caller));
        if import.target != own || own.is_none() {
            return Some(Nearer::Elsewhere);
        }
        let found = self.items_named_by(import.specifier, declared);
        (!found.is_empty()).then_some(Nearer::Here(found))
    }

    /// The innermost function, type or module of the site's file whose lines
    /// hold `line`.
    fn scope_at(&self, site: &Site, line: u32) -> Option<u32> {
        site.index
            .decl_nodes
            .values()
            .copied()
            .filter(|id| {
                let node = &self.nodes[*id as usize];
                let kind = self.kind_of(*id);
                (node.line..=node.end_line).contains(&line)
                    && (type_body(kind) || matches!(kind, "function" | "method" | "module"))
            })
            .max_by_key(|id| {
                let node = &self.nodes[*id as usize];
                (
                    self.chain(Some(*id)).count(),
                    std::cmp::Reverse(node.end_line),
                )
            })
    }

    /// The `declared` items of inline modules some `use` of this Rust file
    /// names or globs.
    fn rust_inline_item(&self, site: &Site, declared: &[u32]) -> Option<Linked> {
        if !self.is_rust(site.caller) {
            return None;
        }
        let own = self.scope.path(self.file_of(site.caller))?;
        let mut found = site
            .bindings
            .scoped_imports
            .iter()
            .filter(|import| {
                import.target == Some(own) && (import.local == site.name || import.local == "*")
            })
            .flat_map(|import| self.items_named_by(import.specifier, declared))
            .collect::<Vec<_>>();
        found.sort_unstable();
        found.dedup();
        if !found.is_empty() {
            return Some(local(found));
        }
        // A macro is also in scope past its module under `#[macro_use]` or
        // `#[macro_export]`, which the facts do not record.
        let macros = declared
            .iter()
            .copied()
            .filter(|id| {
                let parent = self.nodes[*id as usize].parent;
                (self.is_macro)(*id) && parent != NONE && self.kind_of(parent) == "module"
            })
            .collect::<Vec<_>>();
        (!macros.is_empty()).then_some((macros, "local", Confidence::Medium))
    }

    /// The `declared` whose inline modules end the module path `specifier`
    /// spells before its item (`super::a::b::f` and `a::b::*` name the items of
    /// `b`): the two paths agree as far as both are written.
    fn items_named_by(&self, specifier: &str, declared: &[u32]) -> Vec<u32> {
        let mut written = specifier
            .split("::")
            .filter(|segment| !matches!(*segment, "" | "crate" | "self" | "super"))
            .collect::<Vec<_>>();
        written.pop();
        declared
            .iter()
            .copied()
            .filter(|id| {
                let modules = self
                    .chain(Some(self.nodes[*id as usize].parent))
                    .collect::<Vec<_>>();
                !modules.is_empty()
                    && !written.is_empty()
                    && modules.iter().all(|scope| self.kind_of(*scope) == "module")
                    && modules
                        .iter()
                        .zip(written.iter().rev())
                        .all(|(scope, segment)| self.name_of(*scope) == *segment)
            })
            .collect()
    }

    pub(super) fn name_of(&self, id: u32) -> &str {
        self.strings
            .get(self.nodes[id as usize].name as usize)
            .map_or("", String::as_str)
    }
}

pub(super) fn local(found: Vec<u32>) -> Linked {
    let confidence = confidence_for(&found, Confidence::High);
    (found, "local", confidence)
}
