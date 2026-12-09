//! Read metadata first, then open only the chosen descriptor.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead, BufReader, Read, Seek},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use crate::skills::HEADER_LIMIT;
use sha2::{Digest, Sha256};
const BODY_LIMIT: u64 = 1024 * 1024;
const INDEX_BYTES: usize = 32 * 1024;
type Entry = ([u8; 32], String, String);
static CACHE: LazyLock<Mutex<BTreeMap<PathBuf, Entry>>> = LazyLock::new(Mutex::default);

use crate::skills::confined;
mod resource;
mod workspace_mcp;
pub use workspace_mcp::serve_workspace_skills;

/// One validated local skill descriptor. Discovering it reads only its metadata.
#[derive(Clone, serde::Serialize)]
pub struct LocalSkill {
    pub id: String,
    pub name: String,
    pub path: String,
    pub description: String,
    #[serde(skip)]
    pub descriptor: PathBuf,
}

/// Returns all discoverable local skills. The caller must establish workspace trust.
pub fn local_skill_catalog(workspace: &Path, personal: &Path) -> Vec<LocalSkill> {
    local_entries(roots(workspace, personal))
}

pub(in crate::agent) fn selected_id<'a>(
    workspace: &Path,
    personal: &Path,
    draft: &'a str,
) -> Option<&'a str> {
    let id = draft.split_whitespace().next()?.strip_prefix('/')?;
    let (label, name) = id.split_once('/')?;
    let recognized = roots(workspace, personal)
        .iter()
        .any(|(origin, ..)| *origin == label);
    (recognized
        && !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
    .then_some(id)
}

fn metadata(file: &File, path: &Path) -> Result<(String, String)> {
    let mut lines = BufReader::new(file.take(HEADER_LIMIT)).lines();
    ensure!(
        lines.next().transpose()?.as_deref() == Some("---"),
        "Missing skill metadata"
    );
    let mut header = String::new();
    for line in lines {
        let line = line?;
        if line == "---" {
            let digest: [u8; 32] = Sha256::digest(header.as_bytes()).into();
            if let Some((_, name, description)) = CACHE
                .lock()
                .expect("skill cache")
                .get(path)
                .filter(|(previous, ..)| previous == &digest)
            {
                return Ok((name.clone(), description.clone()));
            }
            let directory = path
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .context("Invalid skill directory")?;
            let (name, description) = frontmatter(&header, directory)?;
            let mut cache = CACHE.lock().expect("skill cache");
            if cache.len() >= 4096 {
                cache.clear();
            }
            cache.insert(path.to_owned(), (digest, name.clone(), description.clone()));
            return Ok((name, description));
        }
        header.push_str(&line);
        header.push('\n');
    }
    anyhow::bail!("Skill frontmatter is missing its terminator or exceeds the header limit")
}

fn frontmatter(header: &str, directory: &str) -> Result<(String, String)> {
    let value = crate::skills::parse_header(header, directory)?;
    Ok((
        value["name"].as_str().context("Missing name")?.into(),
        value["description"]
            .as_str()
            .context("Missing description")?
            .into(),
    ))
}
pub(super) fn lookup(
    workspace: &Path,
    personal: &Path,
    id: Option<&str>,
    activate: bool,
    args: &Value,
) -> Result<Value> {
    from_roots(roots(workspace, personal), id, activate, args)
}

