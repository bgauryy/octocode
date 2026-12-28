//! The statement walk that collects document symbols: top-level and IIFE
//! statements, member-assigned functions and declarations nested in functions.

use oxc_ast::ast::{
    ArrowFunctionBody, BindingPattern, Class, Declaration, ExportDefaultDeclarationKind,
    Expression, Function, MemberExpression, Program, Statement,
};
use oxc_ast_visit::{VisitJs, walk_js};
use oxc_semantic::ScopeFlags;
use oxc_span::GetSpan;

use octocode_engine::deep_stack::job_cancelled;

use crate::signatures::js_oxc_shared::SpanPositions;

use super::DocumentSymbol;
use super::symbols::{
    class_members, class_symbol, collect_variable, container, enum_symbol, external_module_symbol,
    global_symbol, interface_symbol, namespace_symbol, type_alias_symbol,
};
use crate::signatures::js_oxc_commonjs::DefinedExport;
use octocode_engine::symbol_kind;
use std::collections::HashSet;

pub(super) fn collect_program(
    program: &Program,
    li: &SpanPositions,
    out: &mut Vec<DocumentSymbol>,
) {
    for stmt in &program.body {
        collect_statement(stmt, li, out);
    }
}

pub(super) fn collect_statement(
    stmt: &Statement,
    li: &SpanPositions,
    out: &mut Vec<DocumentSymbol>,
) {
    let first = out.len();
    match stmt {
        Statement::FunctionDeclaration(f) => push_opt(out, function_symbol(f, li)),
        Statement::ClassDeclaration(c) => push_opt(out, class_symbol(c, li)),
        Statement::VariableDeclaration(v) => collect_variable(v, li, out),
        Statement::TSInterfaceDeclaration(i) => push_opt(out, interface_symbol(i, li)),
        Statement::TSEnumDeclaration(e) => push_opt(out, enum_symbol(e, li)),
        Statement::TSNamespaceDeclaration(m) => push_opt(out, namespace_symbol(m, li)),
        Statement::TSExternalModuleDeclaration(m) => push_opt(out, external_module_symbol(m, li)),
        Statement::TSGlobalDeclaration(m) => push_opt(out, global_symbol(m, li)),
        Statement::TSTypeAliasDeclaration(t) => push_opt(out, type_alias_symbol(t, li)),
        Statement::ExportDeclaration(e) => {
            collect_declaration(&e.declaration, li, out);
        }
        Statement::ExportDefaultDeclaration(e) => match &e.declaration {
            ExportDefaultDeclarationKind::FunctionDeclaration(f) => {
                push_opt(out, function_symbol(f, li));
            }
            ExportDefaultDeclarationKind::ClassDeclaration(c) => push_opt(out, class_symbol(c, li)),
            _ => {}
        },
        // A top-level IIFE (UMD wrappers, legacy bundles) is the module's real
        // scope: outline its body instead of reporting an empty file.
        Statement::ExpressionStatement(e) => {
            if let Some(statements) = iife_statements(&e.expression) {
                for stmt in statements {
                    collect_statement(stmt, li, out);
                }
            }
        }
        _ => {}
    }
    // Export syntax belongs to the declaration, while selection ranges keep
    // pointing at symbol names. For multiple bindings, attach only the outer
    // edges so sibling ranges do not swallow each other.
    if matches!(
        stmt,
        Statement::ExportDeclaration(_) | Statement::ExportDefaultDeclaration(_)
    ) {
        let span = li.range(stmt.span());
        // A decorator list written before `export` belongs to the class, so
        // the declaration starts at whichever of the two comes first.
        if let Some(symbol) = out.get_mut(first)
            && span.start < symbol.range.start
        {
            symbol.range.start = span.start;
        }
        if out.len() > first
            && let Some(symbol) = out.last_mut()
        {
            symbol.range.end = span.end;
        }
    }
}

