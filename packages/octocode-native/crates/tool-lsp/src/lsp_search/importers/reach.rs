//! The text pre-filter of importer candidates: whether a file's module
//! references can reach the anchor's module at all.
//!
//! An importer of a module export names the module it imports from: a
//! specifier that resolves to the anchor file or to a module that relays it
//! (a barrel). A relative one resolves beside its file; a bare or aliased
//! one (a package name, a `paths` alias) as the project's settings place it
//! over the scope's listed files (`project`), and one they name as project
//! code without a listed file stays a candidate when it binds the name or a
//! namespace whose member the file spells. A file whose every module
//! reference resolves elsewhere (another file, a builtin, an installed
//! package) cannot use the anchor's export, so it is checked without
//! opening it in the server.
//!
//! The filter applies only when the anchor exports `symbol` itself, by an
//! ES export or a CommonJS one (`module.exports = { symbol }`, whose
//! importers name the module in a `require` or an `import`); a script's
//! global or a class member is reached without naming the module. Every
//! undecidable file stays a candidate: unreadable, unparsable, recovered
//! from syntax errors, or loading a module by a computed or dynamic
//! specifier.
use super::super::import_stop::module_candidates;
use super::super::words::spells_word;
use super::*;
use octocode_engine::graph::{GraphFactCode, GraphFactsDocument};
use octocode_engine::text::lexical;
use std::path::PathBuf;

mod project;
use project::{Placed, Project};

/// A dynamic `import(…)`: the literal specifier (single or double
/// quoted), or no group for a computed one.
static DYNAMIC_IMPORT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "static pattern, valid by construction")]
    regex::Regex::new(r#"\bimport\s*\(\s*(?:'([^']*)'|"([^"]*)")?"#)
        .expect("static dynamic-import regex")
});

/// How a file's module references are read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// An importer candidate: any reference that may reach the anchor.
    Candidate,
    /// A module another one imports the name from: it relays the name
    /// through its re-exports and through the imports and literal dynamic
    /// loads whose binding it exports (`export const runtime = await
    /// import('./entry.js')`: a namespace object holding the name).
    Relay,
    /// A file that imports the name: the reference binding it must reach
    /// the anchor.
    Binding,
}

/// The anchor's module, when it exports the symbol by its own declaration.
#[derive(Debug)]
pub(super) struct AnchorModule {
    /// Canonical anchor file.
    path: PathBuf,
    symbol: String,
    /// [`member_reads`] of `symbol`, compiled once with it; `None` when the
    /// pattern did not compile.
    member_reads: Option<regex::Regex>,
    /// The project's placement of bare specifiers ([`Self::within`]);
    /// without it a bare specifier that binds the name stays a candidate.
    /// A relay of this module's export ([`Self::relay`]) shares it.
    project: Option<Arc<Project>>,
    /// The anchor package's build output: a specifier that resolves to one
    /// of its declarations (the package imported by name) names the source
    /// that declaration was compiled from.
    output: Option<Arc<crate::lsp_search::build_output::BuildOutput>>,
}

/// Graph facts of a parsed file (CommonJS loads included; parsed once per
/// source version); `None` when the file cannot be parsed or its parse
/// recovered from errors (facts may miss an import).
fn clean_facts(content: &str, file: &str) -> Option<Arc<GraphFactsDocument>> {
    let facts = octocode_tools_shared::declarations::graph_facts(content, file)?;
    facts_are_clean(&facts).then_some(facts)
}

fn facts_are_clean(facts: &GraphFactsDocument) -> bool {
    !facts.diagnostics.iter().any(|diagnostic| {
        matches!(
            diagnostic.code,
            GraphFactCode::ParseError
                | GraphFactCode::RecoveredParse
                | GraphFactCode::ParseDeadline
        )
    })
}

/// Whether `content` spells `word` as a whole identifier after `prefix`
/// (`.` for any member, `binding.` for one binding's member, empty for the
/// bare name).
fn spells(content: &str, prefix: &str, word: &str) -> bool {
    spells_word(
        content.as_bytes(),
        format!("{prefix}{word}").as_bytes(),
        true,
        true,
    )
}

