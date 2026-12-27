use std::cell::RefCell;
use std::collections::HashMap;

use regex::Regex;
use serde::Deserialize;
use tree_sitter::Node;

use crate::structural::language::AgLanguage;

use super::error::CompileError;
use super::expanded::ExpandedTree;
use super::matching::{
    CandidatePlan, CaptureEnv, CompiledCandidatePlan, ExecutionError, node_text,
};
use super::pattern::CompiledPattern;
use super::position::{ExactRange, Ordinal, RawOrdinal};

mod decode;
mod relation;

use decode::check_kinds;
pub(in crate::structural) use decode::decode_rule;
use relation::Relation;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::structural) struct RawRule {
    kind: Option<String>,
    #[serde(rename = "nthChild")]
    nth_child: Option<RawOrdinal>,
    range: Option<ExactRange>,
    pub(in crate::structural) pattern: Option<RawPattern>,
    pub(in crate::structural) regex: Option<String>,
    pub(in crate::structural) has: Option<Box<Self>>,
    pub(in crate::structural) inside: Option<Box<Self>>,
    precedes: Option<Box<Self>>,
    follows: Option<Box<Self>>,
    field: Option<String>,
    pub(in crate::structural) all: Option<Vec<Self>>,
    pub(in crate::structural) any: Option<Vec<Self>>,
    not: Option<Box<Self>>,
    #[serde(rename = "stopBy")]
    stop_by: Option<RawStopBy>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(in crate::structural) enum RawPattern {
    Text(String),
    Context(ContextPattern),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::structural) struct ContextPattern {
    context: String,
    selector: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawStopBy {
    Kind(StopKind),
    Rule(Box<RawRule>),
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum StopKind {
    #[default]
    Neighbor,
    End,
}

pub(super) struct CompiledRule {
    kind: Option<String>,
    nth_child: Option<Ordinal>,
    range: Option<ExactRange>,
    pattern: Option<CompiledPattern>,
    regex: Option<Regex>,
    /// Longest required case-sensitive literal extracted conservatively from
    /// `regex` (zero false negatives: `None` on top-level `|`, `(?i`, or `(?x`).
    regex_required: Option<memchr::memmem::Finder<'static>>,
    relations: Vec<Relation>,
    all: Vec<Self>,
    any: Vec<Self>,
    not: Option<Box<Self>>,
    pub(super) candidate_plan: CandidatePlan,
    compiled_candidates: CompiledCandidatePlan,
}

/// The engine tag of a rule that does not decode as a rule (an unknown key,
/// no matcher, a bad regex); a rule naming what this grammar cannot compile
/// is `structural.query.compileFailed`.
pub const RULE_INVALID: &str = "structural.rule.invalid";

/// One valid rule object: how a relational key (`has`, `inside`) combines with
/// `kind` and `stopBy`. Every rule error that lists the accepted keys shows it.
pub const EXAMPLE_RULE: &str =
    r#"{"kind":"class_declaration","has":{"kind":"extends_clause","stopBy":"end"}}"#;

impl CompiledRule {
    #[cfg(test)]
    pub(super) fn new(lang: &AgLanguage, rule: &serde_json::Value) -> Result<Self, CompileError> {
        let raw = decode_rule(rule)?;
        Self::compile(lang, &raw)
    }

    /// Every `kind` of the rule, at any depth, is checked before any
    /// pattern parses: a kind this grammar lacks is named as itself, never
    /// hidden behind an error of a pattern beside it.
    pub(super) fn compile(lang: &AgLanguage, raw: &RawRule) -> Result<Self, CompileError> {
        check_kinds(&lang.tree_sitter_language(), raw)?;
        Self::compile_checked(lang, raw)
    }

    pub(super) fn compile_checked(lang: &AgLanguage, raw: &RawRule) -> Result<Self, CompileError> {
        let pattern = raw
            .pattern
            .as_ref()
            .map(|pattern| pattern.compile(lang))
            .transpose()?;
        let regex = raw
            .regex
            .as_deref()
            .map(Regex::new)
            .transpose()
            .map_err(|err| CompileError::rule(format!("invalid rule regex: {err}")))?;
        let regex_required = raw
            .regex
            .as_deref()
            .filter(|_| regex.is_some())
            .and_then(required_regex_literal);
        let relations = raw
            .relations()
            .map(|(direction, rule)| Relation::compile(lang, direction, rule))
            .collect::<Result<Vec<_>, _>>()?;
        let all = raw
            .all
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|rule| Self::compile_checked(lang, rule))
            .collect::<Result<Vec<_>, _>>()?;
        let any = raw
            .any
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|rule| Self::compile_checked(lang, rule))
            .collect::<Result<Vec<_>, _>>()?;
        let not = raw
            .not
            .as_deref()
            .map(|rule| Self::compile_checked(lang, rule).map(Box::new))
            .transpose()?;

        let mut compiled = Self {
            kind: raw.kind.clone(),
            nth_child: raw
                .nth_child
                .as_ref()
                .map(|raw| Ordinal::compile(lang, raw))
                .transpose()?,
            range: raw.range.clone(),
            pattern,
            regex,
            regex_required,
            relations,
            all,
            any,
            not,
            candidate_plan: CandidatePlan::Any,
            compiled_candidates: CompiledCandidatePlan::Any,
        };
        if compiled.is_empty() {
            return Err(CompileError::rule(
                "invalid rule: rule must contain at least one matcher",
            ));
        }
        compiled.candidate_plan = compiled.compute_candidate_plan();
        compiled.compiled_candidates = compiled
            .candidate_plan
            .compile(&lang.tree_sitter_language());
        Ok(compiled)
    }

    fn is_empty(&self) -> bool {
        self.kind.is_none() && self.only_kind()
    }

    pub(super) fn simple_kind(&self) -> Option<&str> {
        let kind = self.kind.as_deref()?;
        self.only_kind().then_some(kind)
    }

    /// Takes the sole concrete `pattern` matcher when no other matcher is set;
    /// wildcard-root patterns (`CandidatePlan::Any`, e.g. `"$$$"` or `"$X"`)
    /// stay on [`CompiledRule`] so every node matches.
    pub(super) fn take_simple_pattern(&mut self) -> Option<CompiledPattern> {
        let only_pattern = self.kind.is_none()
            && self.nth_child.is_none()
            && self.range.is_none()
            && self.regex.is_none()
            && self.relations.is_empty()
            && self.all.is_empty()
            && self.any.is_empty()
            && self.not.is_none()
            && self
                .pattern
                .as_ref()
                .is_some_and(|p| !matches!(p.candidate_plan(), CandidatePlan::Any));
        only_pattern.then(|| self.pattern.take()).flatten()
    }

    /// Longest concrete literal required inside any matching candidate by
    /// `pattern`, `regex`, a top-level `all` conjunct, or a `has` descendant relation.
    pub(super) fn active_required(&self) -> Option<&memchr::memmem::Finder<'static>> {
        self.pattern
            .as_ref()
            .and_then(CompiledPattern::active_required)
            .into_iter()
            .chain(self.regex_required.as_ref())
            .chain(self.all.iter().filter_map(Self::active_required))
            .chain(
                self.relations
                    .iter()
                    .filter_map(relation::Relation::descendant_required),
            )
            .max_by_key(|finder| finder.needle().len())
    }

    /// When a rule has no single required literal (`active_required` is `None`)
    /// but has an `any` disjunction where EVERY branch requires a concrete
    /// literal, returns the deduplicated needles so the matcher can run a
    /// multi-needle Aho-Corasick bottom-up scan instead of a full-tree walk.
    pub(super) fn active_required_any(&self) -> Option<Vec<&[u8]>> {
        if self.any.is_empty() {
            return None;
        }
        let mut needles = Vec::with_capacity(self.any.len());
        for branch in &self.any {
            if let Some(finder) = branch.active_required() {
                needles.push(finder.needle());
            } else {
                needles.extend(branch.active_required_any()?);
            }
        }
        if needles.is_empty() {
            return None;
        }
        needles.sort_unstable();
        needles.dedup();
        Some(needles)
    }

    /// No matcher besides `kind` is set.
    fn only_kind(&self) -> bool {
        self.nth_child.is_none()
            && self.range.is_none()
            && self.pattern.is_none()
            && self.regex.is_none()
            && self.relations.is_empty()
            && self.all.is_empty()
            && self.any.is_empty()
            && self.not.is_none()
    }

    fn compute_candidate_plan(&self) -> CandidatePlan {
        let mut plan = CandidatePlan::Any;
        if let Some(kind) = &self.kind {
            plan = plan.intersect(CandidatePlan::from_kind(kind.clone()));
        }
        if let Some(pattern) = &self.pattern {
            plan = plan.intersect(pattern.candidate_plan().clone());
        }
        for rule in &self.all {
            plan = plan.intersect(rule.candidate_plan.clone());
        }
        if !self.any.is_empty() {
            let any_plan =
                CandidatePlan::union(self.any.iter().map(|rule| rule.candidate_plan.clone()));
            plan = plan.intersect(any_plan);
        }
        plan
    }

    #[inline]
    pub(super) fn matches_candidate(&self, candidate: Node<'_>) -> bool {
        self.compiled_candidates.matches(candidate)
    }

    /// Whether this rule's answer for a node depends on nothing but the node
    /// and the document: no capture is bound or compared (a named
    /// metavariable), and no ordinal reads the environment.
    pub(super) fn is_capture_free(&self) -> bool {
        self.nth_child.is_none()
            && self
                .pattern
                .as_ref()
                .is_none_or(CompiledPattern::binds_nothing)
            && self.relations.iter().all(Relation::is_capture_free)
            && self.all.iter().all(Self::is_capture_free)
            && self.any.iter().all(Self::is_capture_free)
            && self.not.as_deref().is_none_or(Self::is_capture_free)
    }

    /// `ancestors` is the candidate's ancestor chain (root first, parent
    /// last) when the caller already has it; `None` recomputes it once from
    /// the document's tree, and only if a matcher needs it.
    pub(super) fn matches<'t>(
        &self,
        candidate: Node<'t>,
        ancestors: Option<&[Node<'t>]>,
        document: &Document<'_, 't>,
        captures: &mut CaptureEnv,
    ) -> Result<bool, ExecutionError> {
        #[cfg(test)]
        super::tests::EVALUATIONS.with(|count| count.set(count.get() + 1));
        ExecutionError::check(document.deadline)?;
        if !self.matches_candidate(candidate) {
            return Ok(false);
        }
        if let Some(kind) = &self.kind
            && candidate.kind() != kind
        {
            return Ok(false);
        }
        // Every matcher binds into `captures` directly; on failure everything
        // bound since this checkpoint is rolled back, so a `false` result
        // always leaves the caller's environment unchanged.
        let checkpoint = captures.checkpoint();
        if self
            .range
            .as_ref()
            .is_some_and(|range| !range.matches(candidate, document))
        {
            return Ok(false);
        }
        if let Some(pattern) = &self.pattern
            && !pattern.matches(candidate, document.content, captures, document.deadline)?
        {
            captures.rollback(checkpoint);
            return Ok(false);
        }
        if let Some(regex) = &self.regex
            && !regex.is_match(node_text(candidate, document.content))
        {
            captures.rollback(checkpoint);
            return Ok(false);
        }
        if let Some(ordinal) = &self.nth_child
            && !ordinal.matches(candidate, ancestors, document, captures)?
        {
            captures.rollback(checkpoint);
            return Ok(false);
        }
        for relation in &self.relations {
            if !relation.matches(candidate, ancestors, document, captures)? {
                captures.rollback(checkpoint);
                return Ok(false);
            }
        }
        for rule in &self.all {
            if !rule.matches(candidate, ancestors, document, captures)? {
                captures.rollback(checkpoint);
                return Ok(false);
            }
        }
        if !self.any.is_empty() {
            let mut matched = false;
            for rule in &self.any {
                // A failed alternative rolls itself back (see above).
                if rule.matches(candidate, ancestors, document, captures)? {
                    matched = true;
                    break;
                }
            }
            if !matched {
                captures.rollback(checkpoint);
                return Ok(false);
            }
        }
        if let Some(rule) = &self.not {
            // `not` neither contributes bindings nor reads its siblings':
            // like ast-grep it asks whether the rule holds on its own, so a
            // name bound by a `has` beside it cannot make the negation vacuous.
            let negated =
                rule.matches(candidate, ancestors, document, &mut CaptureEnv::default())?;
            if negated {
                captures.rollback(checkpoint);
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// What `has` and `inside` relations that look through every level (`stopBy:
/// end`) already settled for one file's tree: a nested node starts its own
/// walk through the levels below (or above) it, so without this a chain of
/// n nodes is walked n times. Only a relation whose rules read and bind no
/// capture is kept ([`CompiledRule::is_capture_free`]): its answer for a node
/// is then the same whoever asks, and the first walk settles every node it
/// passed. Its nodes are those of one [`ExpandedTree`], whose bodies live as
/// long as the file's match, so no node address repeats.
#[derive(Default)]
pub(super) struct RelationMemo {
    /// By relation (its address, which lives as long as the compiled rule)
    /// and node, whether the relation holds for that node.
    answers: RefCell<HashMap<(usize, usize), bool>>,
}

impl RelationMemo {
    fn get(&self, relation: usize, node: Node<'_>) -> Option<bool> {
        self.answers.borrow().get(&(relation, node.id())).copied()
    }

    fn set(&self, relation: usize, node: Node<'_>, holds: bool) {
        self.answers
            .borrow_mut()
            .insert((relation, node.id()), holds);
    }
}

pub(super) struct Document<'a, 't> {
    /// `None` keeps nothing: every relation walks.
    pub(super) memo: Option<&'a RelationMemo>,
    pub(super) content: &'a str,
    pub(super) deadline: super::Deadline,
    /// The tree every relation reads, macro bodies expanded.
    pub(super) tree: &'t ExpandedTree<'t>,
    /// The content's line index, built when a column is first needed: most
    /// parsed files hold no match and need none.
    pub(super) line_index: &'a std::cell::OnceCell<octocode_engine::text::LineIndex>,
}

impl Document<'_, '_> {
    /// The content's line index ([`Self::line_index`]), built on first use.
    pub(super) fn lines(&self) -> &octocode_engine::text::LineIndex {
        self.line_index
            .get_or_init(|| octocode_engine::text::LineIndex::tree_sitter(self.content))
    }
}

/// Conservatively extract the longest required literal substring (`>= 2` ASCII
/// bytes) from a Rust `regex` pattern string for bottom-up `memmem` indexing.
///
/// Soundness (zero false negatives):
/// - Returns `None` if any case-insensitive (`i`) or ignore-whitespace (`x`)
///   inline flag appears anywhere in the pattern, or if any top-level `|`
///   alternation exists.
/// - Drops any literal atom followed by an optional quantifier (`?`, `*`, `{0`).
/// - Skips character classes `[...]` and parenthesized groups `(...)` (while
///   still scanning groups for `(?...i` / `(?...x` flags).
pub(super) fn required_regex_literal(pattern: &str) -> Option<memchr::memmem::Finder<'static>> {
    let bytes = pattern.as_bytes();
    let mut best: Vec<u8> = Vec::new();
    let mut run: Vec<u8> = Vec::new();
    let mut depth: usize = 0;
    let mut class_depth: usize = 0;
    let mut class_first = false;
    let mut i = 0usize;

    let flush = |run: &mut Vec<u8>, best: &mut Vec<u8>| {
        if run.len() >= 2 && run.len() > best.len() {
            best.clear();
            best.extend_from_slice(run);
        }
        run.clear();
    };
    // Parse a regex counted repetition `{m}`, `{m,}`, or `{m,n}` starting at
    // `open`, returning `(close_index, allows_zero)`. Anything else (such as
    // `{foo|bar}` or `{(?i)foo}`) is NOT a quantifier and returns `None` so
    // inner `|` / `(?i)` tokens are never skipped.
    let parse_brace_quantifier = |open: usize| -> Option<(usize, bool)> {
        if bytes.get(open) != Some(&b'{') {
            return None;
        }
        let mut j = open + 1;
        let min_start = j;
        let mut all_zero = true;
        while let Some(&d) = bytes.get(j) {
            if !d.is_ascii_digit() {
                break;
            }
            if d != b'0' {
                all_zero = false;
            }
            j += 1;
        }
        if j == min_start {
            return None;
        }
        match bytes.get(j) {
            Some(b'}') => Some((j, all_zero)),
            Some(b',') => {
                j += 1;
                while bytes.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                (bytes.get(j) == Some(&b'}')).then_some((j, all_zero))
            }
            _ => None,
        }
    };
    let is_optional_quantifier = |pos: usize| -> bool {
        match bytes.get(pos) {
            Some(b'?' | b'*') => true,
            Some(b'{') => parse_brace_quantifier(pos).is_some_and(|(_, allows_zero)| allows_zero),
            _ => false,
        }
    };
    let is_repeat_quantifier = |pos: usize| -> bool {
        bytes.get(pos) == Some(&b'+') || parse_brace_quantifier(pos).is_some()
    };

    while i < bytes.len() {
        let b = bytes[i];
        if class_depth > 0 {
            if b == b'\\' {
                i = i.saturating_add(2);
                class_first = false;
                continue;
            }
            if b == b'[' {
                class_depth += 1;
                class_first = true;
                i += 1;
                if bytes.get(i) == Some(&b'^') {
                    i += 1;
                }
                continue;
            }
            if b == b']' && !class_first {
                class_depth -= 1;
            }
            class_first = false;
            i += 1;
            continue;
        }
        match b {
            b'[' => {
                if depth == 0 {
                    flush(&mut run, &mut best);
                }
                class_depth = 1;
                class_first = true;
                i += 1;
                if bytes.get(i) == Some(&b'^') {
                    i += 1;
                }
            }
            b'(' => {
                if depth == 0 {
                    flush(&mut run, &mut best);
                }
                depth += 1;
                i += 1;
                if bytes.get(i) == Some(&b'?') {
                    i += 1;
                    // Inspect inline flags up to `:` or `)` or `<`.
                    let mut j = i;
                    while j < bytes.len() && !matches!(bytes[j], b':' | b')' | b'<') {
                        if matches!(bytes[j], b'i' | b'x') {
                            return None;
                        }
                        j += 1;
                    }
                }
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'|' => {
                if depth == 0 {
                    return None;
                }
                i += 1;
            }
            b'\\' => {
                let Some(&next) = bytes.get(i + 1) else {
                    break;
                };
                // Multi-character escape payloads (`\x41`, `\u{...}`, `\p{...}`,
                // `\Q...\E`): bail out conservatively so payload characters are
                // never misread as literal atoms.
                if matches!(next, b'x' | b'u' | b'U' | b'p' | b'P' | b'Q') {
                    return None;
                }
                if depth == 0 {
                    let is_escaped_lit = next < 0x80 && !next.is_ascii_alphanumeric();
                    if is_escaped_lit && !is_optional_quantifier(i + 2) {
                        run.push(next);
                        if is_repeat_quantifier(i + 2) {
                            flush(&mut run, &mut best);
                        }
                    } else {
                        flush(&mut run, &mut best);
                    }
                }
                i += 2;
            }
            b'{' => {
                if depth == 0 {
                    flush(&mut run, &mut best);
                }
                if let Some((close, _)) = parse_brace_quantifier(i) {
                    i = close + 1;
                } else {
                    // Non-quantifier `{` is a literal character; advance by 1
                    // so subsequent `|` or `(?i)` are still scanned.
                    i += 1;
                }
            }
            b'^' | b'$' | b'.' | b'*' | b'+' | b'?' | b'}' => {
                if depth == 0 {
                    flush(&mut run, &mut best);
                }
                i += 1;
            }
            _ => {
                if depth == 0 {
                    if b < 0x80 && !is_optional_quantifier(i + 1) {
                        run.push(b);
                        if is_repeat_quantifier(i + 1) {
                            flush(&mut run, &mut best);
                        }
                    } else {
                        flush(&mut run, &mut best);
                    }
                }
                i += 1;
            }
        }
    }
    flush(&mut run, &mut best);
    (best.len() >= 2).then(|| memchr::memmem::Finder::new(&best).into_owned())
}
