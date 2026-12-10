//! `through`: the interface or abstract method a call site or reference of
//! a method reaches it through (`a.Appender()` on an `Appendable` reaches
//! `(*Head).Appender`), stated on that site; a site that targets the anchor
//! itself states none.
//!
//! The server's `references` and incoming calls of a concrete method can
//! list the calls of the interface or abstract methods it implements. What a
//! site targets is the server's definition at the site: when that is not
//! the anchor and the declarations parse of its file shows an interface or
//! trait member, or a member declared `abstract` or `virtual`, the site
//! dispatches through it. Every site of the answer is asked once, before the
//! page is cut: the marks change no row, order or page, and no later page
//! asks the server again (each answer is kept in the response scope). A
//! server that answers requests concurrently is asked about several files'
//! sites at once, a batch of files open at a time; answers keep site order.
//! A site whose document cannot be opened, or whose definition fails or
//! names nothing, is left unmarked and counted in a warning, never failing
//! the row.
use super::failure::LspFailure;
use super::recovery::get_locations;
use super::render::uri_to_path;
use super::scope::canonical;
use super::source::SourceCache;
use futures_util::{StreamExt, stream};
use octocode_engine::graph::GraphFactDeclaration;
use octocode_lsp::client::{LocationRequest, NativeLspClient, SnippetReadPolicy};
use octocode_lsp::types::LspCodeSnippet;
use octocode_runtime_base::execution::cancel::CancellationCheck;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A declaration's place: its canonical file and zero-based name line.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Place {
    pub(super) path: String,
    pub(super) line: u32,
}

impl Place {
    /// The place a server location names: its file, canonical, and its
    /// first line.
    pub(super) fn of_uri(uri: &str, line: u32) -> Self {
        Self {
            path: canonical(&uri_to_path(uri)),
            line,
        }
    }
}

/// A zero-based site a row lists: its file and position.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Site {
    pub(super) path: String,
    pub(super) line: u32,
    pub(super) character: u32,
}

/// What resolving the sites of a page asks the server with, and the
/// declarations a site that calls the anchor itself goes to.
pub(super) struct Dispatch<'a> {
    client: &'a NativeLspClient,
    snippet_policy: &'a SnippetReadPolicy,
    cancel: &'a dyn CancellationCheck,
    anchors: Vec<Place>,
}

/// The `through` of each site asked, in order, and how many sites the
/// server could not say the target of.
pub(super) struct Resolved {
    pub(super) through: Vec<Option<Value>>,
    pub(super) unresolved: usize,
}

impl<'a> Dispatch<'a> {
    /// The resolver for an anchor declared at `anchors`, when one of them is
    /// a method that is neither an interface member nor abstract: only such
    /// a method is reached through another declaration. `None` otherwise,
    /// and no site is asked about.
    pub(super) async fn for_anchor(
        (client, snippet_policy, cancel): (
            &'a NativeLspClient,
            &'a SnippetReadPolicy,
            &'a dyn CancellationCheck,
        ),
        sources: &mut SourceCache<'_>,
        anchors: Vec<Place>,
    ) -> Result<Option<Self>, LspFailure> {
        let mut parses = Parses::default();
        let mut concrete = false;
        for anchor in &anchors {
            if let Some(member) = parses.member_at(sources, cancel, anchor).await?
                && member.kind == "method"
                && member.line == anchor.line
                && !member.dispatched
            {
                concrete = true;
            }
        }
        Ok(concrete.then_some(Self {
            client,
            snippet_policy,
            cancel,
            anchors,
        }))
    }