/// A member read `….name` with its receiver chain (`a.b?.c.name`): the
/// chain's root identifier is the first capture; a receiver that ends in a
/// call or an index (`load().name`, `all[0].name`) captures none.
fn member_reads(symbol: &str) -> Option<regex::Regex> {
    regex::Regex::new(&format!(
        r"(?:([A-Za-z_$][\w$]*)(?:\s*\??\.\s*[A-Za-z_$][\w$]*)*|[)\]])\s*\??\.\s*{}\b",
        regex::escape(symbol)
    ))
    .ok()
}

/// A declaration binding names (a plain or destructuring pattern, on
/// whichever lines) from an expression: the pattern is the first capture,
/// the expression's first line the second.
static DERIVED_BINDING: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "static pattern, valid by construction")]
    regex::Regex::new(r"\b(?:const|let|var)\s+([^=;]+?)=\s*(?:await\s+)?([^;\n]*)")
        .expect("static derived-binding regex")
});

/// Whether `content` reads `symbol` as a member of `local` or of a name a
/// declaration binds from `local` (one step: `const { ns } = local`,
/// `const ns = local.entry`), or off a call or an index result. A receiver
/// rooted elsewhere (a global, a parameter) reads nothing off `local`.
fn reads_member_of(content: &str, local: &str, reads: Option<&regex::Regex>) -> bool {
    let Some(reads) = reads else {
        return true;
    };
    let mut derived = None::<Vec<&str>>;
    reads.captures_iter(content).any(|read| {
        // What a call or an index returns may be anything.
        let Some(root) = read.get(1).map(|root| root.as_str()) else {
            return true;
        };
        root == local
            || derived
                .get_or_insert_with(|| {
                    DERIVED_BINDING
                        .captures_iter(content)
                        .filter(|binding| {
                            binding.get(2).is_some_and(|from| {
                                from.as_str()
                                    .trim_start()
                                    .strip_prefix(local)
                                    .is_some_and(|rest| {
                                        !rest.starts_with(|c: char| {
                                            c.is_alphanumeric() || c == '_' || c == '$'
                                        })
                                    })
                            })
                        })
                        .filter_map(|binding| binding.get(1).map(|pattern| pattern.as_str()))
                        .collect()
                })
                .iter()
                .any(|pattern| spells(pattern, "", root))
    })
}

/// Whether the module exports its binding `local` by its own export (`export
/// { local }`, `export default local`, or an export whose first line spells
/// it: `export const api = { local }`).
fn exports_binding(content: &str, facts: &GraphFactsDocument, local: &str) -> bool {
    facts.exports.iter().any(|export| {
        export.source.is_none()
            && (export.local_name.as_deref().unwrap_or(&export.name) == local
                || content
                    .lines()
                    .nth(export.line.saturating_sub(1) as usize)
                    .is_some_and(|line| spells(line, "", local)))
    })
}

/// Whether `statement` spells a name the module exports by its own export
/// (`export const runtime = await import(…)`, or `const m = await
/// import(…)` with `export { m }`).
fn exports_any_of(facts: &GraphFactsDocument, statement: &str) -> bool {
    facts.exports.iter().any(|export| {
        export.source.is_none()
            && (spells(statement, "", &export.name)
                || export
                    .local_name
                    .as_deref()
                    .is_some_and(|local| spells(statement, "", local)))
    })
}

/// The statement of `content` holding the dynamic load at `start..end`: back
/// to the `;` or the enclosing `{` before it and on to the `;` or the
/// enclosing `}` after it, through the brackets the load sits in
/// (`Promise.all([…])`, `.then(({ name }) => …)`). Brackets inside strings
/// and comments count too, which can only cut the statement short.
fn load_statement(content: &str, start: usize, end: usize) -> &str {
    let bytes = content.as_bytes();
    let mut depth = 0usize;
    let mut from = 0;
    for index in (0..start).rev() {
        match bytes[index] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' => depth = depth.saturating_sub(1),
            b'{' if depth > 0 => depth -= 1,
            b'{' | b';' if depth == 0 => {
                from = index + 1;
                break;
            }
            _ => {}
        }
    }
    let mut depth = 0usize;
    let mut to = bytes.len();
    for (index, byte) in bytes.iter().enumerate().skip(end) {
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b'}' if depth > 0 => depth -= 1,
            b'}' | b';' if depth == 0 => {
                to = index;
                break;
            }
            _ => {}
        }
    }
    content.get(from..to.max(from)).unwrap_or_default()
}

