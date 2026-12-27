//! Structural arity of a TypeScript function, method or arrow, read from its
//! parameter list, and of a call from its argument list.

use octocode_engine::graph::GraphArity;
use oxc_ast::ast::{Argument, FormalParameters};

/// Required leading parameters, then optional (`?`, a default) ones, then a
/// rest parameter. A required parameter after an optional one is a shape
/// the arity cannot express.
pub(super) fn parameters(params: &FormalParameters) -> Option<GraphArity> {
    let mut arity = GraphArity::default();
    for parameter in &params.items {
        if parameter.optional || parameter.initializer.is_some() {
            arity.optional = arity.optional.checked_add(1)?;
        } else if arity.optional == 0 {
            arity.required = arity.required.checked_add(1)?;
        } else {
            return None;
        }
    }
    arity.variadic = params.rest.is_some();
    Some(arity)
}

/// The written number of arguments; `None` when a spread expands to an
/// unknown number.
pub(in crate::signatures) fn arguments(arguments: &[Argument]) -> Option<u32> {
    if arguments
        .iter()
        .any(|argument| matches!(argument, Argument::SpreadElement(_)))
    {
        return None;
    }
    u32::try_from(arguments.len()).ok()
}

/// Whether `ext` (a dialect/parser extension, case-insensitive) is TypeScript:
/// JavaScript omits arguments freely, so only a TypeScript declaration's
/// parameter list bounds its calls.
pub(super) fn is_typescript_ext(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("ts")
        || ext.eq_ignore_ascii_case("tsx")
        || ext.eq_ignore_ascii_case("mts")
        || ext.eq_ignore_ascii_case("cts")
}