    /// Each of `sites` resolved (see the module docs), each distinct site
    /// asked once. Nothing fails the row: a site whose request fails is left
    /// unmarked and counted, and once the request is cancelled no further
    /// site is asked.
    pub(super) async fn resolve(&self, sources: &mut SourceCache<'_>, sites: &[Site]) -> Resolved {
        // The distinct sites by file, files in first-seen order.
        let mut seen: HashSet<&Site> = HashSet::new();
        let mut files: Vec<(&str, Vec<&Site>)> = Vec::new();
        let mut file_of: HashMap<&str, usize> = HashMap::new();
        for site in sites {
            if !seen.insert(site) {
                continue;
            }
            let file = *file_of.entry(site.path.as_str()).or_insert_with(|| {
                files.push((site.path.as_str(), Vec::new()));
                files.len() - 1
            });
            files[file].1.push(site);
        }
        // A server that answers concurrently is asked about a batch of files
        // at once, each opened first; otherwise one file at a time, as the
        // server works through requests in order anyway.
        let width = if self.client.serves_requests_concurrently() {
            super::importers::CONCURRENT_FILE_VERIFICATIONS
        } else {
            1
        };
        let mut parses = Parses::default();
        let mut found: HashMap<&Site, Option<Option<Value>>> = HashMap::new();
        let mut cancelled = false;
        for batch in files.chunks(width) {
            if cancelled {
                break;
            }
            let mut asked = Vec::new();
            for (path, file_sites) in batch {
                match self.open(sources, path).await {
                    Ok(true) => asked.extend(file_sites.iter().copied()),
                    Ok(false) => {}
                    Err(_) => {
                        cancelled = true;
                        break;
                    }
                }
            }
            if cancelled {
                break;
            }
            let mut answers = stream::iter(asked)
                .map(|site| async move { (site, self.definition(site).await) })
                .buffered(width);
            let mut defined = Vec::new();
            while let Some((site, answer)) = answers.next().await {
                match answer {
                    Ok(targets) => defined.push((site, targets)),
                    Err(_) => {
                        cancelled = true;
                        break;
                    }
                }
            }
            drop(answers);
            for (site, targets) in defined {
                let through = match targets {
                    Some(targets) => match self.dispatched(sources, &mut parses, &targets).await {
                        Ok(through) => Some(through),
                        Err(_) => {
                            cancelled = true;
                            None
                        }
                    },
                    None => None,
                };
                found.insert(site, through);
            }
        }
        let mut through = Vec::with_capacity(sites.len());
        let mut unresolved = 0;
        for site in sites {
            match found.get(site).cloned().flatten() {
                Some(found) => through.push(found),
                None => {
                    unresolved += 1;
                    through.push(None);
                }
            }
        }
        Resolved {
            through,
            unresolved,
        }
    }

    /// Open `path` on the server, which answers at a position of a document
    /// it has open: false when its source cannot be read or opened. Only
    /// cancellation fails.
    async fn open(&self, sources: &mut SourceCache<'_>, path: &str) -> Result<bool, LspFailure> {
        let Some(source) = sources.get(path).await else {
            return Ok(false);
        };
        let opened = super::cancellable(
            self.cancel,
            self.client.open_document(path.to_owned(), &source.content),
        )
        .await?;
        Ok(opened.is_ok())
    }

    /// The server's definition targets at `site`, `None` when it names
    /// none or the request fails. Only cancellation fails.
    async fn definition(&self, site: &Site) -> Result<Option<Vec<LspCodeSnippet>>, LspFailure> {
        match get_locations(
            self.client,
            self.snippet_policy,
            self.cancel,
            LocationRequest::Definition,
            &site.path,
            site.line,
            site.character,
        )
        .await
        {
            Ok(found) if found.is_empty() => Ok(None),
            Ok(found) => Ok(Some(found)),
            Err(failure) if failure.is_cancelled() => Err(failure),
            Err(_) => Ok(None),
        }
    }

    /// The declaration a site whose definition is `found` dispatches
    /// through: `None` when it targets the anchor or a declaration that
    /// dispatches nothing. Only cancellation fails.
    async fn dispatched(
        &self,
        sources: &mut SourceCache<'_>,
        parses: &mut Parses,
        found: &[LspCodeSnippet],
    ) -> Result<Option<Value>, LspFailure> {
        let direct = found.iter().any(|target| {
            let path = canonical(&uri_to_path(&target.uri));
            self.anchors.iter().any(|anchor| {
                anchor.path == path
                    && (target.range.start.line..=target.range.end.line).contains(&anchor.line)
            })
        });
        if direct {
            return Ok(None);
        }
        for target in found {
            let place = Place::of_uri(&target.uri, target.range.start.line);
            if let Some(member) = parses.member_at(sources, self.cancel, &place).await?
                && member.dispatched
            {
                return Ok(Some(json!({
                    "symbolName": member.name,
                    "line": member.line + 1,
                    "path": place.path,
                })));
            }
        }
        Ok(None)
    }
}

/// What the declarations parse of the anchor's file says the anchor is.
pub(super) enum AnchorBinding {
    /// A declaration's own name: the anchor is declared here.
    Declared(Place),
    /// An import binding: it names a module-level symbol, never a method.
    Import,
    /// Any other use, or a file the parse cannot read: only the server's
    /// definition says what it names.
    Use,
}

