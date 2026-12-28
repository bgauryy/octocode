//! Graph lookups: node keys and JSON, reference resolution, neighbors and
//! re-export users; plus the edge filter a walk follows.
use super::*;

/// The fields of a declaration's written signature.
const SIGNATURE: [&str; 2] = ["params", "returns"];

/// `path` (a snapshot key, `..` for a config file above the scope) named from
/// the directory `root` names, lexically: `app` and `../package.json` are
/// `package.json`. An absolute `path` names itself.
fn join(root: &str, path: &str) -> String {
    if path.starts_with('/') {
        return path.to_owned();
    }
    let mut parts: Vec<&str> = root
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    let joined = parts.join("/");
    match (root.starts_with('/'), joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_owned(),
        (false, false) => joined,
    }
}

/// Answer fields whose values name nodes, directories or findings (a key,
/// a list of keys, or rows): the ones that name a snapshot file or directory
/// are restated from the workspace ([`Graph::rebase_paths`]).
const REFERENCE_FIELDS: [&str; 17] = [
    "id",
    "parent",
    "suggestions",
    "changed",
    "subject",
    "from",
    "to",
    "target",
    "members",
    "dirs",
    "nodes",
    "rows",
    "files",
    "reachedFrom",
    "affectedEntrypoints",
    "testsToRun",
    "around",
];

/// Answer fields whose values are `path:line` mentions (a list, or lists
/// keyed by export name), text file paths the mention scan could not read
/// (`unread`) or the config file that seeded an impact row (`config`): each
/// path is a file's, restated from the workspace whether or not the
/// snapshot holds it (a README, a script, a manifest).
const MENTION_FIELDS: [&str; 5] = [
    "mentionedIn",
    "computedPrefixIn",
    "textMentions",
    "unread",
    "config",
];

/// Each `path:line` mention under `value` with its path restated from the
/// workspace.
fn rebase_mentions(value: &mut Value, root: &str) {
    match value {
        Value::String(mention) => {
            let (path, line) = mention
                .rsplit_once(':')
                .filter(|(_, line)| !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()))
                .map_or((mention.as_str(), None), |(path, line)| (path, Some(line)));
            let path = join(root, path);
            *mention = match line {
                Some(line) => format!("{path}:{line}"),
                None => path,
            };
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| rebase_mentions(item, root)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|item| rebase_mentions(item, root)),
        _ => {}
    }
}

impl Graph {
    pub(super) fn node_record(
        &self,
        id: u32,
        cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    ) -> Result<super::super::format::NodeRec, GraphOutput> {
        if let Some(reader) = &self.selective
            && reader.borrow().is_point()
        {
            reader
                .borrow_mut()
                .node(id, &self.t, cancel)
                .map_err(|message| *decode_failure(message, &self.manifest, cancel))
        } else {
            Ok(self.t.nodes[id as usize])
        }
    }

    fn declaration(
        &self,
        id: u32,
        cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    ) -> Result<Option<super::super::format::DeclarationRec>, GraphOutput> {
        if let Some(reader) = &self.selective {
            reader
                .borrow_mut()
                .declaration(id, &self.t, cancel)
                .map_err(|message| *decode_failure(message, &self.manifest, cancel))
        } else {
            Ok(self
                .t
                .declarations
                .binary_search_by_key(&id, |d| d.node)
                .ok()
                .map(|index| self.t.declarations[index]))
        }
    }

    /// A declaration's parameter list and return type as written, when its
    /// declaration states them: its signature without its body.
    pub(super) fn signature(
        &self,
        id: u32,
        cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    ) -> Result<(Option<String>, Option<String>), GraphOutput> {
        let Some(decl) = self.declaration(id, cancel)? else {
            return Ok((None, None));
        };
        let text = |field: u32| (field != NONE).then(|| self.t.str(field).to_owned());
        Ok((text(decl.params), text(decl.returns)))
    }