fn is_relative(specifier: &str) -> bool {
    specifier == "."
        || specifier == ".."
        || specifier.starts_with("./")
        || specifier.starts_with("../")
}

impl AnchorModule {
    /// The anchor `path` (canonical) when its `content` exports `symbol` by
    /// its own declaration (`export function symbol`, `export { symbol }`,
    /// `export default function symbol`, or a module-scope declaration a
    /// CommonJS export names: `module.exports = { symbol }`,
    /// `exports.symbol = …`); `None` otherwise, which keeps every candidate.
    pub(super) fn of(path: &str, content: &str, symbol: &str) -> Option<Self> {
        let facts = clean_facts(content, path)?;
        let exported = facts.exports.iter().any(|export| {
            export.source.is_none()
                && (export.name == symbol || export.local_name.as_deref() == Some(symbol))
        });
        // The facts mark a declaration a CommonJS export names as exported;
        // a member (no module scope) stays reached without the module.
        let common_js = || {
            facts.declarations.iter().any(|declaration| {
                declaration.parent.is_none() && declaration.exported && declaration.name == symbol
            })
        };
        (exported || common_js()).then(|| Self {
            path: PathBuf::from(canonical(path)),
            symbol: symbol.to_owned(),
            member_reads: member_reads(symbol),
            project: None,
            output: None,
        })
    }

    /// This module in the project of the scope `root` (canonical) whose
    /// text scan `listed` these files ([`Scope::listed_files`]): a bare
    /// specifier is then placed as the project resolves it.
    pub(super) fn within(mut self, root: &Path, listed: &[PathBuf], policy: &PathPolicy) -> Self {
        self.project = Some(Arc::new(Project::new(root, listed, &self.path, policy)));
        self.output = crate::lsp_search::build_output::BuildOutput::of_source(&self.path, policy)
            .map(Arc::new);
        self
    }

    /// [`Self::within`] the `scope`'s root and the files its text scan of
    /// `symbol` listed; unchanged when that scan did not run or failed.
    pub(super) fn in_scope(self, scope: &Scope, symbol: &str, policy: &PathPolicy) -> Self {
        match scope.listed_files(symbol) {
            Some(listed) => self.within(Path::new(&scope.root), &listed, policy),
            None => self,
        }
    }

    /// The module `relay` (canonical file) as it exports this module's
    /// symbol under `alias` ([`Self::renamed_by`]): what an importer of the
    /// alias must reach, read with the same rules and in the same project.
    fn relay(&self, relay: &str, alias: String) -> Self {
        Self {
            path: PathBuf::from(relay),
            member_reads: member_reads(&alias),
            symbol: alias,
            project: self.project.clone(),
            output: self.output.clone(),
        }
    }

    /// The file and the name of the export this module stands for.
    pub(super) fn export(&self) -> (&Path, &str) {
        (&self.path, &self.symbol)
    }

