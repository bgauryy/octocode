//! Read metadata first, then open only the chosen descriptor.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead, BufReader, Read, Seek},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::SystemTime,
};

use crate::skills::HEADER_LIMIT;
const BODY_LIMIT: u64 = 1024 * 1024;
type Entry = (SystemTime, u64, String, String);
static CACHE: LazyLock<Mutex<BTreeMap<PathBuf, Entry>>> = LazyLock::new(Mutex::default);

use crate::skills::confined;
mod resource;

fn metadata(file: &File, path: &Path) -> Result<(String, String)> {
    let info = file.metadata()?;
    let stamp = info.modified()?;
    if let Some((_, _, name, description)) = CACHE
        .lock()
        .expect("skill cache")
        .get(path)
        .filter(|(t, size, ..)| *t == stamp && *size == info.len())
    {
        return Ok((name.clone(), description.clone()));
    }
    let mut lines = BufReader::new(file.take(HEADER_LIMIT)).lines();
    ensure!(
        lines.next().transpose()?.as_deref() == Some("---"),
        "Missing skill metadata"
    );
    let mut header = String::new();
    for line in lines {
        let line = line?;
        if line == "---" {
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
            cache.insert(
                path.to_owned(),
                (stamp, info.len(), name.clone(), description.clone()),
            );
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
    let mut roots = vec![
        ("workspace", workspace.to_owned(), ".agents/skills"),
        ("workspace-skills", workspace.to_owned(), "skills"),
        ("workspace-agent", workspace.to_owned(), ".agent/skills"),
        ("personal", personal.to_owned(), "skills"),
    ];
    if let Some(home) = std::env::home_dir() {
        roots.push(("user", home.clone(), ".agents/skills"));
        roots.push(("codex", home, ".codex/skills"));
    }
    from_roots(roots, id, activate, args)
}

fn from_roots(
    roots: Vec<(&str, PathBuf, &str)>,
    id: Option<&str>,
    activate: bool,
    args: &Value,
) -> Result<Value> {
    let mut list = Vec::new();
    for (origin, anchor, folder) in roots {
        if activate {
            let id = id.context("Missing skill ID")?;
            let Some(name) = id.strip_prefix(&format!("{origin}/")) else {
                continue;
            };
            ensure!(
                Path::new(name).file_name().and_then(|x| x.to_str()) == Some(name),
                "Invalid skill ID"
            );
            let relative = Path::new(folder).join(name);
            let mut file = confined::descriptor(&anchor, &relative)?;
            metadata(&file, &anchor.join(&relative).join("SKILL.md"))?;
            if let Some(path) = args["path"].as_str() {
                return resource::read(&anchor, &relative, id, path, args);
            }
            file.rewind()?;
            let mut content = String::new();
            file.take(BODY_LIMIT + 1).read_to_string(&mut content)?;
            ensure!(
                content.len() as u64 <= BODY_LIMIT,
                "Skill descriptor exceeds 1 MiB"
            );
            return Ok(json!({"id":id,"instructions":content}));
        }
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
            if let Ok((title, description)) = metadata(&file, &entry.path().join("SKILL.md")) {
                list.push(
                    json!({"id":format!("{origin}/{name}"),"name":title,"description":description}),
                );
            }
        }
    }
    ensure!(!activate, "Unknown skill origin");
    list.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    let offset = usize::try_from(args["offset"].as_u64().unwrap_or(0))?;
    let limit = usize::try_from(args["limit"].as_u64().unwrap_or(50))?;
    ensure!((1..=100).contains(&limit), "Invalid page size");
    let next = offset.saturating_add(limit);
    let total = list.len();
    Ok(
        json!({"skills":list.into_iter().skip(offset).take(limit).collect::<Vec<_>>(),"total":total,"next_offset":(next<total).then_some(next)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> tempfile::TempDir {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-direct-tests");
        std::fs::create_dir_all(&root).unwrap();
        tempfile::tempdir_in(root).unwrap()
    }
    #[test]
    fn lists_only_metadata_then_activates_current_descriptor() {
        let dir = fixture();
        let skill = dir.path().join(".agents/skills/qa");
        std::fs::create_dir_all(&skill).unwrap();
        let broken = skill.parent().unwrap().join("invalid");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(
            broken.join("SKILL.md"),
            "---\nname: invalid\ndescription: [\n---\n",
        )
        .unwrap();
        let file = skill.join("SKILL.md");
        let content =
            "---\nname: qa\ndescription: >-\n  Check\n  this skill.\n---\nPrivate instructions\n";
        std::fs::write(&file, content).unwrap();
        let read = |id: Option<&str>| {
            from_roots(
                vec![("workspace", dir.path().to_owned(), ".agents/skills")],
                id,
                id.is_some(),
                &json!({}),
            )
        };
        assert_eq!(
            read(None).unwrap()["skills"],
            json!([{"id":"workspace/qa","name":"qa","description":"Check this skill."}])
        );
        assert_eq!(read(Some("workspace/qa")).unwrap()["instructions"], content);
        std::fs::write(&file, content.replace("this skill.", "its metadata.")).unwrap();
        assert_eq!(
            read(None).unwrap()["skills"][0]["description"],
            "Check its metadata."
        );
        assert!(read(Some("workspace/../qa")).is_err());
    }
    #[test]
    fn workspace_directories_preserve_distinct_qualified_ids() {
        let dir = fixture();
        for folder in [".agent/skills", ".agents/skills", "skills"] {
            let skill = dir.path().join(folder).join("qa");
            std::fs::create_dir_all(&skill).unwrap();
            std::fs::write(
                skill.join("SKILL.md"),
                format!("---\nname: qa\ndescription: Probe {folder}\n---\n{folder}"),
            )
            .unwrap();
        }
        let personal = dir.path().join("personal");
        for (origin, folder) in [
            ("workspace-agent", ".agent/skills"),
            ("workspace", ".agents/skills"),
            ("workspace-skills", "skills"),
        ] {
            let id = format!("{origin}/qa");
            let got = lookup(dir.path(), &personal, Some(&id), true, &json!({})).unwrap();
            assert!(got["instructions"].as_str().unwrap().ends_with(folder));
        }
    }
    #[test]
    fn yaml_validates_the_top_level_fields_and_standard_limits() {
        let yaml = "name: review-code\ndescription: \"Read: \\\"tests\\\"\"\nmetadata:\n  name: forged\n  description: nested\n";
        assert_eq!(
            frontmatter(yaml, "review-code").unwrap().1,
            "Read: \"tests\""
        );
        assert_eq!(
            frontmatter(
                "name: x\ndescription: |-\n  First line\n  Second line\n",
                "x"
            )
            .unwrap()
            .1,
            "First line\nSecond line"
        );
        for invalid in [
            "Upper",
            "-start",
            "end-",
            "double--dash",
            "folder/name",
            &"a".repeat(65),
        ] {
            assert!(frontmatter(&format!("name: {invalid}\ndescription: test"), invalid).is_err());
        }
        assert!(frontmatter("metadata: {name: x, description: forged}", "x").is_err());
        assert!(frontmatter("name: x\ndescription: test", "other").is_err());
        assert!(frontmatter("name: x\ndescription: first\ndescription: second", "x").is_err());
        assert!(frontmatter(&format!("name: x\ndescription: {}", "a".repeat(1025)), "x").is_err());
        assert!(frontmatter("name: x\ndescription: &one valid\nother: [*one, *one]", "x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinked_descriptor_directory_or_origin() {
        use std::os::unix::fs::symlink;
        let dir = fixture();
        let origin = dir.path().join("skills");
        let skill = origin.join("qa");
        std::fs::create_dir_all(&skill).unwrap();
        let outside = dir.path().join("secret");
        std::fs::write(&outside, "private").unwrap();
        symlink(outside, skill.join("SKILL.md")).unwrap();
        symlink(&skill, origin.join("linked")).unwrap();
        symlink(origin, dir.path().join("linked-root")).unwrap();
        for path in ["skills/qa", "skills/linked", "linked-root/qa"] {
            assert!(confined::descriptor(dir.path(), Path::new(path)).is_err());
        }
    }
}
