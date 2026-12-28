//! CommonJS module-load candidates with native in-file binding provenance.
//! This establishes literal module paths and lexical scope; [`bindings`]
//! and [`exports`] admit runtime identity only where oxc semantics prove it.

use std::collections::{HashMap, HashSet};

use oxc_ast::{AstKind, ast::*};
use oxc_semantic::{Scoping, Semantic, SymbolId};
use oxc_span::Span;

use super::js_oxc_shared::{SpanPositions, module_export_name};
use octocode_engine::graph::{GraphFactCommonJs, GraphFactDeclaration};

mod bindings;
mod exports;

pub(super) use exports::{DefinedExport, collect_common_js_exports, may_contain_exports};

/// Skip scope construction only when OXC's tokens rule out every supported
/// loader spelling. Comments, regexes, and ordinary prose strings cannot create
/// candidates. Escaped identifiers and sufficiently long escaped strings are
/// conservatively retained for AST decoding and binding checks.
pub(super) fn may_contain_loader(tokens: &[oxc_parser::Token], source: &str) -> bool {
    // `import(expr)`: a literal specifier is already a call fact.
    let computed_import = tokens.windows(3).any(|window| {
        window[0].kind() == oxc_parser::Kind::Import
            && window[1].kind() == oxc_parser::Kind::LParen
            && window[2].kind() != oxc_parser::Kind::Str
    });
    computed_import
        || tokens.iter().any(|token| {
            let kind = token.kind();
            if kind != oxc_parser::Kind::Ident
                && kind != oxc_parser::Kind::Require
                && kind != oxc_parser::Kind::Str
            {
                return false;
            }
            let Some(text) = source.get(token.start() as usize..token.end() as usize) else {
                return false;
            };
            if kind != oxc_parser::Kind::Str {
                token.escaped() || matches!(text, "require" | "createRequire")
            } else {
                // An escaped literal spelling a seven-character loader name needs
                // at least nine source bytes, including its two quote delimiters.
                (token.escaped() && text.len() >= 9)
                    || matches!(
                        text,
                        "'require'" | "\"require\"" | "'createRequire'" | "\"createRequire\""
                    )
            }
        })
}

/// The path `argument` holds: a string, a template with no substitution, or
/// an unwritten `const` bound to a string. `None` for one built at run time.
fn constant_specifier(
    scoping: &Scoping,
    constants: &HashMap<SymbolId, String>,
    argument: &Expression,
) -> Option<String> {
    match inner(argument) {
        Expression::StringLiteral(literal) => Some(literal.value.as_str().to_owned()),
        Expression::TemplateLiteral(template) => {
            template.single_quasi().map(|text| text.as_str().to_owned())
        }
        Expression::Identifier(identifier) => {
            reference_symbol(scoping, identifier).and_then(|symbol| constants.get(&symbol).cloned())
        }
        _ => None,
    }
}

const NON_LITERAL: &str = "non-literal-specifier";

/// The load sites of a module: every load with the module-scope names it
/// binds, and the index of each proven load (a trusted loader and a literal
/// specifier) by the span of its call.
#[derive(Default)]
pub(super) struct CommonJsLoads {
    pub(super) loads: Vec<GraphFactCommonJs>,
    pub(super) proven: HashMap<Span, usize>,
}

/// Every load site of `program`, with the module-scope names each one binds.
/// `declarations` is the file's outline, which names each binding's variable.
pub(super) fn collect_common_js_loads(
    semantic: &Semantic<'_>,
    program: &Program,
    li: &SpanPositions,
    declarations: &[GraphFactDeclaration],
) -> CommonJsLoads {
    let factories = create_require_factories(program);
    let writes = collect_writes(semantic);
    let loaders = collect_loader_constants(semantic, &factories, &writes);
    let (mut loads, admitted) = collect_load_sites(semantic, li, &writes, &loaders);
    bindings::attach(semantic, li, declarations, &admitted, &mut loads);
    CommonJsLoads {
        loads,
        proven: admitted,
    }
}

/// What the module writes: unbound global names, bound symbols, and
/// `module.require` members, plus the function bodies that may run later.
struct Writes<'a> {
    globals: HashSet<&'a str>,
    symbols: HashSet<SymbolId>,
    module_members: Vec<Span>,
    deferred_bodies: Vec<Span>,
}

/// Const string bindings usable as specifiers, and `createRequire` loaders
/// with the reason each one cannot be trusted, if any.
struct LoaderConstants {
    constants: HashMap<SymbolId, String>,
    loaders: HashMap<SymbolId, Option<&'static str>>,
}

pub(super) fn reference_symbol(
    scoping: &Scoping,
    identifier: &IdentifierReference,
) -> Option<SymbolId> {
    identifier
        .reference_id
        .get()
        .and_then(|id| scoping.get_reference(id).symbol_id())
}

