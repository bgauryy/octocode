//! Workspace-isolated chunked repository memory store (`redb` + hybrid BM25/vector RRF + JIT
//! live citation verification).
//!
//! Stores atomic knowledge chunks (`<= 512` chunks/workspace, `<= 1,024` chars/fact) keyed by ID
//! in `<home>/agent-memory/<workspace_sha256>.redb`, verifying cited `path[:line]` anchors against
//! the live workspace tree on every read so stale memories self-heal.

mod citations;
pub mod hybrid;

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
pub(crate) use citations::looks_like_secret;
use citations::{parse_citation, validate_chunk_id, verify_citations};
use redb::{
    ConcurrencyMode, Database, ReadableDatabase, ReadableTable, ReadableTableMetadata,
    TableDefinition,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const CHUNKS: TableDefinition<&str, &[u8]> = TableDefinition::new("repo_memory_chunks_v1");
pub const MAX_CHUNKS_PER_REPO: usize = 512;
pub const MAX_TOPIC_CHARS: usize = 160;
pub const MAX_FACT_CHARS: usize = 1_024;
pub const MAX_CITATIONS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    Architecture,
    Convention,
    Invariant,
    Pitfall,
    Workflow,
    Decision,
}

impl MemoryKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Architecture => "architecture",
            Self::Convention => "convention",
            Self::Invariant => "invariant",
            Self::Pitfall => "pitfall",
            Self::Workflow => "workflow",
            Self::Decision => "decision",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryChunk {
    pub id: String,
    pub kind: MemoryKind,
    pub topic: String,
    pub fact: String,
    pub citations: Vec<String>,
    pub vector: Vec<i8>,
    pub updated_at: u64,
    pub hits: u32,
}

pub struct UpsertInput<'a> {
    pub id: &'a str,
    pub kind: MemoryKind,
    pub topic: &'a str,
    pub fact: &'a str,
    pub citations: &'a [String],
    pub secret: Option<&'a str>,
}

pub struct SearchInput<'a> {
    pub query: &'a str,
    pub kind: Option<MemoryKind>,
    pub path: Option<&'a str>,
    pub limit: usize,
}

pub struct RepoMemoryStore {
    db: Database,
    workspace: std::path::PathBuf,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl RepoMemoryStore {
    pub fn open(personal_home: &Path, workspace_root: &Path) -> Result<Self> {
        let canon_ws = workspace_root
            .canonicalize()
            .unwrap_or_else(|_| workspace_root.to_path_buf());
        let shared_repo = crate::a2a::coordination_root(&canon_ws);
        let dir = personal_home.join("agent-memory");
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        builder.create(&dir)?;
        let hash = hex::encode(Sha256::digest(shared_repo.to_string_lossy().as_bytes()));
        let db_path = dir.join(format!("{}.redb", &hash[..32]));
        let db = Database::builder()
            .set_concurrency_mode(ConcurrencyMode::MultiWriter)
            .create(&db_path)
            .context("Could not open workspace memory store")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(&db_path, fs::Permissions::from_mode(0o600));
        }
        Ok(Self {
            db,
            workspace: canon_ws,
        })
    }

    pub fn upsert(&self, input: &UpsertInput<'_>) -> Result<Value> {
        let id = validate_chunk_id(input.id)?;
        let topic = input.topic.trim();
        let fact = input.fact.trim();
        ensure!(
            !topic.is_empty() && topic.chars().count() <= MAX_TOPIC_CHARS,
            "`topic` must be 1..={MAX_TOPIC_CHARS} characters"
        );
        ensure!(
            !fact.is_empty() && fact.chars().count() <= MAX_FACT_CHARS,
            "`fact` must be 1..={MAX_FACT_CHARS} characters (store atomic chunks, not full documents)"
        );
        ensure!(
            input.citations.len() <= MAX_CITATIONS,
            "`citations` accepts at most {MAX_CITATIONS} `path` or `path:line` anchors"
        );
        ensure!(
            !looks_like_secret(topic, input.secret)
                && !looks_like_secret(fact, input.secret)
                && !input
                    .citations
                    .iter()
                    .any(|c| looks_like_secret(c, input.secret)),
            "Refusing to store secrets or credentials in repository memory"
        );
        let mut clean_citations = Vec::with_capacity(input.citations.len());
        for raw in input.citations {
            let trimmed = raw.trim();
            ensure!(
                !trimmed.is_empty() && trimmed.len() <= 240,
                "Invalid citation anchor"
            );
            let (rel, _) = parse_citation(trimmed);
            crate::paths::check_relative(rel)?;
            clean_citations.push(trimmed.to_owned());
        }

        let vector = hybrid::embed_chunk(topic, input.kind.as_str(), fact, &clean_citations);
        let now = now_secs();
        let txn = self.db.begin_write()?;
        let status_view;
        {
            let mut table = txn.open_table(CHUNKS)?;
            let prior_hits = table
                .get(id.as_str())?
                .and_then(|g| serde_json::from_slice::<MemoryChunk>(g.value()).ok())
                .map_or(0, |c| c.hits);

            if prior_hits == 0
                && usize::try_from(table.len()?).unwrap_or(usize::MAX) >= MAX_CHUNKS_PER_REPO
                && let Some(victim) = eviction_victim(&table)?
            {
                let _ = table.remove(victim.as_str())?;
            }

            let chunk = MemoryChunk {
                id: id.clone(),
                kind: input.kind,
                topic: topic.to_owned(),
                fact: fact.to_owned(),
                citations: clean_citations,
                vector,
                updated_at: now,
                hits: prior_hits,
            };
            status_view = self.render_chunk(&chunk, None);
            let encoded = serde_json::to_vec(&chunk)?;
            table.insert(id.as_str(), encoded.as_slice())?;
        }
        txn.commit()?;
        Ok(json!({ "saved": true, "chunk": status_view }))
    }

