//! The scope of a JS/TS local binding, from oxc semantics: a parameter, or a
//! name bound inside a function or a block, which no text outside that scope
//! and no other file can name.

/// The byte range of the scope of the local binding that `name` at byte `at`
/// of `content` names (its declaration or a resolved use): the innermost
/// function (or class static block) around the binding, else the block that
/// binds it. `None` when the name there binds at module or script scope,
/// names a namespace member or an enum member (reached through their owner),
/// is a shorthand object-pattern element (the language server also searches
/// the property it reads), lies in a scope `with` or a direct `eval` can
/// extend, or the parse recovered from errors.
pub(crate) fn local_binding_scope(
    content: &str,
    file_path: &str,
    name: &str,
    at: usize,
) -> Option<std::ops::Range<usize>> {
    let at = u32::try_from(at).ok()?;
    let facts = super::hot_facts::semantic_facts(content, file_path)?;
    facts.local_binding_scope(name, at)
}