/// Functions and classes assigned to a member at module scope
/// (`res.redirect = function () {}`, `exports.handler = () => {}`,
/// `Widget.prototype.render = function () {}`): CommonJS and prototype-style
/// modules declare their API this way. Each spans its whole statement and is
/// named, like a method, by the assigned property, whose span is its
/// selection (the anchor a language server resolves). Only the declaration
/// outline collects them; the dependency graph keeps its binding-based
/// declarations.
pub(super) fn collect_member_functions(
    statements: &[Statement],
    li: &SpanPositions,
    out: &mut Vec<DocumentSymbol>,
) {
    for stmt in statements {
        let Statement::ExpressionStatement(statement) = stmt else {
            continue;
        };
        if let Some(body) = iife_statements(&statement.expression) {
            collect_member_functions(body, li, out);
            continue;
        }
        let Expression::AssignmentExpression(assignment) =
            statement.expression.without_parentheses()
        else {
            continue;
        };
        let Some(MemberExpression::StaticMemberExpression(target)) =
            assignment.left.as_member_expression()
        else {
            continue;
        };
        if member_path(&target.object).is_none() {
            continue;
        }
        let Some((symbol_kind, value)) = assigned_definition(&assignment.right) else {
            continue;
        };
        out.push(
            container(
                target.property.name.as_str(),
                symbol_kind,
                statement.span,
                target.property.span,
                function_value_children(value, li).unwrap_or_default(),
                li,
            )
            .of_value(value, li),
        );
    }
}

/// Statement-level calls whose last argument is a function
/// (`describe('x', () => {…})`, `it(…)`, `app.get('/x', (req, res) => {…})`,
/// `defineGetter(req, 'x', function x() {…})`): test suites, routes and
/// registered accessors declare their units this way. Each spans its whole
/// statement and is named by the label that identifies it: its first string
/// argument, else its first identifier argument, whose span is its
/// selection. A call with no label (`promise.catch(() => {…})`,
/// `items.map(…)`, `beforeEach(() => {…})`) declares nothing: the method it
/// is passed to names no unit of this file. The
/// declarations nested in the callback and the calls its body makes at its
/// own statement level are its children. Only the declaration outline
/// collects them, as it does member-assigned functions.
pub(super) fn collect_callback_calls(
    statements: &[Statement],
    li: &SpanPositions,
    out: &mut Vec<DocumentSymbol>,
) {
    for stmt in statements {
        if job_cancelled() {
            return;
        }
        let Statement::ExpressionStatement(statement) = stmt else {
            continue;
        };
        if let Some(body) = iife_statements(&statement.expression) {
            collect_callback_calls(body, li, out);
            continue;
        }
        if let Some(symbol) = callback_call(&statement.expression, statement.span, li) {
            out.push(symbol);
        }
    }
}

/// The declaration a call statement spanning `span` makes when its last
/// argument is a function ([`collect_callback_calls`]).
fn callback_call(
    expression: &Expression,
    span: oxc_span::Span,
    li: &SpanPositions,
) -> Option<DocumentSymbol> {
    let Expression::CallExpression(call) = expression.without_parentheses() else {
        return None;
    };
    let (last, named_by) = call.arguments.split_last()?;
    let callback = last.as_expression()?.without_parentheses();
    let body = match callback {
        Expression::FunctionExpression(function) => function.body.as_ref()?.statements.as_slice(),
        Expression::ArrowFunctionExpression(arrow) => match &arrow.body {
            ArrowFunctionBody::FunctionBody(body) => body.statements.as_slice(),
            _ => &[],
        },
        _ => return None,
    };
    let arguments = || {
        named_by
            .iter()
            .filter_map(|argument| argument.as_expression())
    };
    let (name, selection) = arguments()
        .find_map(|argument| match argument.without_parentheses() {
            Expression::StringLiteral(literal) => Some((literal.value.to_string(), literal.span)),
            Expression::TemplateLiteral(template) if template.expressions.is_empty() => template
                .quasis
                .first()
                .and_then(|quasi| quasi.value.cooked.as_ref())
                .map(|text| (text.to_string(), template.span)),
            _ => None,
        })
        .or_else(|| {
            arguments().find_map(|argument| match argument.without_parentheses() {
                Expression::Identifier(identifier) => {
                    Some((identifier.name.to_string(), identifier.span))
                }
                _ => None,
            })
        })?;
    let mut children = function_value_children(callback, li).unwrap_or_default();
    collect_callback_calls(body, li, &mut children);
    children.sort_by_key(|symbol| (symbol.range.start.line, symbol.range.start.character));
    Some(container(
        &name,
        symbol_kind::FUNCTION,
        span,
        selection,
        children,
        li,
    ))
}