/// What the zero-based anchor `(path, line, character)` is, by its file's
/// declarations parse, asking the server nothing.
pub(super) async fn anchor_binding(
    sources: &mut SourceCache<'_>,
    cancel: &dyn CancellationCheck,
    (path, line, character): (&str, u32, u32),
) -> Result<AnchorBinding, LspFailure> {
    let Some(source) = sources.get(path).await else {
        return Ok(AnchorBinding::Use);
    };
    let (file, text) = (path.to_owned(), Arc::clone(&source));
    let role = super::blocking_cancellable(cancel, move |_| {
        let document = octocode_tools_shared::declarations::file_document(&text.content, &file)?;
        Some(super::recovery::binding_role(&document, line, character))
    })
    .await?
    .flatten();
    Ok(match role.flatten() {
        Some(super::recovery::BindingRole::Declaration) => AnchorBinding::Declared(Place {
            path: canonical(path),
            line,
        }),
        Some(_) => AnchorBinding::Import,
        None => AnchorBinding::Use,
    })
}

/// The callable a declarations parse lists at a place.
struct Member {
    name: String,
    kind: String,
    /// Zero-based name line.
    line: u32,
    /// Declared in an interface or trait, or `abstract` or `virtual`: a
    /// call of it dispatches to an implementation.
    dispatched: bool,
}

/// The declarations parses one resolution reads, each file once.
#[derive(Default)]
struct Parses(HashMap<String, Option<Arc<octocode_engine::graph::GraphFactsDocument>>>);

/// Declaration kinds, and the words a declaration's header spells one with
/// (Go's `type T interface`), whose members a call dispatches through.
const DISPATCHING_HOLDERS: [&str; 3] = ["interface", "trait", "protocol"];

/// Words that declare a member abstract or virtual, or (`abstractmethod`)
/// the decorator that does.
const DISPATCHING_WORDS: [&str; 3] = ["abstract", "virtual", "abstractmethod"];

/// Whether the header of `declaration` in `content`, its first line through
/// its name line, spells one of `words` as a whole word.
fn header_says(content: &str, declaration: &GraphFactDeclaration, words: &[&str]) -> bool {
    let first = declaration.range.start.line;
    let name = declaration.selection_range.start.line.max(first);
    content
        .lines()
        .skip(usize::try_from(first).unwrap_or(usize::MAX))
        .take(usize::try_from(name - first).unwrap_or(0).saturating_add(1))
        .any(|line| {
            words.iter().any(|word| {
                octocode_engine::text::whole_word_starts(line, word)
                    .next()
                    .is_some()
            })
        })
}

/// Whether `inner`'s range lies within `outer`'s.
fn within(inner: &GraphFactDeclaration, outer: &GraphFactDeclaration) -> bool {
    let (start, end) = (&inner.range.start, &inner.range.end);
    (outer.range.start.line, outer.range.start.character) <= (start.line, start.character)
        && (end.line, end.character) <= (outer.range.end.line, outer.range.end.character)
}

impl Parses {
    /// The innermost method or function whose declaration spans `place`'s
    /// line, its name line preferred; `None` when the file cannot be read or
    /// parsed, or none does.
    async fn member_at(
        &mut self,
        sources: &mut SourceCache<'_>,
        cancel: &dyn CancellationCheck,
        place: &Place,
    ) -> Result<Option<Member>, LspFailure> {
        let Some(source) = sources.get(&place.path).await else {
            return Ok(None);
        };
        let document = match self.0.get(&place.path) {
            Some(document) => document.clone(),
            None => {
                let (path, text) = (place.path.clone(), Arc::clone(&source));
                let document = super::blocking_cancellable(cancel, move |_| {
                    octocode_tools_shared::declarations::file_document(&text.content, &path)
                })
                .await?
                .flatten();
                self.0.insert(place.path.clone(), document.clone());
                document
            }
        };
        let Some(document) = document else {
            return Ok(None);
        };
        let spans = |declaration: &&GraphFactDeclaration| {
            (declaration.range.start.line..=declaration.range.end.line).contains(&place.line)
        };
        let Some(declaration) = document
            .declarations
            .iter()
            .filter(|declaration| matches!(declaration.kind.as_str(), "method" | "function"))
            .filter(spans)
            .min_by_key(|declaration| {
                (
                    declaration.selection_range.start.line != place.line,
                    declaration.range.end.line - declaration.range.start.line,
                )
            })
        else {
            return Ok(None);
        };
        // The member's holder: the declaration its parse names, else the
        // innermost one around it.
        let holder = declaration
            .parent
            .as_ref()
            .and_then(|parent| {
                document
                    .declarations
                    .iter()
                    .find(|holder| holder.id == *parent)
            })
            .or_else(|| {
                document
                    .declarations
                    .iter()
                    .filter(|holder| holder.id != declaration.id && within(declaration, holder))
                    .min_by_key(|holder| holder.range.end.line - holder.range.start.line)
            });
        let held = holder.is_some_and(|holder| {
            DISPATCHING_HOLDERS.contains(&holder.kind.as_str())
                || header_says(&source.content, holder, &DISPATCHING_HOLDERS)
        });
        let written = header_says(&source.content, declaration, &DISPATCHING_WORDS);
        Ok(Some(Member {
            name: declaration.name.clone(),
            kind: declaration.kind.clone(),
            line: declaration.selection_range.start.line,
            dispatched: held || written,
        }))
    }
}

