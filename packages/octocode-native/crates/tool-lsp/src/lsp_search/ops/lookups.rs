//! Location lookups (definition, hover, locations), workspace symbols and
//! their ranking, and document diagnostics.
use super::*;

/// Relevance tier of a workspace symbol name for the query: exact, exact
/// ignoring case, prefix, substring, then any other (fuzzy) match.
pub(super) fn match_tier(candidate: &str, query: &str) -> u8 {
    let (lower, wanted) = (candidate.to_lowercase(), query.to_lowercase());
    if candidate == query {
        0
    } else if lower == wanted {
        1
    } else if lower.starts_with(&wanted) {
        2
    } else if lower.contains(&wanted) {
        3
    } else {
        4
    }
}

/// The language id of a project-marker extension (`.rs` → `rust`), from the
/// engine's grammar registry or custom `lsp-servers.json` discovery.
pub(super) fn language_name(extension: &str) -> &'static str {
    octocode_syntax::signatures::languages::find_entry(extension.trim_start_matches('.'))
        .and_then(|entry| entry.language_id)
        .unwrap_or("unknown")
}

/// Like [`language_name`], also honoring custom `lsp-servers.json` entries
/// for extensions outside the built-in grammar registry.
fn language_name_for(
    extension: &str,
    workspace_root: &str,
    discovery: &octocode_lsp::config::LspDiscoveryOptions,
) -> String {
    let builtin = language_name(extension);
    if builtin != "unknown" {
        return builtin.to_owned();
    }
    let probe = format!("probe{extension}");
    octocode_lsp::config::detect_language_id_for_workspace(&probe, workspace_root, discovery)
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Servers return fuzzy matches in their own order (rust-analyzer:
/// alphabetical), which can bury the exact name past the first page. Public
/// rows are ranked by `symbolName` tier; within a tier, a declaration in the
/// source of the workspace at `root` comes before one in a build output
/// ([`build_output`]), and declarations before variable bindings (tsserver
/// lists every `import { Scene }` as a `variable` named Scene ahead of
/// `class Scene`). No row is dropped; a stable sort keeps server order
/// otherwise.
pub(in crate::lsp_search) fn rank_workspace_symbols(symbols: &mut [Value], name: &str, root: &str) {
    symbols.sort_by_cached_key(|symbol| {
        (
            match_tier(
                symbol
                    .get("symbolName")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
                name,
            ),
            build_output(
                symbol.get("path").and_then(Value::as_str).unwrap_or(""),
                root,
            ),
            binding_rank(symbol.get("kind").and_then(Value::as_str).unwrap_or("")),
        )
    });
}

/// Whether `path` lies in a build output of the workspace at `root`: under
/// a directory the default walk prunes (`dist/`, `build/`, `target/`, …),
/// named below `root` (a pruned name above the workspace is not the row's).
pub(super) fn build_output(path: &str, root: &str) -> bool {
    let path = std::path::Path::new(path);
    let below = path.strip_prefix(root).unwrap_or(path);
    let mut dirs = below
        .parent()
        .into_iter()
        .flat_map(std::path::Path::components);
    dirs.any(|part| {
        matches!(part, std::path::Component::Normal(name)
            if octocode_runtime_base::policy::prune::defaults().any(|pruned| name == pruned))
    })
}

/// Bindings (variables, fields, properties) rank after declarations of the
/// same name: an import alias or a property is rarely the definition sought.
pub(super) fn binding_rank(kind: &str) -> u8 {
    u8::from(matches!(kind, "variable" | "field" | "property"))
}

/// The canonical files a references answer already names.
pub(super) fn known_files(
    found: &[octocode_lsp::types::LspCodeSnippet],
    recovered: &[octocode_lsp::types::LspCodeSnippet],
) -> HashSet<String> {
    found
        .iter()
        .chain(recovered)
        .map(|snippet| super::super::scope::canonical_uri(&snippet.uri))
        .collect()
}

/// A location's canonical file and start position.
pub(super) fn site_start(snippet: &octocode_lsp::types::LspCodeSnippet) -> (String, u32, u32) {
    (
        super::super::scope::canonical_uri(&snippet.uri),
        snippet.range.start.line,
        snippet.range.start.character,
    )
}

/// What a `workspace/symbol` answer's row is built from: the request, not
/// the server, so a saved answer renders as a live one
/// ([`super::super::symbol_cache`]).
pub(in crate::lsp_search) struct WorkspaceSymbols<'a, 'p> {
    pub(in crate::lsp_search) query: &'a LspSearchQuery,
    pub(in crate::lsp_search) sources: &'a mut SourceCache<'p>,
    pub(in crate::lsp_search) scope: &'a Scope,
    /// Canonical file (or workspace-root directory) path of the request.
    pub(in crate::lsp_search) path: &'a str,
    /// A `workspaceRoot`-only request (no source file).
    pub(in crate::lsp_search) root_only: bool,
    /// Characters a page of rows may spend.
    pub(in crate::lsp_search) budget: usize,
    /// The call's cancellation, which the outline parses behind each row's
    /// end line stop with.
    pub(in crate::lsp_search) cancel: &'a dyn CancellationCheck,
}

impl WorkspaceSymbols<'_, '_> {
    /// The row of the server's raw answer `symbols` to `name`, with the cap
    /// it reached (`capped_at`).
    pub(in crate::lsp_search) async fn render(
        self,
        symbols: &Value,
        name: &str,
        capped_at: Option<(usize, &str)>,
    ) -> Value {
        let query = self.query;
        // workspace/symbol URIs are server-controlled and span the whole
        // project; drop any that fall outside the read policy before emitting.
        // The raw answer is only read: each public row is built anew.
        let mut gate = PathGate::new(self.sources.policy());
        let mut symbols = items(symbols)
            .iter()
            .filter(|symbol| gate.item(symbol))
            .map(public_workspace_symbol)
            .collect::<Vec<_>>();
        rank_workspace_symbols(&mut symbols, name, &self.scope.root);
        let exact = symbols
            .iter()
            .any(|symbol| symbol.get("symbolName").and_then(Value::as_str) == Some(name));
        let mut row = items_payload(query, "symbols", json!(symbols), self.budget);
        // Each row names where its declaration ends, for the read after it.
        if let Some(rows) = row.get_mut("matches").and_then(Value::as_array_mut) {
            super::super::locations::state_end_lines(rows, self.sources, self.cancel).await;
        }
        let shown = row
            .get("matches")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let imports = super::reexport::import_rows(self.sources, &shown).await;
        octocode_runtime_base::response::paging::push_warnings(
            &mut row,
            super::reexport::warning(&imports),
        );
        if capped_at.is_some() && !exact {
            super::super::server_coverage::capped_without_exact(&mut row, query, name, self.scope);
        }
        if self.root_only {
            self.state_directory_route(&mut row, name);
        }
        super::super::server_coverage::workspace_symbols(
            &mut row, query, name, self.scope, capped_at,
        );
        row
    }

    /// What a directory-path search searched: the language its files (or
    /// markers) route it by, and each other language the directory holds,
    /// which this search did not reach, with a ready call for each. The row is
    /// partial (`workspaceSymbolOneProject`), its warning naming the file whose
    /// project was searched; an empty row also names the language, and its
    /// hint that file.
    fn state_directory_route(&self, row: &mut Value, name: &str) {
        let languages =
            directory_languages_with_options(self.path, &self.scope.root, &self.scope.discovery);
        let searched = languages.first().map_or_else(
            || "unknown".to_owned(),
            |extension| language_name_for(extension, &self.scope.root, &self.scope.discovery),
        );
        let mut others = Vec::new();
        for extension in languages.iter().skip(1) {
            let Some(file) = representative_source_for(self.path, extension) else {
                continue;
            };
            others.push(language_name_for(
                extension,
                &self.scope.root,
                &self.scope.discovery,
            ));
            if let Some(lead) = lsp_search_query::workspace_symbol_lead(name, &file, None) {
                octocode_runtime_base::response::result::attach_related(
                    row,
                    // No other call searches this language's sources.
                    octocode_runtime_base::response::result::Continuation::related_query(lead)
                        .required()
                        .build(),
                );
            }
        }
        if !others.is_empty() {
            octocode_runtime_base::response::paging::push_warnings(
                row,
                [format!(
                    "This directory search used the {searched} server; its {} sources were not searched: a related search asks each.",
                    others.join(", ")
                )],
            );
        }
        let members =
            directory_members_with_options(self.path, &self.scope.root, &self.scope.discovery);
        if let Some(members) = &members {
            self.state_member_coverage(row, name, members);
            if row.pointer("/status").and_then(Value::as_str) == Some("empty") {
                row["lsp"]["language"] = json!(searched);
            }
            return;
        }
        // The server answers for the one project it loads for the directory
        // (or workspace root): symbols of other projects are not in the
        // list, so an empty one is no absence.
        // Named as rows name a path, so the next call takes it unchanged.
        let policy = self.sources.policy();
        let project = directory_representative_with_options(
            self.path,
            &self.scope.root,
            &self.scope.discovery,
        )
        .map(|file| octocode_runtime_base::response::paths::shown_path(policy, &file));
        let note = match &project {
            Some(file) => format!(
                "No file was given: the {searched} server searched only the one project that holds {file}."
            ),
            None => format!(
                "The {searched} server found no {searched} source file here to load a project; it searched only what it had loaded."
            ),
        };
        octocode_runtime_base::response::paging::mark_partial(
            row,
            octocode_runtime_base::response::paging::PartialReason::WorkspaceSymbolOneProject,
            &[note],
        );
        if row.pointer("/status").and_then(Value::as_str) != Some("empty") {
            return;
        }
        row["lsp"]["language"] = json!(searched);
        let hint = match project {
            Some(file) => format!(
                "No file was given: the {searched} server searched only the project that holds {file}; for another project, pass path of a file in it."
            ),
            None => format!(
                "Directory search found no {searched} source file to load a project; pass path for a file in the symbol's project."
            ),
        };
        octocode_runtime_base::response::result::add_hints(row, [hint]);
    }
}

/// The member projects of a monorepo directory search, split at the bound
/// [`SEARCHED_MEMBERS`]: each member is a project with a source file the
/// server opens so that it loads the project.
pub(in crate::lsp_search) struct DirectoryMembers {
    /// A source file of each searched member, in path order.
    pub(in crate::lsp_search) searched: Vec<String>,
    /// The members past the bound, with a source file each.
    pub(in crate::lsp_search) beyond: Vec<(std::path::PathBuf, String)>,
}

/// The member projects `directory` covers when it is a TypeScript monorepo
/// level with at least two of them (`None` otherwise: one project, or
/// another language). tsserver answers `workspace/symbol` from every project
/// it has opened a file of, so opening one file per member searches all of
/// them with one server.
pub(in crate::lsp_search) fn directory_members_with_options(
    directory: &str,
    workspace_root: &str,
    options: &octocode_lsp::config::LspDiscoveryOptions,
) -> Option<DirectoryMembers> {
    if directory_languages_with_options(directory, workspace_root, options)
        .first()
        .map(String::as_str)
        != Some(".ts")
    {
        return None;
    }
    let mut files = octocode_lsp::config::member_projects_under(directory, workspace_root)
        .into_iter()
        .filter_map(|member| {
            let file = representative_source_for(&member.to_string_lossy(), ".ts")?;
            Some((member, file))
        })
        .collect::<Vec<_>>();
    if files.len() < 2 {
        return None;
    }
    let beyond = files.split_off(files.len().min(SEARCHED_MEMBERS));
    Some(DirectoryMembers {
        searched: files.into_iter().map(|(_, file)| file).collect(),
        beyond,
    })
}

/// Whether `query` will call [`member_symbols`], which acquires the client's
/// exclusive document-set lock to cycle open documents per project.
/// All other operations hold a shared document-set read guard for their
/// session so concurrent sibling rows never have their open documents closed.
pub(in crate::lsp_search) fn uses_exclusive_document_set(
    query: &LspSearchQuery,
    path: &str,
    workspace_root: &str,
    root_only: bool,
    language_id: Option<&str>,
    discovery: &octocode_lsp::config::LspDiscoveryOptions,
) -> bool {
    if lsp_search_query::op(query) != Op::WorkspaceSymbol {
        return false;
    }
    if root_only {
        directory_members_with_options(path, workspace_root, discovery).is_some()
    } else {
        scopes_by_open_document(language_id)
    }
}

/// What a search of every member project found.
struct MemberAnswer {
    /// The members' symbols, one per location.
    symbols: Value,
    /// The server's cap, when one member's answer reached it.
    capped: Option<usize>,
    /// Member files whose project had not finished loading when asked.
    unloaded: Vec<String>,
}

/// Whether the server of a file in `language_id` scopes `workspace/symbol`
/// by the first document it holds open (`typescript-language-server` asks
/// tsserver for that file's projects), so the answer depends on which
/// documents are open.
fn scopes_by_open_document(language_id: Option<&str>) -> bool {
    matches!(
        language_id,
        Some("typescript" | "typescriptreact" | "javascript" | "javascriptreact")
    )
}

/// `workspace/symbol` for each member project in turn. A server that scopes
/// it by the first document it holds open (`typescript-language-server` asks
/// tsserver for that file's projects) answers for one project, so each member
/// is asked with only its file open, after the project of that file is loaded
/// (tsserver builds it in the background after the open and answers
/// `workspace/symbol` from what it has until then). A project not loaded by the request's deadline is
/// named, not taken as empty.
async fn member_symbols(
    client: &NativeLspClient,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    name: &str,
    files: &[String],
) -> Result<MemberAnswer, LspFailure> {
    let mut symbols = Vec::new();
    let mut seen = HashSet::new();
    let mut capped = None;
    let mut unloaded = Vec::new();
    let needs_live = files
        .iter()
        .any(|file| !client.has_recorded_workspace_symbol(name, file));
    // Acquire the exclusive document-set guard only when live document cycling
    // is needed, so concurrent sibling operations (e.g. `references`) finish
    // before any open documents are closed.
    let exclusive = if needs_live {
        Some(cancellable(cancel, client.exclusive_document_set()).await?)
    } else {
        None
    };
    for file in files {
        if !client.has_recorded_workspace_symbol(name, file) {
            if let Some(exclusive) = exclusive.as_ref() {
                cancellable(cancel, client.close_all_documents_exclusive(exclusive)).await??;
            }
            let Some(source) = sources.get(file).await else {
                continue;
            };
            let opened = cancellable(
                cancel,
                client.open_document_and_wait_stamped(
                    file.clone(),
                    &source.content,
                    source.stamp,
                    None,
                    None,
                ),
            )
            .await?;
            let loaded = match opened {
                Ok(readiness) if readiness != Some(Readiness::Timeout) => {
                    match cancellable(cancel, client.load_project_of(file.clone())).await? {
                        Ok(_) => true,
                        Err(error) => !matches!(
                            error.kind(),
                            octocode_engine::error::ErrorKind::Timeout
                                | octocode_engine::error::ErrorKind::IdleTimeout
                        ),
                    }
                }
                _ => false,
            };
            if !loaded {
                unloaded.push(file.clone());
            }
        }
        // Key each member's recorded answer by `(name, file)` instead of
        // wiping the continuation scope's recorded answers.
        let answer = cancellable(
            cancel,
            client.workspace_symbol_for_member(name.to_owned(), file),
        )
        .await??;
        let rows = answer.as_array().map_or(&[][..], Vec::as_slice);
        if let Some(limit) = client.workspace_symbol_limit()
            && rows.len() == limit
        {
            capped = Some(limit);
        }
        for symbol in rows {
            let at = symbol
                .pointer("/location/uri")
                .zip(symbol.pointer("/location/range/start/line"));
            let key = at.map_or_else(
                || symbol.to_string(),
                |(uri, line)| format!("{uri}:{line}:{symbol}"),
            );
            if seen.insert(key) {
                symbols.push(symbol.clone());
            }
        }
    }
    Ok(MemberAnswer {
        symbols: Value::Array(symbols),
        capped,
        unloaded,
    })
}

impl WorkspaceSymbols<'_, '_> {
    /// Members past the search bound are the only ones a monorepo directory
    /// search leaves out: the row is partial, its note names them, and each
    /// (up to [`MEMBER_LEADS`]) gets a ready search on one of its files.
    fn state_member_coverage(&self, row: &mut Value, name: &str, members: &DirectoryMembers) {
        if members.beyond.is_empty() {
            return;
        }
        let named = members
            .beyond
            .iter()
            .map(|(member, _)| {
                member
                    .strip_prefix(self.path)
                    .or_else(|_| member.strip_prefix(&self.scope.root))
                    .unwrap_or(member)
                    .to_string_lossy()
                    .into_owned()
            })
            .collect::<Vec<_>>();
        for (_, file) in members.beyond.iter().take(MEMBER_LEADS) {
            if let Some(lead) = lsp_search_query::workspace_symbol_lead(name, file, None) {
                octocode_runtime_base::response::result::attach_related(
                    row,
                    // No other call searches this project's sources.
                    octocode_runtime_base::response::result::Continuation::related_query(lead)
                        .required()
                        .build(),
                );
            }
        }
        octocode_runtime_base::response::paging::mark_partial(
            row,
            octocode_runtime_base::response::paging::PartialReason::WorkspaceSymbolOneProject,
            &[format!(
                "This workspace holds {} projects; {} were searched; not searched: {}. A related search asks each.",
                members.searched.len() + members.beyond.len(),
                members.searched.len(),
                named.join(", ")
            )],
        );
    }
}

/// Member projects a directory search opens a file of, so the server
/// searches each: the bound on one search's cost.
pub(in crate::lsp_search) const SEARCHED_MEMBERS: usize = 16;

/// Member projects past [`SEARCHED_MEMBERS`] a directory search leads to at
/// most.
const MEMBER_LEADS: usize = 8;

impl Operation<'_, '_> {
    pub(super) async fn definition(mut self) -> Result<Value, LspFailure> {
        let query = self.query;
        let (found, warnings, withheld) = resolve_definition_chain(
            self.client,
            self.sources,
            self.snippet_policy,
            self.cancel,
            self.path,
            self.line,
            self.character,
        )
        .await?;
        // One complete answer is what the store may keep (`symbol_cache`).
        // A build output's declaration leads to its source (`next.sourceDefinition`),
        // which the saved answer does not carry.
        let declaration_file = found.iter().any(|snippet| {
            super::super::build_output::is_declaration_file(std::path::Path::new(&uri_to_path(
                &snippet.uri,
            )))
        });
        if warnings.is_empty() && withheld.is_empty() && !found.is_empty() && !declaration_file {
            super::super::symbol_cache::received(
                std::sync::Arc::new(serde_json::to_value(&found).unwrap_or_default()),
                None,
            );
        }
        let source = self.source_definition(&found).await;
        let mut row = if found.is_empty() && !withheld.is_empty() {
            super::super::locations::withheld(query, &withheld, self.sources.policy())
        } else {
            self.locations("definition", "definitionProvider", found)
                .await
        };
        if !warnings.is_empty() {
            octocode_runtime_base::response::paging::mark_partial(
                &mut row,
                octocode_runtime_base::response::paging::PartialReason::DefinitionHopFailed,
                &warnings,
            );
        }
        if let Some(read) = source {
            octocode_runtime_base::response::result::insert_next(
                &mut row["next"],
                octocode_contract_types::LspSearchChannel::SourceDefinition,
                octocode_runtime_base::response::result::Continuation::continued_query(read),
            );
        }
        Ok(row)
    }

    /// A definition the server found in a package's build output (an
    /// `outDir` `.d.ts`; no declaration map leads back) offers the source it
    /// was compiled from: the declaration of the same name there, read whole
    /// (`next.sourceDefinition`).
    async fn source_definition(
        &mut self,
        found: &[octocode_lsp::types::LspCodeSnippet],
    ) -> Option<octocode_contract_types::LocalFetchQuery> {
        use super::super::build_output::{
            BuildOutput, declaration_lines, identifier_at, is_declaration_file,
        };
        let policy = self.sources.policy();
        for snippet in found {
            let file = uri_to_path(&snippet.uri);
            let path = std::path::Path::new(&file);
            if !is_declaration_file(path) {
                continue;
            }
            let Some(source) =
                BuildOutput::containing(path, policy).and_then(|output| output.source_of(path))
            else {
                continue;
            };
            let Some(name) = self.sources.get(&file).await.and_then(|emitted| {
                identifier_at(
                    &emitted.content,
                    snippet.range.start.line,
                    snippet.range.start.character,
                )
            }) else {
                continue;
            };
            let source = source.to_string_lossy().into_owned();
            let Some(lines) = self
                .sources
                .get(&source)
                .await
                .and_then(|text| declaration_lines(&text.content, &source, &name))
            else {
                continue;
            };
            if let Some(read) = octocode_tools_shared::source_view::local_fetch_query::ranges_lead(
                &source,
                &[lines],
            ) {
                return Some(read);
            }
        }
        None
    }

    /// The server's hover, judged with the files that declare its symbol
    /// ([`DeclaringFiles`]). The type's own files are looked up only for a
    /// quoted value the others do not show.
    pub(super) async fn hover(self) -> Result<Value, LspFailure> {
        let query = self.query;
        let hover = cancellable(
            self.cancel,
            self.client
                .get_hover(self.path.to_owned(), self.line, self.character),
        )
        .await??;
        if hover.is_null() {
            return Ok(no_answer(
                query,
                "noHover",
                "hoverProvider returned no hover at this position",
            ));
        }
        let mut row = json!({
            "lsp": { "serverAvailable": true, "provider": "hoverProvider" },
            "operation": "hover",
            "hover": public_hover(std::sync::Arc::unwrap_or_clone(hover))
        });
        let mut files = DeclaringFiles::of(self.path, self.sources, self.security).await;
        for request in [LocationRequest::Definition, LocationRequest::TypeDefinition] {
            if matches!(request, LocationRequest::TypeDefinition)
                && !files.leave_unknown(&row, self.line)
            {
                break;
            }
            let found = self.location_request(request).await;
            files.add_found(found, self.sources).await?;
        }
        if self.client.readiness() == Some(Readiness::Timeout) {
            files.unsettled();
        }
        files.mask_hover(&mut row, self.line);
        Ok(row)
    }

    pub(super) async fn location_request(
        &self,
        request: LocationRequest,
    ) -> Result<Vec<octocode_lsp::types::LspCodeSnippet>, LspFailure> {
        get_locations(
            self.client,
            self.snippet_policy,
            self.cancel,
            request,
            self.path,
            self.line,
            self.character,
        )
        .await
    }

    pub(super) async fn locations(
        self,
        kind: &str,
        provider: &str,
        found: Vec<impl serde::Serialize>,
    ) -> Value {
        locations(
            self.query,
            self.sources,
            kind,
            provider,
            found,
            self.budget,
            self.security,
            self.cancel,
        )
        .await
    }

    pub(super) async fn workspace_symbol(self) -> Result<Value, LspFailure> {
        let query = self.query;
        let name = lsp_search_query::symbol_fuzzy(query)
            .map(str::to_owned)
            .ok_or_else(|| LspFailure::invalid_query("workspaceSymbol requires symbolName"))?;
        let members =
            directory_members_with_options(self.path, &self.scope.root, &self.scope.discovery)
                .filter(|_| self.root_only);
        // A file's project is the one searched: asked with that file alone
        // open, after its project loaded, whatever earlier calls left open.
        let own_file = [self.path.to_owned()];
        let searched = match &members {
            Some(members) => Some(members.searched.as_slice()),
            None => (!self.root_only && scopes_by_open_document(self.language_id))
                .then_some(own_file.as_slice()),
        };
        let (symbols, capped, unloaded) = match searched {
            Some(files) => {
                let answer =
                    member_symbols(self.client, self.sources, self.cancel, &name, files).await?;
                (
                    std::sync::Arc::new(answer.symbols),
                    answer.capped,
                    answer.unloaded,
                )
            }
            None => {
                let symbols =
                    cancellable(self.cancel, self.client.workspace_symbol(name.clone())).await??;
                let capped = self
                    .client
                    .workspace_symbol_limit()
                    .filter(|limit| symbols.as_array().map_or(0, Vec::len) == *limit);
                (symbols, capped, Vec::new())
            }
        };
        // The server's own cap is judged on its raw answer, before the
        // read policy drops any rows.
        let capped_at = capped.map(|limit| (limit, self.client.workspace_symbol_cap_advice()));
        super::super::symbol_cache::received(std::sync::Arc::clone(&symbols), capped_at);
        let mut row = WorkspaceSymbols {
            query,
            sources: self.sources,
            scope: self.scope,
            path: self.path,
            root_only: self.root_only,
            budget: self.budget,
            cancel: self.cancel,
        }
        .render(&symbols, &name, capped_at)
        .await;
        if !unloaded.is_empty() {
            octocode_runtime_base::response::paging::mark_partial(
                &mut row,
                octocode_runtime_base::response::paging::PartialReason::LanguageServerIndexing,
                &[format!(
                    "The project of {} had not finished loading when it was searched: its symbols may be missing.",
                    unloaded.join(", ")
                )],
            );
        }
        Ok(row)
    }

    pub(super) async fn diagnostic(self) -> Result<Value, LspFailure> {
        let query = self.query;
        let report = if self.client.has_capability("diagnosticProvider".to_owned()) {
            Some(
                cancellable(
                    self.cancel,
                    self.client.get_diagnostics(self.path.to_owned()),
                )
                .await??,
            )
        } else {
            cancellable(
                self.cancel,
                self.client
                    .get_push_diagnostics(self.path.to_owned(), Some(DOCUMENT_DIAGNOSTICS_WAIT_MS)),
            )
            .await??
        };
        let published = report.is_some();
        let superseded = report
            .as_ref()
            .and_then(|report| report.get("superseded"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut items = diagnostic_items(report);
        let mut files = DeclaringFiles::of(self.path, self.sources, self.security).await;
        let unknown = files.mask_diagnostics(&mut items, self.sources).await;
        let mut row = items_payload(query, "diagnostics", dedupe_diagnostics(items), self.budget);
        files.settle(&mut row, unknown);
        if !published {
            mark_diagnostics_unpublished(&mut row, query, DOCUMENT_DIAGNOSTICS_WAIT_MS);
        }
        if superseded {
            octocode_runtime_base::response::paging::push_warnings(
                &mut row,
                [format!(
                    "The server published these diagnostics before the document's last change and sent no newer report while it worked or in the {DOCUMENT_DIAGNOSTICS_WAIT_MS} ms after; a server that publishes only when its diagnostics change (typescript-language-server) has nothing newer to say."
                )],
            );
        }
        // The codes on the listed diagnostics (rust-analyzer's
        // unexpanded-macro ones too) are this answer's whole statement.
        Ok(row)
    }
}
