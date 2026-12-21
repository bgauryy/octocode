//! The edge families the projector adds between nodes: contains, imports,
//! uses and calls.
use super::*;
use crate::ast_graph::store::scip::{ScipDecl, ScipIndex, ScipInput};
use crate::ast_graph::types::RustPathUse;

impl<'a> Projector<'a> {
    /// contains: file → top-level symbol, symbol → member.
    pub(super) fn contains_edges(&mut self) {
        let owned = (0..=u32::MAX)
            .zip(&self.nodes)
            .filter(|(_, node)| node.kind == NodeKind::Symbol)
            .map(|(id, node)| {
                let owner = if node.parent == NONE {
                    node.file
                } else {
                    node.parent
                };
                (owner, id, node.line)
            })
            .collect::<Vec<_>>();
        for (owner, id, line) in owned {
            self.push(
                owner,
                id,
                EdgeKind::Contains,
                Confidence::High,
                "declares",
                line,
            );
        }
    }

    /// Relative imports that land on an unparsed file: linked instead of
    /// reported as a resolution failure.
    pub(super) fn unparsed_links(&self) -> UnparsedLinks<'a> {
        let mut links = Vec::new();
        let mut relinked = BTreeSet::new();
        if self.unparsed.is_empty() {
            return (links, relinked);
        }
        for (file, facts) in &self.built.facts {
            let Some(&src) = self.file_nodes.get(file.as_str()) else {
                continue;
            };
            for import in facts
                .imports
                .iter()
                .filter(|i| i.target.is_none() && !i.external)
            {
                if let Some(target) = unparsed_target(file, &import.specifier, &self.unparsed)
                    && let Some(&dst) = self.file_nodes.get(target)
                {
                    links.push((src, dst, import.line));
                    relinked.insert((file.as_str(), import.line));
                }
            }
        }
        (links, relinked)
    }

    /// imports: linked file edges (one per relation) and external packages.
    pub(super) fn import_edges(
        &mut self,
        externals: &[External],
        package_nodes: &BTreeMap<String, u32>,
    ) {
        let mut externals_by_file = HashMap::<&str, Vec<&External>>::default();
        for external in externals {
            externals_by_file
                .entry(external.file)
                .or_default()
                .push(external);
        }
        let built = self.built;
        for file in built.nodes.keys() {
            let Some(&src) = self.file_nodes.get(file.as_str()) else {
                continue;
            };
            if let Some(facts) = built.facts.get(file) {
                self.file_import_edges(&facts.file_edges, src);
            }
            for external in externals_by_file.get(file.as_str()).into_iter().flatten() {
                if let Some(&dst) = package_nodes.get(external.name.as_str()) {
                    self.push(
                        src,
                        dst,
                        EdgeKind::Imports,
                        Confidence::High,
                        external.declared,
                        external.line,
                    );
                    // The edge's detail is how the package is declared; its
                    // witness keeps how the import loads.
                    let kind = self.strings.id(external.kind);
                    if let Some(witness) = self.witnesses.last_mut() {
                        witness.import_kind = kind;
                    }
                }
            }
        }
    }

    pub(super) fn file_import_edges(&mut self, edges: &[(String, String, u32)], src: u32) {
        for (target, kind, line) in edges {
            let Some(&dst) = self.file_nodes.get(target.as_str()) else {
                continue;
            };
            let line = if *line == 0 { NONE } else { *line };
            // `mod child;` declares a submodule: containment, not a
            // dependency (it would fold every module tree into a cycle).
            let (edge_kind, detail) = if crate::ast_graph::edges::load(kind) == Load::ModuleTree {
                (EdgeKind::Contains, MODULE_DETAIL)
            } else {
                (EdgeKind::Imports, kind.as_str())
            };
            self.push(src, dst, edge_kind, Confidence::High, detail, line);
        }
    }

    /// uses: named imports resolved (through re-exports) to the exported
    /// declaration; namespace imports mark the whole target file as used.
    pub(super) fn use_edges(&mut self, resolver: &ExportResolver) {
        let built = self.built;
        for (file, facts) in &built.facts {
            let Some(&src) = self.file_nodes.get(file.as_str()) else {
                continue;
            };
            let commonjs = facts.commonjs.iter().map(|binding| &binding.import);
            for import in facts.imports.iter().chain(commonjs) {
                let Some(target) = &import.target else {
                    continue;
                };
                let name = import.imported_name.as_str();
                if name.is_empty() {
                    continue;
                }
                if name == "*" {
                    if let Some(&dst) = self.file_nodes.get(target.as_str()) {
                        self.push(
                            src,
                            dst,
                            EdgeKind::Uses,
                            Confidence::High,
                            "namespace",
                            import.line,
                        );
                    }
                    continue;
                }
                let (mut found, mut hopped) = resolver.exported(target, name);
                // Node interop, as calls resolve it: an ESM default import of
                // a CommonJS module uses its `module.exports` value.
                if name == "default" && found.is_empty() {
                    (found, hopped) =
                        resolver.exported(target, octocode_engine::graph::COMMONJS_WHOLE_EXPORT);
                }
                let confidence = confidence_for(&found, Confidence::High);
                for dst in found {
                    self.push(
                        src,
                        dst,
                        EdgeKind::Uses,
                        confidence,
                        if hopped { "reexport" } else { "import" },
                        import.line,
                    );
                }
            }
            // A Rust value path (`.map(m::f)`, a path in a `macro_rules!`
            // body) uses the item it names, as a call of it would; one that
            // reaches it through a re-export uses the re-export, as a `use`
            // of it would.
            for RustPathUse {
                module: target,
                item: name,
                line,
                reexport_only,
            } in &facts.rust_path_uses
            {
                let (exported, hopped) = resolver.exported(target, name);
                if *reexport_only && !hopped {
                    continue;
                }
                let (found, detail) = if exported.is_empty() {
                    (resolver.exported_or_declared(target, name), "path")
                } else {
                    (exported, if hopped { "reexport" } else { "path" })
                };
                let confidence = confidence_for(&found, Confidence::High);
                for dst in found {
                    self.push(src, dst, EdgeKind::Uses, confidence, detail, *line);
                }
            }
            self.reexported_name_edges(resolver, src, facts);
        }
    }

    /// One [`REEXPORTED_NAME`] edge per declaration a named re-export of
    /// `facts` resolves to, so what a file makes public is known per name.
    fn reexported_name_edges(&mut self, resolver: &ExportResolver, src: u32, facts: &FileFacts) {
        for reexport in &facts.reexports {
            let Some(target) = &reexport.target else {
                continue;
            };
            let (found, _) = resolver.exported(target, &reexport.imported_name);
            if found.is_empty() {
                // A namespace (`export * as ns`) or a name no scanned
                // declaration holds: the whole file stays public.
                if let Some(&dst) = self.file_nodes.get(target.as_str()) {
                    self.push(
                        src,
                        dst,
                        EdgeKind::Uses,
                        Confidence::High,
                        REEXPORTED_NAME,
                        reexport.line,
                    );
                }
                continue;
            }
            let confidence = confidence_for(&found, Confidence::High);
            for dst in found {
                self.push(
                    src,
                    dst,
                    EdgeKind::Uses,
                    confidence,
                    REEXPORTED_NAME,
                    reexport.line,
                );
            }
        }
    }

    /// The names Rust files bind repo macros to: each `macro_rules!` name,
    /// and the local name of a `use` or `pub use` of one (`use my_ready as
    /// ready`), which a glob import carries to other files.
    fn rust_macro_names(&self) -> HashSet<&str> {
        let rust = || {
            self.built
                .facts
                .iter()
                .filter(|(file, _)| self.lang(file) == "rust")
                .map(|(_, facts)| facts)
        };
        let declared = rust()
            .flat_map(|facts| &facts.declarations)
            .filter(|declaration| declaration.kind == "macro")
            .map(|declaration| declaration.name.as_str())
            .collect::<HashSet<_>>();
        let aliases = rust().flat_map(|facts| {
            let imports = facts
                .imports
                .iter()
                .filter(|import| declared.contains(import.imported_name.as_str()))
                .filter_map(|import| import.local_name.as_deref());
            let reexports = facts
                .reexports
                .iter()
                .filter(|reexport| declared.contains(reexport.imported_name.as_str()))
                .map(|reexport| reexport.local_name.as_str());
            imports.chain(reexports)
        });
        aliases.chain(declared.iter().copied()).collect()
    }

    /// calls and inherits: syntax call sites and base-type clauses linked to
    /// declarations.
    /// Each Rust function's declared return types by declaration node (see
    /// [`Linker::return_types`]).
    fn return_types<'s>(&'s self, symbols: &Symbols) -> HashMap<u32, ReturnTypes<'s>> {
        let mut return_types = HashMap::default();
        for (file, facts) in &self.built.facts {
            let Some(index) = symbols.indexes.get(file.as_str()) else {
                continue;
            };
            for decl in &facts.declarations {
                if let Some(&id) = index.decl_nodes.get(decl.id.as_str())
                    && (decl.return_type.is_some()
                        || decl.try_type.is_some()
                        || !decl.return_elements.is_empty())
                {
                    return_types.insert(
                        id,
                        ReturnTypes {
                            returned: decl.return_type.as_deref(),
                            tried: decl.try_type.as_deref(),
                            elements: &decl.return_elements,
                            asynchronous: decl.asynchronous,
                        },
                    );
                }
            }
        }
        return_types
    }

    /// Data members of a function type by declaration node (see
    /// [`Linker::function_typed`]).
    fn function_typed(&self, symbols: &Symbols) -> HashSet<u32> {
        self.built
            .facts
            .iter()
            .filter_map(|(file, facts)| Some((symbols.indexes.get(file.as_str())?, facts)))
            .flat_map(|(index, facts)| {
                facts
                    .declarations
                    .iter()
                    .filter(|decl| decl.function_typed)
                    .filter_map(|decl| index.decl_nodes.get(decl.id.as_str()).copied())
            })
            .collect()
    }

    /// Written scopes by declaration node (see [`Linker::owners`]).
    fn owners<'s>(&'s self, symbols: &Symbols) -> HashMap<u32, &'s str> {
        self.built
            .facts
            .iter()
            .filter_map(|(file, facts)| Some((symbols.indexes.get(file.as_str())?, facts)))
            .flat_map(|(index, facts)| {
                facts.declarations.iter().filter_map(|decl| {
                    let owner = decl.owner.as_deref()?;
                    Some((*index.decl_nodes.get(decl.id.as_str())?, owner))
                })
            })
            .collect()
    }

    /// C-family nodes whose scope the parse does not settle (see
    /// [`Linker::unsettled`]). A function written at file or namespace scope
    /// with neither a return type nor a scope before its name is a macro's.
    fn unsettled(&self, symbols: &Symbols) -> HashSet<u32> {
        let files = self
            .built
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == DiagnosticCode::ParseRecovery)
            .filter_map(|diagnostic| self.file_nodes.get(diagnostic.file.as_str()).copied());
        let functions = self
            .built
            .facts
            .iter()
            .filter(|(file, _)| link_family(self.lang(file)) == "system")
            .filter_map(|(file, facts)| Some((symbols.indexes.get(file.as_str())?, facts)))
            .flat_map(|(index, facts)| {
                facts
                    .declarations
                    .iter()
                    .filter(|decl| {
                        decl.kind == "function" && decl.returns.is_none() && decl.owner.is_none()
                    })
                    .filter_map(|decl| index.decl_nodes.get(decl.id.as_str()).copied())
            });
        files.chain(functions).collect()
    }

    /// Binds each Rust file the SCIP index documents to its text and
    /// declarations, so the linker can map symbols to declaration nodes.
    fn bind_scip<'i>(&self, input: ScipInput<'i>, symbols: &Symbols) -> &'i ScipIndex {
        let ScipInput { index, text } = input;
        for (file, facts) in &self.built.facts {
            if self.lang(file) != "rust" || !index.has_document(file) {
                continue;
            }
            let (Some(source), Some(file_index)) = (text(file), symbols.indexes.get(file.as_str()))
            else {
                continue;
            };
            let decls = facts
                .declarations
                .iter()
                .filter_map(|decl| {
                    Some(ScipDecl {
                        node: file_index.decl_nodes.get(decl.id.as_str()).copied()?,
                        name: &decl.name,
                        line: decl.line,
                        selection: decl
                            .selection_byte_range
                            .map(|r| (r.start_byte, r.end_byte)),
                    })
                })
                .collect::<Vec<_>>();
            index.bind_file(file, &source, &decls);
        }
        index
    }

    pub(super) fn call_edges(
        &mut self,
        resolver: &ExportResolver,
        symbols: &Symbols,
        scip: Option<ScipInput<'_>>,
    ) -> CallStats {
        let mut file_paths = vec![""; self.nodes.len()];
        let mut families = vec![""; self.nodes.len()];
        let mut go_packages = vec![""; self.nodes.len()];
        for (path, id) in &self.file_nodes {
            file_paths[*id as usize] = path;
            families[*id as usize] = link_family(self.lang(path));
            if let Some(package) = self
                .built
                .facts
                .get(*path)
                .and_then(|facts| facts.go_package.as_deref())
            {
                go_packages[*id as usize] = package;
            }
        }
        let scope = link_scope(&file_paths, families, go_packages, self.workspace);
        let members = member_index(&symbols.global_names, &symbols.container_names);
        let accepts = |bit: u16| {
            move |id: u32| {
                symbols
                    .targets
                    .get(id as usize)
                    .is_some_and(|bits| bits & bit != 0)
            }
        };
        let callable = accepts(CALL_TARGET);
        let method = accepts(METHOD_TARGET);
        let is_type = accepts(TYPE_TARGET);
        let recovered = accepts(RECOVERED_TARGET);
        let member_data = accepts(MEMBER_DATA);
        let enum_member = accepts(ENUM_MEMBER);
        let is_macro = accepts(MACRO_TARGET);
        let empty_bases = BaseIndex::default();
        let rust_macros = self.rust_macro_names();
        let arities = self
            .built
            .facts
            .iter()
            .filter_map(|(file, facts)| Some((symbols.indexes.get(file.as_str())?, facts)))
            .flat_map(|(index, facts)| {
                facts.declarations.iter().filter_map(|decl| {
                    Some((*index.decl_nodes.get(decl.id.as_str())?, decl.arity?))
                })
            })
            .collect();
        let return_types = self.return_types(symbols);
        let function_typed = self.function_typed(symbols);
        let owners = self.owners(symbols);
        let unsettled = self.unsettled(symbols);
        let no_declared = DeclaredTypes::default();
        let scip_index = scip.map(|input| self.bind_scip(input, symbols));
        let linker = Linker {
            arities: &arities,
            resolver,
            nodes: &self.nodes,
            strings: &self.strings.strings,
            global_names: &symbols.global_names,
            members: &members,
            scope: &scope,
            bases: &empty_bases,
            is_type: &is_type,
            recovered: &recovered,
            member_data: &member_data,
            enum_member: &enum_member,
            is_macro: &is_macro,
            owners: &owners,
            unsettled: &unsettled,
            function_typed: &function_typed,
            rust_macros: &rust_macros,
            return_types: &return_types,
            declared: &no_declared,
            scip: scip_index,
        };
        let mut calls = CallStats::default();
        for file in self.built.facts.keys() {
            calls
                .by_language
                .entry(self.lang(file).to_owned())
                .or_default();
        }
        let mut linked = Vec::<PendingEdge>::new();
        let mut unresolved_bases = HashSet::default();
        let mut scala_bases = HashMap::default();
        let mut units = Vec::new();
        for (file, facts) in &self.built.facts {
            let (Some(index), Some(&file_id)) = (
                symbols.indexes.get(file.as_str()),
                self.file_nodes.get(file.as_str()),
            ) else {
                continue;
            };
            let language = self.lang(file);
            let unit = FileLinks {
                bindings: FileBindings::new(facts, language),
                index,
                file_id,
                language,
            };
            unresolved_bases.extend(link_heritage(
                &linker,
                &unit,
                facts,
                &is_type,
                &mut linked,
                &mut scala_bases,
            ));
            units.push((unit, facts));
        }
        let bases = base_index(&linked, unresolved_bases, scala_bases);
        let declared = DeclaredTypes::of(&units);
        let linker = Linker {
            bases: &bases,
            declared: &declared,
            ..linker
        };
        let mut call_output = CallOutput::default();
        for (unit, facts) in &units {
            link_calls(
                &linker,
                unit,
                facts,
                &callable,
                &method,
                &mut calls,
                &mut call_output,
            );
        }
        let reference = accepts(REFERENCE_TARGET);
        let lexical_scope = accepts(LEXICAL_SCOPE);
        let empty_index = FileIndex {
            decl_nodes: HashMap::default(),
            by_name: HashMap::default(),
            exports: HashMap::default(),
        };
        let mut arguments = Vec::new();
        for (file, facts) in &self.built.facts {
            let Some(&file_id) = self.file_nodes.get(file.as_str()) else {
                continue;
            };
            let language = self.lang(file);
            let unit = FileLinks {
                bindings: FileBindings::new(facts, language),
                index: symbols.indexes.get(file.as_str()).unwrap_or(&empty_index),
                file_id,
                language,
            };
            arguments::link_arguments(
                &linker,
                &unit,
                facts,
                &reference,
                &lexical_scope,
                &mut arguments,
            );
        }
        for (src, dst, kind, confidence, detail, line) in linked {
            self.push(src, dst, kind, confidence, &detail, line);
        }
        for &(src, dst, line) in &call_output.reexport_uses {
            self.push(src, dst, EdgeKind::Uses, Confidence::High, "reexport", line);
        }
        self.push_calls(symbols, call_output);
        self.push_arguments(arguments);
        calls
    }

    /// Writes linked call edges (with their witnesses) and unresolved call sites.
    fn push_calls(&mut self, symbols: &Symbols, call_output: CallOutput) {
        let mut redirected = HashSet::default();
        for call in call_output.edges {
            let (src, dst, kind, confidence, detail, line) = call.edge;
            // A C-family prototype stands for its one definition; a site
            // (occurrence ids repeat across files) links it once.
            let dst = symbols.definitions.get(&dst).copied().unwrap_or(dst);
            if !symbols.definitions.is_empty()
                && !redirected.insert((src, call.occurrence.clone(), dst))
            {
                continue;
            }
            self.push(src, dst, kind, confidence, &detail, line);
            let occurrence = self.strings.id(&call.occurrence);
            let provenance = self.provenance(src, call.source_range.as_ref());
            if let Some(witness) = self.witnesses.last_mut() {
                witness.occurrence = occurrence;
                witness.provenance = provenance;
            }
        }
        for call in call_output.unresolved {
            let provenance = self.provenance(call.src, call.source_range.as_ref());
            self.unresolved.push(UnresolvedRec {
                argument: NONE,
                provenance,
                relation: EdgeKind::Calls,
                src: call.src,
                occurrence: self.strings.id(&call.occurrence),
                callee: self.strings.id(&call.callee),
                line: call.line,
                reason: self.strings.id(call.reason),
                receiver_type: call
                    .receiver_type
                    .as_deref()
                    .map_or(NONE, |ty| self.strings.id(ty)),
            });
        }
    }
}