    pub fn delete(&self, raw_id: &str) -> Result<Value> {
        let id = validate_chunk_id(raw_id)?;
        let txn = self.db.begin_write()?;
        let removed = {
            let mut table = txn.open_table(CHUNKS)?;
            table.remove(id.as_str())?.is_some()
        };
        txn.commit()?;
        Ok(json!({ "deleted": removed, "id": id }))
    }

    pub fn list(&self, kind: Option<MemoryKind>, offset: usize, limit: usize) -> Result<Value> {
        let mut chunks = self.load_all()?;
        if let Some(k) = kind {
            chunks.retain(|c| c.kind == k);
        }
        chunks.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let total = chunks.len();
        let cap = limit.clamp(1, 50);
        let page: Vec<Value> = chunks
            .into_iter()
            .skip(offset)
            .take(cap)
            .map(|c| self.render_chunk(&c, None))
            .collect();
        let next = offset + page.len();
        let mut out = json!({ "chunks": page, "total": total });
        if next < total {
            out["nextOffset"] = json!(next);
        }
        Ok(out)
    }

    pub fn search(&self, input: &SearchInput<'_>) -> Result<Value> {
        let q = input.query.trim();
        if q.is_empty() {
            bail!(
                "Provide a non-empty `query` on `memory` `action: \"search\"` (or use `action: \"list\"`)"
            );
        }
        let mut chunks = self.load_all()?;
        if let Some(k) = input.kind {
            chunks.retain(|c| c.kind == k);
        }
        let path_filter = input.path.map(str::trim).filter(|s| !s.is_empty());
        let docs: Vec<hybrid::IndexedDoc<'_>> = chunks
            .iter()
            .enumerate()
            .map(|(index, c)| {
                let combined = format!(
                    "{} {} {} {} {}",
                    c.topic,
                    c.topic,
                    c.kind.as_str(),
                    c.fact,
                    c.citations.join(" ")
                );
                let path_boost = path_filter.is_some_and(|p| {
                    c.citations.iter().any(|cite| {
                        cite.starts_with(p) || p.starts_with(cite.split(':').next().unwrap_or(""))
                    })
                });
                hybrid::IndexedDoc {
                    index,
                    tokens: hybrid::tokenize(&combined),
                    vector: &c.vector,
                    path_boost,
                    updated_at: c.updated_at,
                }
            })
            .collect();

        let ranked = hybrid::hybrid_rank(q, &docs);
        let total_ranked = ranked.len();
        let cap = input.limit.clamp(1, 50);
        let top: Vec<(usize, f64)> = ranked.into_iter().take(cap).collect();
        if !top.is_empty() {
            self.bump_hits(
                &top.iter()
                    .map(|&(i, _)| chunks[i].id.as_str())
                    .collect::<Vec<_>>(),
            );
        }
        let rows: Vec<Value> = top
            .into_iter()
            .map(|(idx, score)| self.render_chunk(&chunks[idx], Some(score)))
            .collect();
        Ok(json!({
            "chunks": rows,
            "matched": rows.len(),
            "totalRanked": total_ranked,
            "hasMore": total_ranked > rows.len(),
        }))
    }

    fn load_all(&self) -> Result<Vec<MemoryChunk>> {
        let txn = self.db.begin_read()?;
        let Ok(table) = txn.open_table(CHUNKS) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for item in table.iter()? {
            let (_, val) = item?;
            if let Ok(chunk) = serde_json::from_slice::<MemoryChunk>(val.value()) {
                out.push(chunk);
            }
        }
        Ok(out)
    }

    fn bump_hits(&self, ids: &[&str]) {
        let Ok(txn) = self.db.begin_write() else {
            return;
        };
        if let Ok(mut table) = txn.open_table(CHUNKS) {
            for &id in ids {
                let next = table
                    .get(id)
                    .ok()
                    .flatten()
                    .and_then(|g| serde_json::from_slice::<MemoryChunk>(g.value()).ok())
                    .and_then(|mut chunk| {
                        chunk.hits = chunk.hits.saturating_add(1);
                        serde_json::to_vec(&chunk).ok()
                    });
                if let Some(bytes) = next {
                    let _ = table.insert(id, bytes.as_slice());
                }
            }
        }
        let _ = txn.commit();
    }

    fn render_chunk(&self, chunk: &MemoryChunk, score: Option<f64>) -> Value {
        let (status, broken) = verify_citations(&self.workspace, &chunk.citations);
        let mut row = json!({
            "id": chunk.id,
            "kind": chunk.kind,
            "topic": chunk.topic,
            "fact": chunk.fact,
            "citations": chunk.citations,
            "citationStatus": status,
            "updatedAt": chunk.updated_at,
        });
        if !broken.is_empty() {
            row["staleCitations"] = json!(broken);
        }
        if let Some(s) = score {
            row["score"] = json!((s * 10_000.0).round() / 10_000.0);
        }
        row
    }
}

fn eviction_victim(table: &redb::Table<'_, &str, &[u8]>) -> Result<Option<String>> {
    let mut worst: Option<(u64, String)> = None;
    for item in table.iter()? {
        let (k, v) = item?;
        let rank = serde_json::from_slice::<MemoryChunk>(v.value()).map_or(0, |c| {
            c.updated_at.saturating_add(u64::from(c.hits) * 3_600)
        });
        if worst.as_ref().is_none_or(|(w, _)| rank < *w) {
            worst = Some((rank, k.value().to_owned()));
        }
    }
    Ok(worst.map(|(_, id)| id))
}

#[cfg(test)]
mod tests;
