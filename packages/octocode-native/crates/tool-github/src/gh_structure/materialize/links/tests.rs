use super::*;

fn entry(path: &str, kind: EntryKind) -> TreeEntry {
    TreeEntry {
        path: path.to_owned(),
        kind,
        size: None,
        oid: None,
    }
}

/// The direct text of a link names the folder or file it reaches from the
/// link's own folder, and climbs no further than the repository root.
#[test]
fn a_direct_text_climbs_only_the_folders_of_the_link() {
    for (link, target, text) in [
        ("a", "b", "b"),
        ("a/b/link", "a/b/c", "c"),
        ("a/b/link", "a/c/d", "../c/d"),
        ("a/b/link", "x", "../../x"),
        ("a/b/link", "a", ".."),
        ("a/link", "a", "."),
        ("a/link", "", ".."),
        ("link", "", "."),
    ] {
        assert_eq!(direct(link, target), text, "{link} -> {target}");
        let climbs = text.split('/').filter(|step| *step == "..").count();
        assert!(climbs <= link.matches('/').count());
    }
}

/// A path longer than the systems follow ends, however the links nest.
#[test]
fn nested_links_end() {
    let links = (0..64)
        .map(|at| {
            (
                format!("l{at}"),
                format!("l{next}/../l{next}", next = at + 1),
            )
        })
        .collect::<Vec<_>>();
    let mut entries = links
        .iter()
        .map(|(path, _)| entry(path, EntryKind::Link))
        .collect::<Vec<_>>();
    entries.push(entry("l64", EntryKind::File));
    let selected = Selected::new(
        &entries,
        &MaterializeSkips::default(),
        links
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect(),
    );
    assert_eq!(selected.follow("l0", &links[0].1), Reach::Nowhere);
    assert_eq!(selected.follow("x", "l64"), Reach::Held("l64".to_owned()));
}
