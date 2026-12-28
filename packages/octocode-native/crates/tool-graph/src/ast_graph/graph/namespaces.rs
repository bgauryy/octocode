//! C# and Scala namespace imports as file dependencies.
//!
//! A C# `using N;` or a Scala wildcard import of a package (`import a.b._`,
//! `import a.b.*`) brings the types of `N` into scope without naming a
//! file. A type of `N` the file then uses (a call, a receiver type, a base
//! type) is a dependency on the file declaring it, as a Java class depends on
//! a class of its package (`java-same-package`): a `namespace-use` edge that
//! cites the import line. A namespace holds, in C#, the types its `namespace`
//! declarations enclose directly; in Scala, the top-level types of the files
//! whose directory ends in the package path, as Scala call linking reads a
//! package. A name the file declares itself, or (C#) one its own namespace
//! declares, binds there; a name two imported namespaces declare is
//! ambiguous: neither adds an edge.
//!
//! A Scala import also names a file outright: `import a.b.C`, each named
//! selector of `import a.b.{C, D => E, F as G}` and a wildcard of an object
//! (`import a.b.obj._`) depend on the one file declaring that top-level type
//! in package `a.b`, as a Java `import` does (`scala-import`). A package path
//! matches a directory by suffix, or, when the scan root lies inside the
//! package path (a scan of `.../scala/cats` holds `cats.data` as `data`), as
//! the root's own tail.
use super::*;
use crate::ast_graph::hashing::{FastMap as HashMap, FastSet as HashSet};
use crate::ast_graph::paths::{below_root, root_names};
use crate::ast_graph::store::tables::resolve::scala::imports::imported;

/// The edge kind of a type a namespace import brings into scope.
pub(super) const NAMESPACE_USE: &str = "namespace-use";

/// The edge kind of a Scala import that names the file declaring its type.
pub(super) const SCALA_IMPORT: &str = "scala-import";

/// The grammars whose namespace imports this pass links.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Grammar {
    CSharp,
    Scala,
}

fn grammar(file: &str, facts: &FileFacts) -> Option<Grammar> {
    match super::super::languages::canonical_language(file, &facts.language).as_str() {
        "csharp" => Some(Grammar::CSharp),
        "scala" => Some(Grammar::Scala),
        _ => None,
    }
}

const TYPE_KINDS: &[&str] = &[
    "class",
    "interface",
    "struct",
    "enum",
    "type",
    "trait",
    "object",
    "module",
    "record",
];

/// Where each type a namespace holds is declared.
#[derive(Default)]
struct Declared<'b> {
    /// C#: `(namespace, type name)` → declaring files.
    csharp: HashMap<(String, &'b str), Vec<&'b str>>,
    /// Scala: type name → each top-level declaration.
    scala: HashMap<&'b str, Vec<ScalaDecl<'b>>>,
    /// The scan root's named components, for a root inside a package path.
    root_names: Vec<String>,
}

/// A top-level Scala declaration: its directory, file and kind.
struct ScalaDecl<'b> {
    dir: &'b str,
    file: &'b str,
    kind: &'b str,
}

impl<'b> Declared<'b> {
    fn of(b: &'b BuiltGraph) -> Self {
        let mut declared = Self {
            root_names: root_names(&b.root),
            ..Self::default()
        };
        for (file, facts) in &b.facts {
            let Some(grammar) = grammar(file, facts) else {
                continue;
            };
            let by_id = facts
                .declarations
                .iter()
                .map(|decl| (decl.id.as_str(), decl))
                .collect::<HashMap<_, _>>();
            // A file-scoped `namespace N;` encloses no declaration node: it
            // holds the file's top-level types.
            let file_scoped = facts
                .declarations
                .iter()
                .find(|decl| {
                    decl.kind == "namespace" && decl.parent.is_none() && decl.end_line == decl.line
                })
                .map(|decl| decl.name.clone());
            for decl in facts
                .declarations
                .iter()
                .filter(|decl| TYPE_KINDS.contains(&decl.kind.as_str()))
            {
                match grammar {
                    Grammar::CSharp => {
                        let namespace = match decl.parent {
                            None => file_scoped.clone(),
                            Some(_) => enclosing_namespace(decl, &by_id),
                        };
                        if let Some(namespace) = namespace {
                            declared
                                .csharp
                                .entry((namespace, decl.name.as_str()))
                                .or_default()
                                .push(file);
                        }
                    }
                    Grammar::Scala if decl.parent.is_none() => declared
                        .scala
                        .entry(decl.name.as_str())
                        .or_default()
                        .push(ScalaDecl {
                            dir: dirname(file),
                            file,
                            kind: decl.kind.as_str(),
                        }),
                    Grammar::Scala => {}
                }
            }
        }
        declared
    }