/// The warning of a page whose `unresolved` sites the server named no
/// target for: their `through` is unknown, not absent.
pub(super) fn unresolved_warning(unresolved: usize) -> Option<String> {
    (unresolved > 0).then(|| {
        format!(
            "The server named no target for {}: whether {} through an interface or abstract method is unknown.",
            octocode_engine::text::counted(
                u64::try_from(unresolved).unwrap_or(u64::MAX),
                "site",
                "sites"
            ),
            if unresolved == 1 { "it calls" } else { "they call" },
        )
    })
}

/// The zero-based site of a location row (LSP `uri` and `range`).
fn location_site(row: &Value) -> Option<Site> {
    let point = |field: &str| {
        row.pointer(&format!("/range/start/{field}"))
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
    };
    Some(Site {
        path: canonical(&uri_to_path(row.get("uri")?.as_str()?)),
        line: point("line")?,
        character: point("character")?,
    })
}

/// Mark each call or reference of a location `page` (internal rows: LSP
/// `uri`, `range`, `role`) with the declaration it reaches the anchor
/// through; the declarations and imports it lists call nothing. Returns how
/// many sites went unresolved.
pub(super) async fn mark_locations(
    page: &mut [Value],
    dispatch: &Dispatch<'_>,
    sources: &mut SourceCache<'_>,
) -> usize {
    let asked = page
        .iter()
        .enumerate()
        .filter(|(_, row)| matches!(row["role"].as_str(), Some("call" | "reference")))
        .filter_map(|(index, row)| Some((index, location_site(row)?)))
        .collect::<Vec<_>>();
    let sites = asked
        .iter()
        .map(|(_, site)| site.clone())
        .collect::<Vec<_>>();
    let resolved = dispatch.resolve(sources, &sites).await;
    for ((index, _), through) in asked.iter().zip(resolved.through) {
        if let (Some(through), Some(row)) = (through, page[*index].as_object_mut()) {
            row.insert("through".into(), through);
        }
    }
    resolved.unresolved
}

/// Mark each call site of a page of incoming call edges (`row.matches`:
/// `from` nodes and their one-based `fromRanges`) that reaches the anchor
/// through another declaration. Only level-1 edges call the anchor; a page
/// that is not all call edges is served as it is and left alone. Returns
/// how many sites went unresolved.
pub(super) async fn mark_call_sites(
    row: &mut Value,
    dispatch: &Dispatch<'_>,
    sources: &mut SourceCache<'_>,
) -> usize {
    let Some(items) = row.get_mut("matches").and_then(Value::as_array_mut) else {
        return 0;
    };
    if items.iter().any(|item| !item["from"].is_object()) {
        return 0;
    }
    let mut asked = Vec::new();
    for (item_index, item) in items.iter().enumerate() {
        if item["level"].as_u64().is_some_and(|level| level > 1) {
            continue;
        }
        let Some(path) = item.pointer("/from/path").and_then(Value::as_str) else {
            continue;
        };
        let path = canonical(path);
        for (range_index, range) in item["fromRanges"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let one_based = |field: &str| {
                range
                    .get(field)
                    .and_then(Value::as_u64)
                    .and_then(|value| value.checked_sub(1))
                    .and_then(|value| u32::try_from(value).ok())
            };
            if let (Some(line), Some(character)) = (one_based("line"), one_based("column")) {
                asked.push((
                    (item_index, range_index),
                    Site {
                        path: path.clone(),
                        line,
                        character,
                    },
                ));
            }
        }
    }
    let sites = asked
        .iter()
        .map(|(_, site)| site.clone())
        .collect::<Vec<_>>();
    let resolved = dispatch.resolve(sources, &sites).await;
    for (((item_index, range_index), _), through) in asked.iter().zip(resolved.through) {
        if let Some(through) = through
            && let Some(range) = items[*item_index]
                .get_mut("fromRanges")
                .and_then(|ranges| ranges.get_mut(*range_index))
                .and_then(Value::as_object_mut)
        {
            range.insert("through".into(), through);
        }
    }
    resolved.unresolved
}

mod implements;
pub(super) use implements::{declares, disclose_undispatched, implemented_members};

#[cfg(test)]
mod tests;