    pub(super) fn key(&self, id: u32) -> &str {
        self.t.str(self.t.nodes[id as usize].key)
    }

    /// `a`'s key against `b`'s, as the key strings order: a snapshot's
    /// string ids order its record keys as the strings do (the reader
    /// refuses a dictionary out of order), so the ids compare, not the text.
    pub(super) fn key_order(&self, a: u32, b: u32) -> std::cmp::Ordering {
        self.t.nodes[a as usize]
            .key
            .cmp(&self.t.nodes[b as usize].key)
    }

    /// Whether `key` (a file, directory or symbol key) lies in the requested
    /// scope: always without one, else at or below its directory.
    pub(super) fn key_in_scope(&self, key: &str) -> bool {
        let Some(prefix) = &self.scope_prefix else {
            return true;
        };
        let path = key.split_once('#').map_or(key, |(file, _)| file);
        path.strip_prefix(prefix.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    /// The node and edge counts of the requested scope, in the manifest's
    /// `counts` shape: its nodes, and the edges that start in it.
    pub(super) fn scoped_counts(&self) -> Value {
        let mut by_node = BTreeMap::<&str, u64>::new();
        let mut by_edge = BTreeMap::<&str, u64>::new();
        let (mut nodes, mut edges) = (0_u64, 0_u64);
        for id in self.t.node_ids().filter(|id| self.in_scope(*id)) {
            nodes += 1;
            *by_node
                .entry(self.t.nodes[id as usize].kind.as_str())
                .or_default() += 1;
            for edge in self.t.out(id) {
                edges += 1;
                *by_edge.entry(edge.kind.as_str()).or_default() += 1;
            }
        }
        json!({"nodes": nodes, "edges": edges, "nodesByKind": by_node, "edgesByKind": by_edge})
    }

    /// Whether node `id` lies in the requested scope: its file does. A
    /// package belongs to no directory, so a scoped answer leaves it out.
    pub(super) fn in_scope(&self, id: u32) -> bool {
        self.scope_prefix.is_none()
            || (self.t.nodes[id as usize].kind != NodeKind::Package
                && Some(self.file_of(id))
                    .is_some_and(|file| file != NONE && self.key_in_scope(self.key(file))))
    }

    /// The file a node lies in: a symbol's file; a file or package itself.
    pub(super) fn file_of(&self, id: u32) -> u32 {
        let node = &self.t.nodes[id as usize];
        match node.kind {
            NodeKind::Symbol => node.file,
            NodeKind::File | NodeKind::Package => id,
        }
    }

    /// The module a node belongs to: the root-relative directory of its file
    /// (`.` for the root); a package is its own module.
    pub(super) fn module(&self, id: u32) -> &str {
        if self.t.nodes[id as usize].kind == NodeKind::Package {
            return self.key(id);
        }
        self.key(self.file_of(id))
            .rsplit_once('/')
            .map_or(".", |(dir, _)| dir)
    }

    pub(super) fn node_json(
        &self,
        id: u32,
        cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    ) -> Result<Map<String, Value>, GraphOutput> {
        let node = self.node_record(id, cancel)?;
        let mut out = Map::new();
        out.insert("id".into(), json!(self.key(id)));
        out.insert("kind".into(), json!(node.kind.as_str()));
        let detail = self.t.str(node.detail);
        match node.kind {
            NodeKind::File => {
                if !detail.is_empty() {
                    out.insert("language".into(), json!(detail));
                }
                let roles = super::super::super::classify::role_names(node.flags);
                if !roles.is_empty() {
                    out.insert("roles".into(), json!(roles));
                }
            }
            NodeKind::Symbol => {
                // A point answer's keys come from lookup entries: the file's
                // is checked against its node record before it is rendered.
                let file_record = self.node_record(node.file, cancel)?;
                if let Some(decl) = self.declaration(id, cancel)? {
                    let file = self.key(node.file);
                    let digest = self.t.str(decl.source_digest);
                    if let Ok(identity) =
                        serde_json::from_str::<Value>(self.t.str(decl.test_identity))
                        && !identity.is_null()
                    {
                        out.insert("testIdentity".into(), identity);
                    }
                    // A file a read hides any of states no byte provenance
                    // ([`Graph::shows_provenance`]): its line places the row.
                    let shown = Self::shows_provenance(&file_record);
                    if shown {
                        out.insert("occurrenceId".into(), json!(self.t.str(decl.occurrence)));
                        out.insert("sourceDigest".into(), json!(digest));
                    }
                    if shown && decl.source_start != NONE {
                        out.insert(
                            "sourceRange".into(),
                            sources::range(octocode_engine::text::analysis::ByteRange::new(
                                decl.source_start,
                                decl.source_end,
                            ))?,
                        );
                        out.insert(
                            "sourceOrigin".into(),
                            self.project_origin(decl.source_origin, file, digest, cancel)?
                                .value,
                        );
                    }
                    if shown && decl.selection_start != NONE {
                        out.insert(
                            "selectionByteRange".into(),
                            sources::range(octocode_engine::text::analysis::ByteRange::new(
                                decl.selection_start,
                                decl.selection_end,
                            ))?,
                        );
                        out.insert(
                            "selectionOrigin".into(),
                            self.project_origin(decl.selection_origin, file, digest, cancel)?
                                .value,
                        );
                    }
                    if let Ok(assessment) = serde_json::from_str(self.t.str(decl.assessment)) {
                        out.insert("parseAssessment".into(), assessment);
                    }
                    // The signature as written: what a search by type reads.
                    for (field, text) in SIGNATURE.into_iter().zip([decl.params, decl.returns]) {
                        if text != NONE {
                            out.insert(field.into(), json!(self.t.str(text)));
                        }
                    }
                }
                out.insert("symbolName".into(), json!(self.t.str(node.name)));
                // A symbol's kind is its declaration's (function, class, …).
                out.insert("kind".into(), json!(detail));
                out.insert("path".into(), json!(self.key(node.file)));
                out.insert("line".into(), json!(node.line));
                if node.end_line != node.line {
                    out.insert("endLine".into(), json!(node.end_line));
                }
                if node.flags & FLAG_EXPORTED != 0 {
                    out.insert("exported".into(), json!(true));
                }
                if node.flags & super::super::format::FLAG_TEST != 0 {
                    out.insert("test".into(), json!(true));
                }
            }
            NodeKind::Package => {
                out.insert("ecosystem".into(), json!(detail));
            }
        }
        Ok(out)
    }

    /// [`Self::node_json`] for a row or target of a relation walk: which node,
    /// not what it declares (`node`, `symbols` and `find` state that).
    pub(super) fn relation_json(
        &self,
        id: u32,
        cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    ) -> Result<Map<String, Value>, GraphOutput> {
        let mut out = self.node_json(id, cancel)?;
        for field in SIGNATURE {
            out.shift_remove(field);
        }
        Ok(out)
    }

    pub(super) fn edge_fields(&self, out: &mut Map<String, Value>, edge: &EdgeRec) {
        out.insert("edge".into(), json!(edge.kind.as_str()));
        let via = self.t.str(edge.detail);
        if !via.is_empty() && edge.kind != EdgeKind::Contains {
            out.insert("via".into(), json!(via));
        }
        if edge.line != NONE {
            out.insert("edgeLine".into(), json!(edge.line));
        }
        if edge.kind.is_binding() {
            out.insert("confidence".into(), json!(edge.confidence.as_str()));
        }
        if edge.test {
            out.insert("test".into(), json!(true));
        }
    }

    /// The lspSearch call that checks a symbol semantically, where graph
    /// rows are syntax candidates: `operation` at the symbol's file, name
    /// and declaration line, the path named as answers name it (from the
    /// workspace, or absolute outside it). `None` for a file or package.
    pub(super) fn lsp_check(
        &self,
        id: u32,
        operation: &str,
        cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    ) -> Result<Option<Value>, GraphOutput> {
        let node = self.node_record(id, cancel)?;
        if node.kind != NodeKind::Symbol || node.file == NONE || node.line == NONE {
            return Ok(None);
        }
        let row = json!({
            "operation": operation,
            "path": join(&self.shown_root(), self.key(node.file)),
            "symbolName": self.text(node.name, cancel)?,
            "line": node.line,
        });
        Ok(Some(
            octocode_runtime_base::response::result::Continuation::related(
                octocode_runtime_base::id::ToolId::LspSearch,
                row,
            )
            .build(),
        ))
    }

    /// The scope named relative to the workspace, as graphBuild states it;
    /// absolute when it lies outside the workspace.
    pub(super) fn shown_root(&self) -> String {
        let root = self.manifest["root"].as_str().unwrap_or_default();
        self.manifest["workspace"]
            .as_str()
            .and_then(|workspace| Path::new(root).strip_prefix(workspace).ok())
            .map(|relative| match relative.as_os_str().is_empty() {
                true => ".".to_owned(),
                false => octocode_engine::text::slash_path(relative),
            })
            .unwrap_or_else(|| root.to_owned())
    }

    /// States every file reference of an answer from the workspace root, as
    /// every local tool names a file: the snapshot keys files from its own
    /// root. Each `path`, and each reference field ([`REFERENCE_FIELDS`])
    /// that names a snapshot file or directory, is restated, and so is the
    /// file a symbol id (`file#name`) starts with: one answer names every
    /// node from one root. A package's `pkg:` key and finding ids stay as
    /// they are; a target reads either spelling. A snapshot outside the
    /// workspace keeps its own keys, named from the `graph.root` its answers
    /// state ([`Self::summary`]). Calls (`next`, `related`, `reingest`)
    /// carry absolute paths.
    pub(super) fn rebase_paths(&self, value: &mut Value) {
        let root = self.shown_root();
        if root != "." && !Path::new(&root).is_absolute() {
            self.rebase(value, &root);
        }
    }

    fn rebase(&self, value: &mut Value, root: &str) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(|item| self.rebase(item, root)),
            Value::Object(object) => {
                for (key, item) in object.iter_mut() {
                    match (key.as_str(), item) {
                        ("path", Value::String(path)) => *path = join(root, path),
                        ("next" | "related" | "reingest" | "graph", _) => {}
                        (key, item) if REFERENCE_FIELDS.contains(&key) => {
                            self.rebase_reference(item, root);
                        }
                        (key, item) if MENTION_FIELDS.contains(&key) => rebase_mentions(item, root),
                        (_, item) => self.rebase(item, root),
                    }
                }
            }
            _ => {}
        }
    }

