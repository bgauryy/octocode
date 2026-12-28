//! The syntax rung's call and type hierarchies: walked by name from the anchor
//! declaration, `depth` levels, each node expanded once, one level of a
//! node's relations read from the tree-sitter facts of the files that spell it.
use super::hierarchy::{self, Found};
use super::*;
use crate::lsp_search::walk::{
    Expansion, HierarchyEdge, call_items_payload, public_edge, scope_callers,
};
use std::collections::HashSet;

/// Declarations an unresolved import line offers a call on; the rest are
/// counted in its reason.
const LISTED_DECLARATIONS: usize = 5;

impl Request<'_, '_> {
    /// A call or type hierarchy walked by name, `depth` levels from the
    /// anchor declaration, each node expanded once.
    pub(super) async fn hierarchy(&self, site: &Site, op: Op, name: &str) -> Result<Value, Exit> {
        let expansion = match op {
            Op::Callers => Expansion::IncomingCalls,
            Op::Callees => Expansion::OutgoingCalls,
            Op::Supertypes => Expansion::Supertypes,
            _ => Expansion::Subtypes,
        };
        let mut resolved = None;
        let root = match hierarchy::anchor_declaration(&site.file, name, site.line) {
            Some(root) => root,
            None => match self.resolve_by_name(site, name).await? {
                Ok((declaration, note)) => {
                    resolved = Some(note);
                    declaration
                }
                Err(row) => return Ok(row),
            },
        };
        let mut frontier = vec![root];
        let mut seen = frontier.iter().map(Found::key).collect::<HashSet<_>>();
        let mut edges = Vec::new();
        for level in 1..=lsp_search_query::depth(self.query).unwrap_or(1).max(1) {
            let mut next = Vec::new();
            for parent in std::mem::take(&mut frontier) {
                for (found, sites) in self.expand(site, expansion, &parent).await? {
                    if seen.insert(found.key()) {
                        next.push(found.clone());
                    }
                    edges.push(HierarchyEdge {
                        node: found.node,
                        parent: Some(parent.node.clone()),
                        level,
                        sites,
                    });
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        let mut items = edges
            .iter()
            .map(|edge| public_edge(expansion, edge, None))
            .collect::<Vec<_>>();
        let mut row = if expansion.is_call() {
            let excluded = scope_callers(self.query, self.paths, &mut items);
            let mut row = call_items_payload(self.query, &items, None, self.budget, self.paths);
            crate::lsp_search::test_scope::disclose(&mut row, excluded);
            row
        } else {
            items_payload(self.query, op.name(), json!(items), self.budget)
        };
        octocode_runtime_base::response::paging::push_warnings(&mut row, resolved);
        Ok(row)
    }

    /// The declaration a line that holds no declaration of `name` stands
    /// for: an import or re-export line, or a use. The files that spell the
    /// name hold one declaration of it (the root, with the warning saying so),
    /// or the row says why none was chosen and offers the call on each
    /// declaration found.
    async fn resolve_by_name(
        &self,
        site: &Site,
        name: &str,
    ) -> Result<Result<(Found, String), Value>, Exit> {
        let line = site.line as usize + 1;
        let path = &site.file.path;
        let source = crate::lsp_search::source::Source::new(site.file.content.clone());
        let is_import = crate::lsp_search::ops::is_import_site(path, &source, line);
        let what = if is_import {
            format!("imports or re-exports `{name}`")
        } else {
            format!("holds no declaration of `{name}`")
        };
        let mut declarations = self.declarations(site, name).await?;
        declarations.sort_by_key(Found::key);
        let at = |found: &Found| {
            let start = found.node["selectionRange"]["start"]["line"]
                .as_u64()
                .unwrap_or_default()
                + 1;
            (found.path.clone(), start)
        };
        if let [only] = declarations.as_slice() {
            let (declared, start) = at(only);
            let note = format!(
                "Line {line} of {path} {what}; resolved by name to its only declaration, {declared}:{start} (tree-sitter, unverified)."
            );
            return Ok(Ok((only.clone(), note)));
        }
        let operation = lsp_search_query::operation(self.query);
        let reason = if declarations.is_empty() {
            format!(
                "Line {line} of {path} {what}, and no file that spells it declares it, so {operation} was not asked from here: this is not proof that nothing is related."
            )
        } else {
            format!(
                "Line {line} of {path} {what}, and {} declarations share the name, so {operation} was not asked from here: ask from the declaration meant.",
                declarations.len()
            )
        };
        let mut row = failure::empty(self.query, "noLocations", Some(&reason), false);
        for found in declarations.iter().take(LISTED_DECLARATIONS) {
            let (declared, start) = at(found);
            if let Ok(lead) = lsp_search_query::edited(
                self.query,
                &json!({"path": declared, "line": start, "occurrence": null}),
            ) {
                octocode_runtime_base::response::result::attach_related(
                    &mut row,
                    octocode_runtime_base::response::result::Continuation::related_query(lead)
                        .required()
                        .build(),
                );
            }
        }
        Ok(Err(row))
    }

    /// One level of `parent`'s hierarchy: each related declaration and the
    /// call sites between them (none for a type relation).
    async fn expand(
        &self,
        site: &Site,
        expansion: Expansion,
        parent: &Found,
    ) -> Result<Vec<(Found, Vec<Value>)>, Exit> {
        let name = parent.name().to_owned();
        match expansion {
            Expansion::IncomingCalls => {
                let files = self.spelling(site, &name).await?;
                let names = BTreeSet::from([name]);
                let calls = self
                    .blocking(move |stopped| hierarchy::incoming(&files, &names, stopped))
                    .await?;
                Ok(calls
                    .into_iter()
                    .map(|(_, caller, sites)| (caller, sites))
                    .collect())
            }
            Expansion::OutgoingCalls => {
                let (path, id) = parent.key();
                let calls = self
                    .blocking(move |_| hierarchy::outgoing(&path, &id))
                    .await?;
                let mut out = Vec::new();
                for (callee, sites) in calls {
                    for found in self.declarations(site, &callee).await? {
                        out.push((found, sites.clone()));
                    }
                }
                Ok(out)
            }
            Expansion::Supertypes => {
                let (path, id) = parent.key();
                let bases = self.blocking(move |_| hierarchy::bases(&path, &id)).await?;
                let mut out = Vec::new();
                for base in bases {
                    for found in self.declarations(site, &base).await? {
                        out.push((found, Vec::new()));
                    }
                }
                Ok(out)
            }
            Expansion::Subtypes => {
                let files = self.spelling(site, &name).await?;
                let found = self
                    .blocking(move |stopped| {
                        hierarchy::declarations_at(
                            &heritage::scan_subtypes(&files, &name, stopped).0,
                        )
                    })
                    .await?;
                Ok(found.into_iter().map(|found| (found, Vec::new())).collect())
            }
        }
    }

    /// The declarations named `name` in the files of the scope that spell it.
    async fn declarations(&self, site: &Site, name: &str) -> Result<Vec<Found>, Exit> {
        let files = self.spelling(site, name).await?;
        let name = name.to_owned();
        self.blocking(move |stopped| hierarchy::named(&files, &name, stopped))
            .await
    }
}
