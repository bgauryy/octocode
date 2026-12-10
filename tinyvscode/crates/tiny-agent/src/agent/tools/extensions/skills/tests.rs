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
        json!([{"id":"workspace/qa","name":"qa","description":"Check this skill.","path":".agents/skills/qa/SKILL.md"}])
    );
    assert_eq!(read(Some("workspace/qa")).unwrap()["instructions"], content);
    let original_time = file.metadata().unwrap().modified().unwrap();
    std::fs::write(&file, content.replace("Check", "Track")).unwrap();
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(original_time)
        .unwrap();
    assert_eq!(
        read(None).unwrap()["skills"][0]["description"],
        "Track this skill."
    );
    assert!(read(Some("workspace/../qa")).is_err());
}
#[test]
fn index_contains_whole_descriptions_and_a_resumable_offset() {
    let rows: Vec<_> = (0..100).map(|i| json!({"id":format!("workspace/s{i:02}"),"path":format!("skills/s{i:02}/SKILL.md"),"description":"a".repeat(1000)})).collect();
    let index = prefix_text(&rows).unwrap();
    let listed = index
        .lines()
        .skip(1)
        .take_while(|row| row.starts_with('{'))
        .count();
    assert!(listed > 0 && listed < rows.len());
    assert!(index.len() <= INDEX_BYTES);
    assert!(index.ends_with(&format!("offset {listed}.")));
    assert_eq!(
        serde_json::from_str::<Value>(index.lines().nth(listed).unwrap()).unwrap(),
        rows[listed - 1]
    );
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

#[test]
fn feature_lab_skill_requires_a_discovery_root() {
    let dir = fixture();
    let descriptor = include_str!(
        "../../../../../../../examples/plugin-all-features/skills/feature-lab/SKILL.md"
    );
    let bundled = dir.path().join("plugins/all-features/skills/feature-lab");
    std::fs::create_dir_all(&bundled).unwrap();
    std::fs::write(bundled.join("SKILL.md"), descriptor).unwrap();
    let roots = || vec![("personal", dir.path().to_owned(), "skills")];
    assert!(local_entries(roots()).is_empty());
    let installed = dir.path().join("skills/feature-lab");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::copy(bundled.join("SKILL.md"), installed.join("SKILL.md")).unwrap();
    let listed = from_roots(roots(), None, false, &json!({})).unwrap();
    assert_eq!(listed["skills"][0]["id"], "personal/feature-lab");
    assert!(listed["skills"][0].get("instructions").is_none());
    let loaded = from_roots(roots(), Some("personal/feature-lab"), true, &json!({})).unwrap();
    assert_eq!(loaded["instructions"], descriptor);
}