    /// A reference field's value: a key, a list of keys, or an object (a
    /// node, a hop) whose own fields say what they hold.
    fn rebase_reference(&self, value: &mut Value, root: &str) {
        match value {
            Value::String(key) => {
                if let Some(rebased) = self.rebased_key(key, root) {
                    *key = rebased;
                }
            }
            Value::Array(items) => items
                .iter_mut()
                .for_each(|item| self.rebase_reference(item, root)),
            Value::Object(_) => self.rebase(value, root),
            _ => {}
        }
    }

    /// Node key `key` as answers name it ([`Self::rebase_paths`]): a file or
    /// directory, or a symbol id's file, from the workspace root. A call
    /// built from a key names it this way, as the rows beside it do.
    pub(super) fn shown_key(&self, key: &str) -> String {
        let root = self.shown_root();
        if root == "." || Path::new(&root).is_absolute() {
            return key.to_owned();
        }
        self.rebased_key(key, &root)
            .unwrap_or_else(|| key.to_owned())
    }

    /// `key` named from `root`, when it names a file, a directory or a
    /// symbol of a file; `None` for any other value.
    fn rebased_key(&self, key: &str, root: &str) -> Option<String> {
        if self.names_path(key) {
            return Some(join(root, key));
        }
        self.symbol_file(key)
            .map(|(file, name)| format!("{}{name}", join(root, file)))
    }