/// The declarations of CommonJS exports defined in place, each named as
/// callers write it; returns the `(local, public)` export names they add. A
/// name the module already declares keeps that declaration's identity, so
/// its in-place definition is not declared.
pub(super) fn push_defined_exports(
    defined: Vec<(String, DefinedExport)>,
    li: &SpanPositions,
    out: &mut Vec<DocumentSymbol>,
) -> Vec<(String, String)> {
    let declared = out
        .iter()
        .map(|symbol| symbol.name.clone())
        .collect::<HashSet<_>>();
    let mut names = Vec::new();
    for (public, definition) in defined {
        if declared.contains(&definition.name) {
            continue;
        }
        let Some((symbol_kind, value)) = assigned_definition(definition.value) else {
            continue;
        };
        let children = match value.without_parentheses() {
            Expression::ClassExpression(class) => class_members(class, li),
            value => function_value_children(value, li).unwrap_or_default(),
        };
        out.push(
            container(
                &definition.name,
                symbol_kind,
                definition.span,
                definition.name_span,
                children,
                li,
            )
            .of_value(value, li),
        );
        names.push((definition.name, public));
    }
    out.sort_by_key(|symbol| (symbol.range.start.line, symbol.range.start.character));
    names
}

/// Whether `expression` is `a`, `this`, or a static member chain `a.b.c`
/// (not a call or computed member).
fn member_path(expression: &Expression) -> Option<()> {
    match expression.without_parentheses() {
        Expression::Identifier(_) | Expression::ThisExpression(_) => Some(()),
        Expression::StaticMemberExpression(member) => member_path(&member.object),
        _ => None,
    }
}

/// The function or class an assignment's right side defines, through chained
/// assignments (`a.x = b.x = function () {}`).
fn assigned_definition<'a>(expression: &'a Expression<'a>) -> Option<(u8, &'a Expression<'a>)> {
    match expression.without_parentheses() {
        value @ (Expression::FunctionExpression(_) | Expression::ArrowFunctionExpression(_)) => {
            Some((symbol_kind::FUNCTION, value))
        }
        value @ Expression::ClassExpression(_) => Some((symbol_kind::CLASS, value)),
        Expression::AssignmentExpression(inner) => assigned_definition(&inner.right),
        _ => None,
    }
}