    /// The other names `file` (canonical) exports this module's symbol
    /// under, sorted: `export { symbol as alias } from '…'` whose source
    /// may be this module, or `export { local as alias }` (`export { local
    /// }`) of a binding that imports the symbol from it. An importer of the
    /// alias never spells the symbol, so the alias is the name to look for
    /// among the files that reach `file`. A default export names nothing an
    /// importer must spell, a namespace (`export * as ns`) is read as
    /// `ns.symbol`, and a file that cannot be parsed cleanly names none.
    fn renamed_by(
        &self,
        file: &str,
        content: &str,
        relays: &mut HashMap<PathBuf, bool>,
    ) -> BTreeSet<String> {
        let mut aliases = BTreeSet::new();
        let Some(facts) = clean_facts(content, file) else {
            return aliases;
        };
        let locals = facts
            .imports
            .iter()
            .filter(|import| import.imported_name.as_deref() == Some(self.symbol.as_str()))
            .filter(|import| self.names(&import.specifier, file, true, relays))
            .filter_map(|import| import.local_name.as_deref())
            .collect::<Vec<_>>();
        for export in &facts.exports {
            if export.name == self.symbol || matches!(export.name.as_str(), "default" | "*") {
                continue;
            }
            let local = export.local_name.as_deref().unwrap_or(&export.name);
            let renames = match export.source.as_deref() {
                Some(source) => local == self.symbol && self.names(source, file, true, relays),
                None => locals.contains(&local),
            };
            if renames {
                aliases.insert(export.name.clone());
            }
        }
        aliases
    }

    /// Whether `file` (canonical) may reach the anchor's export through its
    /// module references; `false` only when every reference provably names
    /// another module. `relays` memoizes, per resolved module, whether it
    /// can relay the export.
    pub(super) fn reached_by(
        &self,
        file: &str,
        content: &str,
        relays: &mut HashMap<PathBuf, bool>,
    ) -> bool {
        self.reaches(file, content, relays, Reading::Candidate)
    }

    /// Whether `file` (canonical) binds the name from a module that may be
    /// the anchor's: the reference that binds it must reach the anchor (a
    /// file importing the name from another module and loading something
    /// else dynamically does not).
    pub(super) fn bound_by(
        &self,
        file: &str,
        content: &str,
        facts: &GraphFactsDocument,
        relays: &mut HashMap<PathBuf, bool>,
    ) -> bool {
        !facts_are_clean(facts)
            || self.reaches_facts(file, content, facts, relays, Reading::Binding)
    }

    /// The module references of `file` that may reach the anchor, read as
    /// `reading` says.
    fn reaches(
        &self,
        file: &str,
        content: &str,
        relays: &mut HashMap<PathBuf, bool>,
        reading: Reading,
    ) -> bool {
        let Some(facts) = clean_facts(content, file) else {
            return true;
        };
        self.reaches_facts(file, content, &facts, relays, reading)
    }

    fn reaches_facts(
        &self,
        file: &str,
        content: &str,
        facts: &GraphFactsDocument,
        relays: &mut HashMap<PathBuf, bool>,
        reading: Reading,
    ) -> bool {
        let member = spells(content, ".", &self.symbol);
        // A relay that declares the name itself exports its own, not an
        // object holding the anchor's.
        let passes_objects = reading == Reading::Relay
            && !facts
                .declarations
                .iter()
                .any(|declaration| declaration.parent.is_none() && declaration.name == self.symbol);
        // A dynamic `import()` (or an `import('…')` type) is not in the
        // facts: a literal one binds what the file reads off it, a computed
        // one may name any module. A relay passes on only a literal load
        // whose result it exports.
        for load in DYNAMIC_IMPORT.captures_iter(content) {
            // What binds the name: the statement holding the load
            // destructuring it, on whichever line (`const [a, { name }] =
            // await Promise.all([\n import('x'), …`), or (for a candidate)
            // any `.name` the file reads; for a relay, the statement
            // binding a name the module exports.
            let (start, end) = load
                .get(0)
                .map_or((0, 0), |whole| (whole.start(), whole.end()));
            let statement = load_statement(content, start, end);
            let binds = match reading {
                Reading::Relay => passes_objects && exports_any_of(facts, statement),
                Reading::Candidate | Reading::Binding => {
                    spells(statement, "", &self.symbol) || (reading == Reading::Candidate && member)
                }
            };
            let reached = match (load.get(1).or_else(|| load.get(2)), reading) {
                (Some(specifier), _) => {
                    (reading != Reading::Relay || binds)
                        && self.reference(reading, specifier.as_str(), file, binds, relays)
                }
                (None, Reading::Relay) => false,
                (None, Reading::Candidate) => true,
                (None, Reading::Binding) => binds,
            };
            if reached {
                return true;
            }
        }
        for import in &facts.imports {
            // A binding of another name reaches the name only as a member
            // read off it or off a name destructured or assigned from it
            // (`binding.name`, `binding.ns.name`, `const { ns } = binding;
            // ns.name`): the binding may be an object holding the module.
            // A relay also passes on a binding it exports. A side-effect
            // import binds nothing.
            let qualified = || {
                import.local_name.as_deref().is_some_and(|local| {
                    member && reads_member_of(content, local, self.member_reads.as_ref())
                        || passes_objects && exports_binding(content, facts, local)
                })
            };
            let binds = import.local_name.as_deref() == Some(self.symbol.as_str())
                || import.imported_name.as_deref() == Some(self.symbol.as_str())
                || qualified();
            if self.reference(reading, &import.specifier, file, binds, relays) {
                return true;
            }
        }
        for export in &facts.exports {
            let Some(source) = export.source.as_deref() else {
                continue;
            };
            let binds = export.name == self.symbol
                || export.local_name.as_deref() == Some(self.symbol.as_str())
                || export.name == "*";
            if self.reference(reading, source, file, binds, relays) {
                return true;
            }
        }
        facts
            .common_js
            .iter()
            .any(|load| match load.specifier.as_deref() {
                // A computed specifier can name any module.
                None => match reading {
                    Reading::Candidate => true,
                    Reading::Relay => false,
                    Reading::Binding => member,
                },
                Some(specifier) => {
                    let line = content
                        .lines()
                        .nth(load.line.saturating_sub(1) as usize)
                        .unwrap_or_default();
                    let binds = member || spells(line, "", &self.symbol);
                    self.reference(reading, specifier, file, binds, relays)
                }
            })
    }