    /// The files declaring `name` in the namespace or package `path`.
    fn files(&self, grammar: Grammar, path: &str, name: &str) -> Vec<&'b str> {
        match grammar {
            Grammar::CSharp => self
                .csharp
                .get(&(path.to_owned(), name))
                .cloned()
                .unwrap_or_default(),
            Grammar::Scala => self
                .scala_files(path, name)
                .into_iter()
                .map(|decl| decl.file)
                .collect(),
        }
    }

    /// The top-level Scala declarations of `name` in package `path` (dotted).
    fn scala_files(&self, path: &str, name: &str) -> Vec<&ScalaDecl<'b>> {
        let package = path.replace('.', "/");
        let suffix = format!("/{package}");
        // A scan root inside the package path holds it as the root's tail.
        let inside = below_root(&self.root_names, &package).map(|inner| {
            if inner.is_empty() {
                ".".to_owned()
            } else {
                inner
            }
        });
        self.scala
            .get(name)
            .into_iter()
            .flatten()
            .filter(|decl| {
                decl.dir == package
                    || decl.dir.ends_with(&suffix)
                    || inside.as_deref() == Some(decl.dir)
            })
            .collect()
    }

    /// The one file a Scala import names: package segments, then the first
    /// capitalised segment (else the last) as its top-level type;
    /// `objects_only` for a wildcard whose path ends in a lower-case name.
    fn scala_named_file(&self, segments: &[&str], wildcard: bool) -> Option<&'b str> {
        let upper = |segment: &&str| segment.starts_with(char::is_uppercase);
        let (at, objects_only) = match segments.iter().position(upper) {
            Some(at) => (at, false),
            None => (segments.len().checked_sub(1)?, wildcard),
        };
        let package = segments[..at].join(".");
        let mut files = self
            .scala_files(&package, segments[at])
            .into_iter()
            .filter(|decl| !objects_only || matches!(decl.kind, "object" | "module"))
            .map(|decl| decl.file);
        let (first, None) = (files.next()?, files.next()) else {
            return None;
        };
        (!package.is_empty()).then_some(first)
    }
}

/// The dotted namespace that directly encloses `decl` when every ancestor
/// is a `namespace` declaration; `None` for a nested or global type.
fn enclosing_namespace(decl: &Declaration, by_id: &HashMap<&str, &Declaration>) -> Option<String> {
    let mut names = Vec::new();
    let mut parent = decl.parent.as_deref();
    while let Some(id) = parent {
        let ancestor = by_id.get(id)?;
        if ancestor.kind != "namespace" {
            return None;
        }
        names.push(ancestor.name.as_str());
        parent = ancestor.parent.as_deref();
    }
    names.reverse();
    (!names.is_empty()).then(|| names.join("."))
}

/// The namespace or package a namespace import brings into scope: a C#
/// `using N;` (no alias), or a Scala wildcard (`a.b._`, `a.b.*`).
fn imported_namespace(grammar: Grammar, import: &Import) -> Option<&str> {
    let specifier = import.specifier.trim();
    match grammar {
        Grammar::CSharp => (import.local_name.is_none()
            && !specifier.is_empty()
            && !specifier.contains(['=', '<', ' ']))
        .then_some(specifier),
        Grammar::Scala => specifier
            .strip_suffix("._")
            .or_else(|| specifier.strip_suffix(".*"))
            .filter(|path| !path.is_empty() && !path.contains(['{', '}', ' '])),
    }
}