/// Pass 1: the local symbols of value imports of `createRequire` from
/// `module` or `node:module`. Reads the symbol ids the semantic build set.
fn create_require_factories(program: &Program) -> HashSet<SymbolId> {
    let mut factories = HashSet::new();
    for statement in &program.body {
        let Statement::ImportDeclaration(import) = statement else {
            continue;
        };
        if !matches!(import.source.value.as_str(), "node:module" | "module")
            || import.import_kind == ImportOrExportKind::Type
        {
            continue;
        }
        for specifier in import.specifiers.iter().flatten() {
            let ImportDeclarationSpecifier::ImportSpecifier(specifier) = specifier else {
                continue;
            };
            if module_export_name(&specifier.imported).as_deref() == Some("createRequire")
                && specifier.import_kind != ImportOrExportKind::Type
                && let Some(symbol) = specifier.local.symbol_id.get()
            {
                factories.insert(symbol);
            }
        }
    }
    factories
}

/// Pass 2: every write and every function body, in one walk of the nodes.
fn collect_writes<'a>(semantic: &Semantic<'a>) -> Writes<'a> {
    let scoping = semantic.scoping();
    let mut global_writes = HashSet::new();
    let mut symbol_writes = HashSet::new();
    let mut module_member_writes = Vec::new();
    let mut deferred_bodies = Vec::new();
    for node in semantic.nodes().iter() {
        match node.kind() {
            AstKind::Function(function) => deferred_bodies.push(function.span),
            AstKind::ArrowFunctionExpression(function) => deferred_bodies.push(function.span),
            AstKind::AssignmentExpression(assignment) => {
                if let Some(member) = assignment.left.as_member_expression() {
                    let is_require = match member {
                        MemberExpression::StaticMemberExpression(member) => {
                            member.property.name == "require"
                        }
                        MemberExpression::ComputedMemberExpression(member) => {
                            matches!(inner(&member.expression), Expression::StringLiteral(literal) if literal.value == "require")
                        }
                        _ => false,
                    };
                    if is_require
                        && matches!(inner(member.object()), Expression::Identifier(identifier)
                            if identifier.name == "module" && reference_symbol(scoping, identifier).is_none())
                    {
                        module_member_writes.push(assignment.span);
                    }
                }
            }
            _ => {}
        }
        if let AstKind::IdentifierReference(identifier) = node.kind()
            && let Some(id) = identifier.reference_id.get()
        {
            let reference = scoping.get_reference(id);
            if reference.symbol_id().is_none() && reference.is_write() {
                global_writes.insert(identifier.name.as_str());
            }
            if reference.is_write()
                && let Some(symbol) = reference.symbol_id()
            {
                symbol_writes.insert(symbol);
            }
        }
    }
    Writes {
        globals: global_writes,
        symbols: symbol_writes,
        module_members: module_member_writes,
        deferred_bodies,
    }
}

/// Pass 3: unwritten const string bindings, and const bindings initialized
/// by a `createRequire` factory call.
fn collect_loader_constants(
    semantic: &Semantic<'_>,
    factories: &HashSet<SymbolId>,
    writes: &Writes<'_>,
) -> LoaderConstants {
    let scoping = semantic.scoping();
    let symbol_writes = &writes.symbols;
    let mut constants = HashMap::new();
    let mut loaders = HashMap::new();
    for node in semantic.nodes().iter() {
        let AstKind::VariableDeclaration(declaration) = node.kind() else {
            continue;
        };
        if declaration.kind != VariableDeclarationKind::Const {
            continue;
        }
        for declarator in &declaration.declarations {
            let BindingPattern::BindingIdentifier(identifier) = &declarator.id else {
                continue;
            };
            let Some(symbol) = identifier.symbol_id.get() else {
                continue;
            };
            let Some(initializer) = declarator.init.as_ref() else {
                continue;
            };
            if let Expression::StringLiteral(literal) = inner(initializer) {
                if symbol_writes.contains(&symbol) {
                    continue;
                }
                constants.insert(symbol, literal.value.as_str().to_owned());
            }
            let Expression::CallExpression(call) = inner(initializer) else {
                continue;
            };
            let Expression::Identifier(factory) = inner(&call.callee) else {
                continue;
            };
            if reference_symbol(scoping, factory).is_some_and(|id| factories.contains(&id)) {
                let local_base = call.arguments.len() == 1
                    && call.arguments[0]
                        .as_expression()
                        .is_some_and(is_import_meta_url);
                let reason = if symbol_writes.contains(&symbol)
                    || reference_symbol(scoping, factory)
                        .is_some_and(|id| symbol_writes.contains(&id))
                {
                    Some("loader-reassigned")
                } else {
                    (!local_base).then_some("non-local-loader-base")
                };
                loaders.insert(symbol, reason);
            }
        }
    }
    LoaderConstants { constants, loaders }
}