    /// [`Self::names`], when `reading` lets a reference that does not bind
    /// the name count.
    fn reference(
        &self,
        reading: Reading,
        specifier: &str,
        file: &str,
        binds: bool,
        relays: &mut HashMap<PathBuf, bool>,
    ) -> bool {
        (binds || reading != Reading::Binding) && self.names(specifier, file, binds, relays)
    }

    /// Whether one module reference of `file` may reach the anchor: one
    /// that resolves to it (any binding: a default import may be the symbol
    /// under another name), or that `binds` the name from a module that may
    /// relay it. A relative specifier resolves beside `file`; a bare one as
    /// the project places it ([`Project::place`]: an alias, a workspace
    /// package, a `baseUrl` module), so a builtin or an installed package
    /// reaches nothing. A bare one the project cannot place (project code
    /// with no listed file, or no project at all) may reach the anchor when
    /// it `binds` the name.
    pub(super) fn names(
        &self,
        specifier: &str,
        file: &str,
        binds: bool,
        relays: &mut HashMap<PathBuf, bool>,
    ) -> bool {
        let target = if is_relative(specifier) {
            let Some(directory) = Path::new(file).parent() else {
                return true;
            };
            let candidates = module_candidates(&lexical(&directory.join(specifier)));
            if candidates.contains(&self.path) {
                return true;
            }
            // The module the specifier resolves to; none binds nothing.
            let Some(target) = candidates.into_iter().find(|candidate| candidate.is_file()) else {
                return false;
            };
            target
        } else {
            let placed = self
                .project
                .as_ref()
                .map_or(Placed::Unknown, |project| project.place(specifier, file));
            match placed {
                Placed::At(target) => target,
                Placed::Elsewhere => return false,
                Placed::Unknown => return binds,
            }
        };
        let target = std::fs::canonicalize(&target).unwrap_or(target);
        // The package's own build output stands for the source it mirrors.
        let target = self
            .output
            .as_ref()
            .and_then(|output| output.source_of(&target))
            .unwrap_or(target);
        if target == self.path {
            return true;
        }
        if !binds {
            return false;
        }
        if let Some(known) = relays.get(&target) {
            return *known;
        }
        relays.insert(target.clone(), true);
        let relayed = self.relayed_by(&target, relays);
        relays.insert(target, relayed);
        relayed
    }