pub(super) fn skill_revision(
    workspace: &Path,
    personal: &Path,
    id: &str,
    resource_path: Option<&str>,
) -> Result<String> {
    let (origin, name) = id.split_once('/').context("Invalid skill ID")?;
    ensure!(
        Path::new(name).file_name().and_then(|x| x.to_str()) == Some(name),
        "Invalid skill ID"
    );
    let all = roots(workspace, personal);
    let (_, anchor, folder) = all
        .iter()
        .find(|(label, ..)| *label == origin)
        .context("Unknown skill origin")?;
    let skill_dir = Path::new(folder).join(name);
    let file = confined::descriptor(anchor, &skill_dir)?;
    let mut hasher = Sha256::new();
    let mut bytes = Vec::new();
    file.take(BODY_LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= BODY_LIMIT,
        "Skill descriptor exceeds 1 MiB"
    );
    hasher.update(&bytes);
    if let Some(rel) = resource_path {
        ensure!(
            !rel.contains(['\\', ':', '\0'])
                && rel
                    .split('/')
                    .all(|part| !part.is_empty() && part != "." && part != ".."),
            "Use a canonical bundle-relative resource path"
        );
        let res_file = confined::resource(anchor, &skill_dir.join(rel))?;
        let meta = res_file.metadata()?;
        hasher.update([0]);
        hasher.update(meta.len().to_le_bytes());
        let mut sample = Vec::new();
        res_file.take(BODY_LIMIT).read_to_end(&mut sample)?;
        hasher.update(&sample);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn roots(workspace: &Path, personal: &Path) -> Vec<(&'static str, PathBuf, &'static str)> {
    let mut roots = workspace_roots(workspace);
    roots.push(("personal", personal.to_owned(), "skills"));
    if let Some(home) = std::env::home_dir() {
        roots.push(("user", home.clone(), ".agents/skills"));
        roots.push(("claude", home.clone(), ".claude/skills"));
        roots.push(("cursor", home.clone(), ".cursor/skills"));
        roots.push(("codex", home, ".codex/skills"));
    }
    roots
}

fn workspace_roots(workspace: &Path) -> Vec<(&'static str, PathBuf, &'static str)> {
    vec![
        ("workspace", workspace.to_owned(), ".agents/skills"),
        ("workspace-skills", workspace.to_owned(), "skills"),
        ("workspace-agent", workspace.to_owned(), ".agent/skills"),
    ]
}

fn from_roots(
    roots: Vec<(&str, PathBuf, &str)>,
    id: Option<&str>,
    activate: bool,
    args: &Value,
) -> Result<Value> {
    if activate {
        return activate_skill(&roots, id.context("Missing skill ID")?, args);
    }
    let list = local_entries(roots);
    let offset = usize::try_from(args["offset"].as_u64().unwrap_or(0))?;
    let limit = usize::try_from(args["limit"].as_u64().unwrap_or(50))?;
    ensure!((1..=100).contains(&limit), "Invalid page size");
    let next = offset.saturating_add(limit);
    let total = list.len();
    Ok(
        json!({"skills":list.into_iter().skip(offset).take(limit).collect::<Vec<_>>(),"total":total,"next_offset":(next<total).then_some(next)}),
    )
}

fn activate_skill(roots: &[(&str, PathBuf, &str)], id: &str, args: &Value) -> Result<Value> {
    let (origin, name) = id.split_once('/').context("Invalid skill ID")?;
    let (_, anchor, folder) = roots
        .iter()
        .find(|(label, ..)| *label == origin)
        .context("Unknown skill origin")?;
    ensure!(
        Path::new(name).file_name().and_then(|x| x.to_str()) == Some(name),
        "Invalid skill ID"
    );
    let relative = Path::new(folder).join(name);
    let mut file = confined::descriptor(anchor, &relative)?;
    metadata(&file, &anchor.join(&relative).join("SKILL.md"))?;
    if let Some(path) = args["path"].as_str() {
        return resource::read(anchor, &relative, id, path, args);
    }
    file.rewind()?;
    let mut content = String::new();
    file.take(BODY_LIMIT + 1).read_to_string(&mut content)?;
    ensure!(
        content.len() as u64 <= BODY_LIMIT,
        "Skill descriptor exceeds 1 MiB"
    );
    Ok(
        json!({"id":id,"path":relative.join("SKILL.md"),"sha256":hex::encode(Sha256::digest(content.as_bytes())),"instructions":content}),
    )
}

fn local_entries(roots: Vec<(&str, PathBuf, &str)>) -> Vec<LocalSkill> {
    let mut list = Vec::new();
    for (origin, anchor, folder) in roots {
        let path = anchor.join(folder);
        let Ok(entries) = std::fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().into_string().ok() else {
                continue;
            };
            let Ok(file) = confined::descriptor(&anchor, &Path::new(folder).join(&name)) else {
                continue;
            };
            let descriptor = entry.path().join("SKILL.md");
            if let Ok((title, description)) = metadata(&file, &descriptor) {
                list.push(LocalSkill {
                    id: format!("{origin}/{name}"),
                    name: title,
                    description,
                    path: format!("{folder}/{name}/SKILL.md"),
                    descriptor,
                });
            }
        }
    }
    // Give workspace skills first place in a bounded prefix. list_skills uses this same order.
    list.sort_by(|a, b| {
        let rank = |row: &LocalSkill| !row.id.starts_with("workspace");
        rank(a).cmp(&rank(b)).then_with(|| a.id.cmp(&b.id))
    });
    list
}

pub(in crate::agent) fn prompt_catalog(
    workspace: &Path,
    personal: &Path,
) -> Result<Option<String>> {
    let entries = serde_json::to_value(local_skill_catalog(workspace, personal))?;
    Ok(prefix_text(entries.as_array().expect("skill index")))
}

fn prefix_text(list: &[Value]) -> Option<String> {
    use std::fmt::Write as _;

    if list.is_empty() {
        return None;
    }
    // Reserve most of the context for the user's task. Every omitted row is still available by offset.
    let mut text = String::from("Skills (metadata only; call skill(id) to load SKILL.md):\n");
    for (offset, entry) in list.iter().enumerate() {
        let row = entry.to_string();
        // Leave room for the continuation and the decimal offset.
        if text.len() + row.len() + 1 > INDEX_BYTES - 64 {
            write!(text, "More skills: call skill with offset {offset}.").expect("write to String");
            break;
        }
        text.push_str(&row);
        text.push('\n');
    }
    Some(text)
}

#[cfg(test)]
mod tests;