/// Pass 4: one fact per call through an unshadowed `require`,
/// `module.require`, or a `createRequire` loader, and per `import(..)` whose
/// path is no string literal (that one is a call fact), and the index of each
/// admitted load (a trusted loader and a literal specifier) by call span.
fn collect_load_sites(
    semantic: &Semantic<'_>,
    li: &SpanPositions,
    writes: &Writes<'_>,
    LoaderConstants { constants, loaders }: &LoaderConstants,
) -> (Vec<GraphFactCommonJs>, HashMap<Span, usize>) {
    let scoping = semantic.scoping();
    let is_deferred = |offset| {
        writes
            .deferred_bodies
            .iter()
            .any(|span| span.start <= offset && offset < span.end)
    };
    let deferred_member_write = writes
        .module_members
        .iter()
        .any(|span| is_deferred(span.start));
    let first_member_write_end = writes.module_members.iter().map(|span| span.end).min();
    let module_reassigned = |call: &CallExpression| {
        writes.globals.contains("module")
            || first_member_write_end.is_some_and(|end| {
                // Assignment RHS calls run before the member write commits. Function
                // bodies can execute later, so source offsets cannot order them.
                end <= call.span.start || deferred_member_write || is_deferred(call.span.start)
            })
    };
    let mut loads = Vec::new();
    let mut admitted = HashMap::new();
    for node in semantic.nodes().iter() {
        if let AstKind::ImportExpression(import) = node.kind()
            && !matches!(inner(&import.source), Expression::StringLiteral(_))
        {
            let specifier = constant_specifier(scoping, constants, &import.source);
            loads.push(GraphFactCommonJs {
                reason: specifier.is_none().then(|| NON_LITERAL.to_owned()),
                specifier,
                line: li.range(import.span).start.line + 1,
                kind: "dynamic-import".to_owned(),
                binding: "import".to_owned(),
                bindings: Vec::new(),
            });
            continue;
        }
        let AstKind::CallExpression(call) = node.kind() else {
            continue;
        };
        let (binding, loader_reason) = match inner(&call.callee) {
            Expression::Identifier(identifier) => match reference_symbol(scoping, identifier) {
                None if identifier.name == "require" => (
                    "unshadowed-global",
                    writes
                        .globals
                        .contains("require")
                        .then_some("loader-reassigned"),
                ),
                Some(symbol) if loaders.contains_key(&symbol) => {
                    ("create-require", loaders[&symbol])
                }
                _ => continue,
            },
            callee => {
                let Some(Expression::Identifier(identifier)) = require_member_object(callee) else {
                    continue;
                };
                if identifier.name != "module" || reference_symbol(scoping, identifier).is_some() {
                    continue;
                }
                (
                    "unshadowed-global",
                    module_reassigned(call).then_some("loader-reassigned"),
                )
            }
        };
        let specifier = if loader_reason.is_none() && !call.optional && call.arguments.len() == 1 {
            call.arguments[0]
                .as_expression()
                .and_then(|argument| constant_specifier(scoping, constants, argument))
        } else {
            None
        };
        let reason = loader_reason.or_else(|| specifier.is_none().then_some(NON_LITERAL));
        if reason.is_none() {
            admitted.insert(call.span, loads.len());
        }
        loads.push(GraphFactCommonJs {
            specifier,
            line: li.range(call.span).start.line + 1,
            // Inside a function body the load runs when the function does:
            // lazy, as an `import()` is.
            kind: if is_deferred(call.span.start) {
                "dynamic-import"
            } else {
                "commonjs-require"
            }
            .to_owned(),
            binding: binding.to_owned(),
            reason: reason.map(str::to_owned),
            bindings: Vec::new(),
        });
    }
    (loads, admitted)
}

fn is_import_meta_url(expression: &Expression) -> bool {
    matches!(inner(expression), Expression::StaticMemberExpression(member)
        if member.property.name == "url" && matches!(inner(&member.object), Expression::ImportMeta(_)))
}

pub(super) fn inner<'a>(expression: &'a Expression<'a>) -> &'a Expression<'a> {
    expression.get_inner_expression()
}

/// The unwrapped object of a `x.require` or `x["require"]` callee.
fn require_member_object<'a>(callee: &'a Expression<'a>) -> Option<&'a Expression<'a>> {
    match callee {
        Expression::StaticMemberExpression(member) if member.property.name == "require" => {
            Some(inner(&member.object))
        }
        Expression::ComputedMemberExpression(member) if matches!(inner(&member.expression), Expression::StringLiteral(literal) if literal.value == "require") => {
            Some(inner(&member.object))
        }
        _ => None,
    }
}