    /// Symbol id `key` (`file#name`) split into the file key it starts with
    /// and the rest, `#` included; `None` for any other key. Read from the
    /// keys alone, as a point lookup holds them.
    fn symbol_file<'k>(&self, key: &'k str) -> Option<(&'k str, &'k str)> {
        let is = |key: &str, kind: NodeKind| {
            self.t
                .by_key(key)
                .is_some_and(|id| self.t.nodes[id as usize].kind == kind)
        };
        if !is(key, NodeKind::Symbol) {
            return None;
        }
        key.match_indices('#')
            .filter_map(|(at, _)| Some((key.get(..at)?, key.get(at..)?)))
            .find(|(file, _)| is(file, NodeKind::File))
    }

    /// Whether `key` names a snapshot file, or a directory holding one (a
    /// module; `.` is the root): a path, not an opaque id.
    fn names_path(&self, key: &str) -> bool {
        if key == "." {
            return true;
        }
        if let Some(id) = self.t.by_key(key) {
            return self.t.nodes[id as usize].kind == NodeKind::File;
        }
        let prefix = format!("{}/", key.trim_end_matches('/'));
        let keys = &self.t.key_index;
        let at = keys.partition_point(|id| self.key(*id) < prefix.as_str());
        keys.get(at)
            .is_some_and(|id| self.key(*id).starts_with(&prefix))
    }

    /// The snapshot every answer names, and, outside the workspace, the
    /// root its paths and keys are named from. Files the scan skipped as
    /// unreadable or oversized leave every answer partial: `partialReasons`
    /// names the cut. A snapshot bound is no cut: a build past one is
    /// refused, never published.
    pub(super) fn summary(&self) -> Value {
        let mut out = json!({"id": self.id});
        let root = self.shown_root();
        if Path::new(&root).is_absolute() {
            out["root"] = json!(root);
        }
        // The reason states the cut; no boolean repeats it.
        if self.manifest["scan"]["filesSkipped"].as_u64().unwrap_or(0) > 0 {
            out["partialReasons"] = json!([
                octocode_runtime_base::response::paging::PartialReason::FilesSkipped.to_string()
            ]);
        }
        out
    }

    /// Node ids whose lowercase name equals `lower`, via the sorted name index.
    pub(super) fn name_range<'a>(&'a self, lower: &'a str) -> impl Iterator<Item = u32> + 'a {
        let lowered = |id: u32| self.t.str(self.t.nodes[id as usize].name).to_lowercase();
        let start = self
            .t
            .name_index
            .partition_point(|id| lowered(*id).as_str() < lower);
        self.t.name_index[start..]
            .iter()
            .copied()
            .take_while(move |id| lowered(*id) == lower)
    }

    pub(super) fn neighbors<'a>(
        &'a self,
        node: u32,
        direction: Direction,
        filter: &'a EdgeFilter,
    ) -> impl Iterator<Item = (u32, &'a EdgeRec)> + 'a {
        let out = (direction != Direction::In)
            .then(|| self.t.out(node).iter().map(|edge| (edge.dst, edge)))
            .into_iter()
            .flatten();
        let incoming = (direction != Direction::Out)
            .then(|| self.t.incoming(node).map(|edge| (edge.src, edge)))
            .into_iter()
            .flatten();
        out.chain(incoming).filter(|(_, edge)| filter.admits(edge))
    }
}

