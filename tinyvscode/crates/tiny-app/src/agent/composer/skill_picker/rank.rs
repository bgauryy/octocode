//! The order of the `/` list. With nothing typed: the chat's commands, then the workspace's
//! skills, then the others, as groups. With a query: the names that match, ranked as Quick
//! Open ranks file names (start, then anywhere, then letters in order), then the rows whose
//! description holds the query.
use crate::editor::files::ranked_matches;
use crate::shell::overlay::marks;

use super::super::picker::Row;

/// One candidate as the list sees it.
pub(super) struct Candidate<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub origin: &'a str,
    pub icon: &'static str,
    pub group: u8,
}

/// The candidates' indices for `query`, best first, each with whether its name matched (else
/// its description did). A candidate that matches nowhere is left out.
pub(super) fn order(candidates: &[Candidate<'_>], query: &str) -> Vec<(usize, bool)> {
    if query.is_empty() {
        let mut all: Vec<(usize, bool)> =
            (0..candidates.len()).map(|index| (index, true)).collect();
        all.sort_by_key(|&(index, _)| candidates[index].group);
        return all;
    }
    let names = candidates.iter().map(|candidate| candidate.name);
    let mut found: Vec<(usize, bool)> = ranked_matches(query, names, usize::MAX)
        .into_iter()
        .map(|(index, _)| (index, true))
        .collect();
    let lower = query.to_lowercase();
    let described: Vec<(usize, bool)> = (0..candidates.len())
        .filter(|index| !found.iter().any(|(named, _)| named == index))
        .filter(|&index| {
            candidates[index]
                .description
                .to_lowercase()
                .contains(&lower)
        })
        .map(|index| (index, false))
        .collect();
    found.extend(described);
    found
}

/// The row of `candidate` for `query`: its name marked where the query matched it when it
/// was `named` (see [`order`]), else its description marked; grouped only while nothing is
/// typed.
pub(super) fn row(candidate: &Candidate<'_>, query: &str, named: bool) -> Row {
    Row {
        icon: Some((candidate.icon, tiny_ui::file_icons::Tint::Dim)),
        title: candidate.name.to_owned(),
        marks: if named {
            marks(query, candidate.name)
        } else {
            Vec::new()
        },
        detail: candidate.description.to_owned(),
        detail_marks: if named {
            Vec::new()
        } else {
            marks(query, candidate.description)
        },
        trailing: candidate.origin.to_owned(),
        group: if query.is_empty() { candidate.group } else { 0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate<'a>(name: &'a str, description: &'a str, group: u8) -> Candidate<'a> {
        Candidate {
            name,
            description,
            origin: if group == 1 { "workspace" } else { "personal" },
            icon: tiny_ui::file_icons::PACKAGE,
            group,
        }
    }

    #[test]
    fn names_rank_before_descriptions_and_groups_hold_only_while_nothing_is_typed() {
        let all = [
            candidate("documentation", "Write or review a README", 2),
            candidate("research", "How code works", 1),
            candidate("release-notes", "Notes from merged changes", 1),
            candidate("brainstorm", "Find ideas", 2),
        ];
        let names = |query: &str| -> Vec<&str> {
            order(&all, query)
                .into_iter()
                .map(|(index, _)| all[index].name)
                .collect()
        };
        assert_eq!(
            names(""),
            ["research", "release-notes", "documentation", "brainstorm"]
        );
        assert_eq!(names("re"), ["release-notes", "research", "documentation"]);
        assert_eq!(names("rlsn"), ["release-notes"], "letters in order");
        assert!(names("zzz").is_empty());
        let groups: Vec<u8> = order(&all, "")
            .into_iter()
            .map(|(index, named)| row(&all[index], "", named).group)
            .collect();
        assert_eq!(
            groups,
            [1, 1, 2, 2],
            "a hairline parts project and personal"
        );
        assert_eq!(
            row(&all[2], "re", true).group,
            row(&all[0], "re", false).group
        );
        // A description hit is marked in its description, not as letters of its name.
        assert_eq!(order(&all, "re").last(), Some(&(0, false)));
    }

    #[test]
    fn a_name_hit_is_marked_in_the_name_and_a_description_hit_in_the_description() {
        let notes = candidate("release-notes", "Notes from merged changes", 1);
        let row_hit = row(&notes, "rel", true);
        assert_eq!(row_hit.title, "release-notes");
        assert_eq!(row_hit.marks, [std::ops::Range { start: 0, end: 3 }]);
        assert!(row_hit.detail_marks.is_empty());
        assert_eq!(row_hit.trailing, "workspace");
        let docs = candidate("documentation", "Write or review a README", 2);
        let described = row(&docs, "readme", false);
        assert!(described.marks.is_empty());
        assert_eq!(
            described.detail_marks,
            [std::ops::Range { start: 18, end: 24 }]
        );
    }
}