/// Every type name `facts` uses, with the line of its first use: a call's
/// head (`Chain` of `Chain.one()`), a receiver's type and a base type.
fn used_names(facts: &FileFacts) -> BTreeMap<&str, u32> {
    fn head(text: &str) -> &str {
        text.split(['.', '(', '<', '[']).next().unwrap_or_default()
    }
    let mut named = BTreeMap::<&str, u32>::new();
    let uses = facts
        .calls
        .iter()
        .flat_map(|call| {
            [
                Some(head(&call.callee)),
                call.receiver_type.as_deref().map(head),
            ]
            .into_iter()
            .flatten()
            .map(|name| (name, call.line))
        })
        .chain(
            facts
                .heritage
                .iter()
                .map(|heritage| (head(&heritage.target), heritage.line)),
        );
    for (name, line) in uses.filter(|(name, _)| name.starts_with(char::is_uppercase)) {
        let first = named.entry(name).or_insert(line);
        *first = (*first).min(line);
    }
    named
}

/// Links each C# and Scala file to the files declaring the types its
/// namespace imports bring in and it uses.
pub(super) fn link_namespace_uses(b: &mut BuiltGraph) {
    let declared = Declared::of(b);
    let mut gained = Vec::<(String, String, u32, &str)>::new();
    for (file, facts) in &b.facts {
        let Some(grammar) = grammar(file, facts) else {
            continue;
        };
        if grammar == Grammar::Scala {
            for import in &facts.imports {
                for named in imported(&[import.specifier.as_str()]) {
                    let mut segments = named.path.clone();
                    if !named.wildcard() {
                        segments.push(named.name);
                    }
                    if let Some(target) = declared.scala_named_file(&segments, named.wildcard())
                        && target != file
                    {
                        gained.push((file.clone(), target.to_owned(), import.line, SCALA_IMPORT));
                    }
                }
            }
        }
        let imports = facts
            .imports
            .iter()
            .filter_map(|import| Some((imported_namespace(grammar, import)?, import.line)))
            .collect::<Vec<_>>();
        if imports.is_empty() {
            continue;
        }
        let own_names = facts
            .declarations
            .iter()
            .map(|decl| decl.name.as_str())
            .collect::<HashSet<_>>();
        // C# binds a name in the file's own namespace chain before a `using`.
        let own_namespaces = facts
            .declarations
            .iter()
            .filter(|decl| decl.kind == "namespace")
            .flat_map(|decl| {
                let parts = decl.name.split('.').collect::<Vec<_>>();
                (1..=parts.len()).map(move |n| parts[..n].join("."))
            })
            .collect::<HashSet<_>>();
        for name in used_names(facts).into_keys() {
            if own_names.contains(name)
                || (grammar == Grammar::CSharp
                    && own_namespaces
                        .iter()
                        .any(|namespace| !declared.files(grammar, namespace, name).is_empty()))
            {
                continue;
            }
            let mut found = imports.iter().filter_map(|(path, line)| {
                let files = declared.files(grammar, path, name);
                (!files.is_empty()).then_some((files, *line))
            });
            let (Some((files, line)), None) = (found.next(), found.next()) else {
                continue;
            };
            gained.extend(
                files
                    .into_iter()
                    .filter(|target| target != file)
                    .map(|target| (file.clone(), target.to_owned(), line, NAMESPACE_USE)),
            );
        }
    }
    for (file, target, line, kind) in gained {
        let Some(mut node) = b.nodes.remove(&file) else {
            continue;
        };
        let test = b
            .facts
            .get(&file)
            .is_some_and(|facts| facts.test_scoped(line));
        add_edge(b, &mut node, &target, kind, line, &|_| test);
        if node
            .edges
            .get(&target)
            .is_some_and(|kinds| kinds.contains_key(kind))
            && let Some(facts) = b.facts.get_mut(&file)
        {
            facts.file_edges.push((target, kind.to_owned(), line));
        }
        b.nodes.insert(file, node);
    }
}