    /// Whether the module at `target` may relay the anchor's export: its
    /// own imports or re-exports may reach the anchor (it may export what
    /// it imports), or it cannot be read or parsed (a package manifest's
    /// entry point included). A style, data or asset file relays nothing,
    /// nor does a module that declares its own same-named symbol, re-exports
    /// only other names, or exports nothing it imports or loads. A cycle
    /// reads as a relay until decided.
    fn relayed_by(&self, target: &Path, relays: &mut HashMap<PathBuf, bool>) -> bool {
        let file = target.to_string_lossy();
        if target
            .file_name()
            .is_some_and(|name| name == "package.json")
        {
            return true;
        }
        // Styles, data and assets bind no name.
        if !octocode_lsp::family::is_typescript_family(
            octocode_lsp::config::detect_language_id(&file).as_deref(),
        ) {
            return false;
        }
        let Some(content) = octocode_tools_shared::source::read_bounded(
            target,
            octocode_runtime_base::security::SourceLimits::REAL.whole_source,
        )
        .ok()
        .and_then(|bytes| super::super::source::admitted_text(&bytes).ok())
        .map(|read| read.text) else {
            return true;
        };
        self.reaches(&file, &content, relays, Reading::Relay)
    }
}

/// Split sorted `candidates` into those that may reach the anchor's export
/// and those whose imports name only other modules ([`AnchorModule`]). Every
/// candidate is checked deterministically in parallel across the query's CPU
/// share (no arbitrary file-count cutoff); with no `anchor` module every
/// candidate stays. Reuses and populates `sources` when provided so later
/// importer passes never re-read the same files from disk.
pub(super) async fn split_reachable(
    candidates: Vec<String>,
    anchor: Option<Arc<AnchorModule>>,
    policy: &PathPolicy,
    sources: Option<&mut SourceCache<'_>>,
    cancel: &dyn CancellationCheck,
) -> Result<(Vec<String>, Vec<String>), LspFailure> {
    let Some(anchor) = anchor.filter(|_| !candidates.is_empty()) else {
        return Ok((candidates, Vec::new()));
    };
    let cached = sources
        .as_deref()
        .map(|cache| cache.snapshot_cached(&candidates))
        .unwrap_or_default();
    let seed_cache = sources.is_some();
    let policy = policy.clone();
    let all = candidates.clone();
    let split = super::super::blocking_cancellable(cancel, move |stopped| {
        let worker_count = octocode_tools_shared::workers::workers(candidates.len(), None);
        let shared_relays = std::sync::Mutex::new(HashMap::<PathBuf, bool>::new());
        let outcomes =
            octocode_tools_shared::workers::each_parallel(candidates, worker_count, |file| {
                if stopped() {
                    return (file, true, None);
                }
                let (content_ref, freshly_read) = match cached.get(&file) {
                    Some(source) => (Some(source.content.as_str()), None),
                    None => match read_checked_source(&policy, &file) {
                        Some(read) => (None, Some(read)),
                        None => return (file, true, None),
                    },
                };
                let text = content_ref.unwrap_or_else(|| {
                    freshly_read
                        .as_ref()
                        .map_or("", |(read, _, _)| read.text.as_str())
                });
                let mut relays = shared_relays
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                let before = relays.len();
                let reached = anchor.reached_by(&file, text, &mut relays);
                if relays.len() > before {
                    let mut guard = shared_relays
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    for (path, verdict) in relays {
                        guard.entry(path).or_insert(verdict);
                    }
                }
                let to_seed = freshly_read
                    .filter(|(_, raw_len, _)| {
                        seed_cache && *raw_len <= super::super::source::MAX_LSP_DIDOPEN_BYTES
                    })
                    .map(|(read, _, stamp)| (read, stamp));
                (file, reached, to_seed)
            });
        let (mut kept, mut unreached, mut seeded) = (Vec::new(), Vec::new(), Vec::new());
        for (file, reached, to_seed) in outcomes {
            if let Some((read, stamp)) = to_seed {
                seeded.push((file.clone(), read, stamp));
            }
            if reached {
                kept.push(file);
            } else {
                unreached.push(file);
            }
        }
        (kept, unreached, seeded)
    })
    .await?;
    let Some((kept, unreached, seeded)) = split else {
        return Ok((all, Vec::new()));
    };
    if let Some(cache) = sources {
        for (file, read, stamp) in seeded {
            cache.insert_stamped_if_missing(&file, read, stamp);
        }
    }
    Ok((kept, unreached))
}