impl Graph {
    /// The stored edges that join the same two nodes with the same kind as
    /// `edge` and that `filter` admits: the snapshot keeps one per detail
    /// (`import { type T, v }` is a `type-import` and a `static-import`).
    fn parallel<'a>(
        &'a self,
        edge: &'a EdgeRec,
        filter: &'a EdgeFilter,
    ) -> impl Iterator<Item = &'a EdgeRec> + 'a {
        self.t
            .out(edge.src)
            .iter()
            .filter(move |other| other.dst == edge.dst && other.kind == edge.kind)
            .filter(move |other| filter.admits(other))
    }

    /// The edge that states the connection `edge` belongs to: the strongest
    /// of its parallel edges ([`crate::ast_graph::edges::strength`]), then
    /// the surest binding, so the order the edges are stored or walked in
    /// never decides the kind or the confidence an answer names. `edge`
    /// itself when none is stronger.
    pub(super) fn strongest<'a>(
        &'a self,
        edge: &'a EdgeRec,
        filter: &'a EdgeFilter,
    ) -> &'a EdgeRec {
        let strength = |e: &EdgeRec| {
            (
                crate::ast_graph::edges::strength(self.t.str(e.detail)),
                e.confidence,
            )
        };
        self.parallel(edge, filter)
            .filter(|other| strength(other) < strength(edge))
            .min_by_key(|other| strength(other))
            .unwrap_or(edge)
    }

    /// The source occurrences behind the whole connection `edge` belongs
    /// to: every parallel edge's, so the count is the witnesses an agent
    /// can list for the two nodes.
    pub(super) fn connection_sites(
        &self,
        edge: &EdgeRec,
        filter: &EdgeFilter,
        cancel: &dyn octocode_runtime_base::execution::cancel::CancellationCheck,
    ) -> Result<u64, GraphOutput> {
        let sites = self.sites(cancel)?;
        let mut total = 0;
        let mut counted = false;
        for other in self.parallel(edge, filter) {
            counted |= other == edge;
            total += sites.behind(other, filter.tests);
        }
        // An edge the walk reached outside the stored out-edges of its
        // source (a re-export hop) counts as itself.
        Ok(if counted {
            total
        } else {
            sites.behind(edge, filter.tests)
        })
    }

    /// The files that use an export of `file` through a re-exporting
    /// module: `uses` edges resolved through a re-export into a symbol
    /// `file` declares, from another file.
    pub(super) fn reexport_users(&self, file: u32) -> impl Iterator<Item = (u32, &EdgeRec)> + '_ {
        contained_symbols(self, file)
            .into_iter()
            .flat_map(move |symbol| {
                self.t
                    .incoming(symbol)
                    .filter(move |edge| {
                        edge.kind == EdgeKind::Uses
                            && self.t.str(edge.detail) == "reexport"
                            && edge.src != file
                            && self.t.nodes[edge.src as usize].kind == NodeKind::File
                    })
                    .map(|edge| (edge.src, edge))
            })
    }
}