/// Body statements of an immediately invoked function expression:
/// `(function(){…})()`, `(() => {…})()`, `!function(){…}()`, and
/// `(function(){…}).call(this, …)`.
fn iife_statements<'a>(expression: &'a Expression<'a>) -> Option<&'a [Statement<'a>]> {
    match expression.without_parentheses() {
        Expression::UnaryExpression(unary) => iife_statements(&unary.argument),
        Expression::CallExpression(call) => {
            let callee = match call.callee.without_parentheses() {
                Expression::StaticMemberExpression(member)
                    if matches!(member.property.name.as_str(), "call" | "apply") =>
                {
                    member.object.without_parentheses()
                }
                callee => callee,
            };
            match callee {
                Expression::FunctionExpression(function) => function
                    .body
                    .as_ref()
                    .map(|body| body.statements.as_slice()),
                Expression::ArrowFunctionExpression(arrow) => match &arrow.body {
                    ArrowFunctionBody::FunctionBody(body) => Some(body.statements.as_slice()),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    }
}

fn collect_declaration(decl: &Declaration, li: &SpanPositions, out: &mut Vec<DocumentSymbol>) {
    match decl {
        Declaration::FunctionDeclaration(f) => push_opt(out, function_symbol(f, li)),
        Declaration::ClassDeclaration(c) => push_opt(out, class_symbol(c, li)),
        Declaration::VariableDeclaration(v) => collect_variable(v, li, out),
        Declaration::TSInterfaceDeclaration(i) => push_opt(out, interface_symbol(i, li)),
        Declaration::TSEnumDeclaration(e) => push_opt(out, enum_symbol(e, li)),
        Declaration::TSNamespaceDeclaration(m) => push_opt(out, namespace_symbol(m, li)),
        Declaration::TSExternalModuleDeclaration(m) => push_opt(out, external_module_symbol(m, li)),
        Declaration::TSGlobalDeclaration(m) => push_opt(out, global_symbol(m, li)),
        Declaration::TSTypeAliasDeclaration(t) => push_opt(out, type_alias_symbol(t, li)),
        _ => {}
    }
}

pub(super) fn push_opt(out: &mut Vec<DocumentSymbol>, symbol: Option<DocumentSymbol>) {
    if let Some(symbol) = symbol {
        out.push(symbol);
    }
}

fn function_symbol(f: &Function, li: &SpanPositions) -> Option<DocumentSymbol> {
    let id = f.id.as_ref()?;
    Some(
        container(
            id.name.as_str(),
            symbol_kind::FUNCTION,
            f.span,
            id.span,
            nested_in_function(f, li),
            li,
        )
        .with_signature(li.signature(f.params.span, f.return_type.as_deref()))
        .of_function(f),
    )
}

/// Named declarations inside a function body: function declarations,
/// function-valued variables, and classes. The tree-sitter extractors report
/// nested Python and Rust functions the same way, each under its parent.
/// Ordinary locals stay out of the outline.
struct NestedDeclarations<'l, 's> {
    li: &'l SpanPositions<'s>,
    out: Vec<DocumentSymbol>,
}

impl<'a> VisitJs<'a> for NestedDeclarations<'_, '_> {
    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        if job_cancelled() {
            return;
        }
        // A declaration is its own container and collects its own body; a
        // function expression is transparent, so its declarations belong to
        // the enclosing named declaration.
        match it
            .is_declaration()
            .then(|| function_symbol(it, self.li))
            .flatten()
        {
            Some(symbol) => self.out.push(symbol),
            None => walk_js::walk_function(self, it, flags),
        }
    }

    fn visit_class(&mut self, it: &Class<'a>) {
        match it
            .is_declaration()
            .then(|| class_symbol(it, self.li))
            .flatten()
        {
            Some(symbol) => self.out.push(symbol),
            None => walk_js::walk_class(self, it),
        }
    }

    fn visit_variable_declarator(&mut self, it: &oxc_ast::ast::VariableDeclarator<'a>) {
        if let BindingPattern::BindingIdentifier(id) = &it.id
            && let Some(init) = &it.init
            && let Some(children) = function_value_children(init, self.li)
        {
            self.out.push(
                container(
                    id.name.as_str(),
                    symbol_kind::FUNCTION,
                    it.span,
                    id.span,
                    children,
                    self.li,
                )
                .of_value(init, self.li),
            );
            return;
        }
        walk_js::walk_variable_declarator(self, it);
    }
}

pub(super) fn nested_in_function(f: &Function, li: &SpanPositions) -> Vec<DocumentSymbol> {
    let mut nested = NestedDeclarations {
        li,
        out: Vec::new(),
    };
    if let Some(body) = &f.body {
        nested.visit_function_body(body);
    }
    nested.out
}

/// The nested declarations of a function-valued initializer (`() => {…}`,
/// `function () {…}`), or `None` when the value is not a function.
pub(super) fn function_value_children(
    init: &Expression,
    li: &SpanPositions,
) -> Option<Vec<DocumentSymbol>> {
    let mut nested = NestedDeclarations {
        li,
        out: Vec::new(),
    };
    match init.without_parentheses() {
        Expression::ArrowFunctionExpression(arrow) => nested.visit_arrow_function_body(&arrow.body),
        Expression::FunctionExpression(function) => {
            if let Some(body) = &function.body {
                nested.visit_function_body(body);
            }
        }
        _ => return None,
    }
    Some(nested.out)
}