/// The relays among `files` (canonical) that export `module`'s symbol under
/// another name ([`AnchorModule::renamed_by`]), one module per relay and
/// alias, in the order of `files`. Parallel across the query's CPU share;
/// a file that cannot be read names no alias.
pub(super) async fn renamed_exports(
    files: Vec<String>,
    module: Arc<AnchorModule>,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
) -> Result<Vec<Arc<AnchorModule>>, LspFailure> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let cached = sources.snapshot_cached(&files);
    let policy = sources.policy().clone();
    let renamed = super::super::blocking_cancellable(cancel, move |stopped| {
        let worker_count = octocode_tools_shared::workers::workers(files.len(), None);
        let shared_relays = std::sync::Mutex::new(HashMap::<PathBuf, bool>::new());
        let per_file = octocode_tools_shared::workers::each_parallel(files, worker_count, |file| {
            if stopped() {
                return (Vec::new(), None);
            }
            let (content_ref, freshly_read) = match cached.get(&file) {
                Some(source) => (Some(source.content.as_str()), None),
                None => match read_checked_source(&policy, &file) {
                    Some(read) => (None, Some(read)),
                    None => return (Vec::new(), None),
                },
            };
            let text = content_ref.unwrap_or_else(|| {
                freshly_read
                    .as_ref()
                    .map_or("", |(read, _, _)| read.text.as_str())
            });
            let mut relays = shared_relays
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let before = relays.len();
            let aliases = module.renamed_by(&file, text, &mut relays);
            if relays.len() > before {
                let mut guard = shared_relays
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for (path, verdict) in relays {
                    guard.entry(path).or_insert(verdict);
                }
            }
            let relays_out = aliases
                .into_iter()
                .map(|alias| Arc::new(module.relay(&file, alias)))
                .collect::<Vec<_>>();
            let to_seed = freshly_read
                .filter(|(_, raw_len, _)| *raw_len <= super::super::source::MAX_LSP_DIDOPEN_BYTES)
                .map(|(read, _, stamp)| (file, read, stamp));
            (relays_out, to_seed)
        });
        let mut out = Vec::new();
        let mut seeded = Vec::new();
        for (relays_out, to_seed) in per_file {
            out.extend(relays_out);
            if let Some(entry) = to_seed {
                seeded.push(entry);
            }
        }
        (out, seeded)
    })
    .await?;
    // A read the request stopped is the request's end, not a shorter list.
    cancel.check().map_err(LspFailure::cancelled)?;
    let Some((out, seeded)) = renamed else {
        return Ok(Vec::new());
    };
    for (file, read, stamp) in seeded {
        sources.insert_stamped_if_missing(&file, read, stamp);
    }
    Ok(out)
}