pub(super) struct EdgeFilter {
    pub(super) kinds: Vec<EdgeKind>,
    pub(super) weakest: Confidence,
    /// Admit test edges: traversals do; the production rankings (`hubs`,
    /// `cycles`, `stats`) do not.
    pub(super) tests: bool,
}

impl EdgeFilter {
    pub(super) fn admits(&self, edge: &EdgeRec) -> bool {
        self.admits_kind(edge) && !self.below_confidence(edge)
    }

    /// Admits the edge's kind and test role, whatever its confidence.
    pub(super) fn admits_kind(&self, edge: &EdgeRec) -> bool {
        self.kinds.contains(&edge.kind) && (self.tests || !edge.test)
    }

    /// A name-bound edge ([`EdgeKind::is_binding`]) weaker than the
    /// filter's confidence.
    pub(super) fn below_confidence(&self, edge: &EdgeRec) -> bool {
        edge.kind.is_binding() && edge.confidence > self.weakest
    }

    /// Whether the filter follows a name-bound edge kind, whose answers
    /// state the confidence they applied.
    pub(super) fn binds(&self) -> bool {
        self.kinds.iter().any(|kind| kind.is_binding())
    }

    /// The same filter over production edges only.
    pub(super) fn production(mut self) -> Self {
        self.tests = false;
        self
    }
}

#[cfg(test)]
mod join_tests;