/// Split `files` (candidates the server proved nothing of) into those
/// holding a reference that binds the name from a module that may be the
/// anchor's ([`AnchorModule::bound_by`]) and those whose every such
/// reference names another module: a builtin, an installed package, another
/// file. The second kind cannot use the anchor's export, whatever the server
/// left undecided. A file that cannot be read or parsed stays in the first
/// kind, and so does every file when no `anchor` module is known. A file
/// that is a candidate for an alias (`relays`: the modules it may import the
/// symbol from under another name) is judged against each of those too: it
/// binds the alias, not the anchor's name. Parallel across the query's CPU
/// share.
pub(super) async fn split_bound(
    files: Vec<String>,
    anchor: Option<Arc<AnchorModule>>,
    relays: Arc<HashMap<String, Vec<Arc<AnchorModule>>>>,
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
) -> Result<(Vec<String>, Vec<String>), LspFailure> {
    let Some(anchor) = anchor.filter(|_| !files.is_empty()) else {
        return Ok((files, Vec::new()));
    };
    let cached = sources.snapshot_cached(&files);
    let policy = sources.policy().clone();
    let all = files.clone();
    let split = super::super::blocking_cancellable(cancel, move |stopped| {
        let worker_count = octocode_tools_shared::workers::workers(files.len(), None);
        let shared_memo =
            std::sync::Mutex::new(HashMap::<(PathBuf, String), HashMap<PathBuf, bool>>::new());
        let outcomes = octocode_tools_shared::workers::each_parallel(files, worker_count, |file| {
            if stopped() {
                return (file, true, None);
            }
            let (content_ref, freshly_read) = match cached.get(&file) {
                Some(source) => (Some(source.content.as_str()), None),
                None => match read_checked_source(&policy, &file) {
                    Some(read) => (None, Some(read)),
                    None => return (file, true, None),
                },
            };
            let content = content_ref.unwrap_or_else(|| {
                freshly_read
                    .as_ref()
                    .map_or("", |(read, _, _)| read.text.as_str())
            });
            let Some(facts) = octocode_tools_shared::declarations::graph_facts(content, &file)
            else {
                return (file, true, None);
            };
            let bound = std::iter::once(&anchor)
                .chain(relays.get(&file).into_iter().flatten())
                .any(|module| {
                    let key = (module.path.clone(), module.symbol.clone());
                    let mut module_relays = shared_memo
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .get(&key)
                        .cloned()
                        .unwrap_or_default();
                    let before = module_relays.len();
                    let ok = module.bound_by(&file, content, &facts, &mut module_relays);
                    if module_relays.len() > before {
                        let mut guard = shared_memo
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let entry = guard.entry(key).or_default();
                        for (path, verdict) in module_relays {
                            entry.entry(path).or_insert(verdict);
                        }
                    }
                    ok
                });
            let to_seed = freshly_read
                .filter(|(_, raw_len, _)| *raw_len <= super::super::source::MAX_LSP_DIDOPEN_BYTES)
                .map(|(read, _, stamp)| (read, stamp));
            (file, bound, to_seed)
        });
        let (mut kept, mut unbound, mut seeded) = (Vec::new(), Vec::new(), Vec::new());
        for (file, bound, to_seed) in outcomes {
            if let Some((read, stamp)) = to_seed {
                seeded.push((file.clone(), read, stamp));
            }
            if bound {
                kept.push(file);
            } else {
                unbound.push(file);
            }
        }
        (kept, unbound, seeded)
    })
    .await?;
    let Some((kept, unbound, seeded)) = split else {
        return Ok((all, Vec::new()));
    };
    for (file, read, stamp) in seeded {
        sources.insert_stamped_if_missing(&file, read, stamp);
    }
    Ok((kept, unbound))
}

/// The bounded, policy-readable decoded source of `file`, its raw byte length,
/// and its settled [`octocode_engine::stamp::SourceStamp`] taken before the
/// read; `None` when it cannot be read or decoded.
fn read_checked_source(
    policy: &PathPolicy,
    file: &str,
) -> Option<(
    super::super::source::SourceText,
    u64,
    Option<octocode_engine::stamp::SourceStamp>,
)> {
    let valid = policy.validate_read(file).ok()?;
    let stamp = std::fs::metadata(&valid.canonical).ok().and_then(|meta| {
        octocode_engine::stamp::SourceStamp::settled(&meta, octocode_engine::stamp::settle_clock())
    });
    let bytes = octocode_tools_shared::source::read_bounded(
        &valid.canonical,
        octocode_runtime_base::security::SourceLimits::REAL.whole_source,
    )
    .ok()?;
    let raw_len = bytes.len() as u64;
    let text = super::super::source::admitted_text(&bytes).ok()?;
    Some((text, raw_len, stamp))
}

/// The bounded, policy-readable text of `file`; `None` when it cannot be
/// read or decoded.
pub(super) fn read_checked(policy: &PathPolicy, file: &str) -> Option<String> {
    read_checked_source(policy, file).map(|(read, _, _)| read.text)
}

#[cfg(test)]
mod tests;
