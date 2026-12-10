use super::{BTreeMap, BTreeSet, DagTask, Result, TaskStatus, VecDeque, bail, ensure};
pub(super) fn validate_no_new_conflict(tasks: &BTreeMap<String, DagTask>, id: &str) -> Result<()> {
    if let Some((a, b, p)) = writer_conflicts(tasks)
        .into_iter()
        .find(|(a, b, _)| a == id || b == id)
    {
        bail!(
            "Writer conflict on `{p}` between `{a}` and `{b}`; inspect `status`, add `dependsOn`, or claim a disjoint task"
        );
    }
    Ok(())
}

pub(in crate::workspace::a2a) fn clean_path(raw: &str) -> String {
    raw.trim().replace('\\', "/").trim_matches('/').to_owned()
}

pub(in crate::workspace::a2a) fn paths_overlap(a: &str, b: &str) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && (a == b
            || a.strip_prefix(b).is_some_and(|s| s.starts_with('/'))
            || b.strip_prefix(a).is_some_and(|s| s.starts_with('/')))
}

pub(super) fn validate_graph(tasks: &BTreeMap<String, DagTask>) -> Result<()> {
    let mut in_degree: BTreeMap<&str, usize> = tasks.keys().map(|k| (k.as_str(), 0)).collect();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for task in tasks.values() {
        for dep in &task.depends_on {
            ensure!(
                tasks.contains_key(dep),
                "Task `{}` depends on missing task `{dep}`",
                task.id
            );
            ensure!(
                dep != &task.id,
                "Task `{}` cannot depend on itself",
                task.id
            );
            *in_degree.get_mut(task.id.as_str()).expect("registered") += 1;
            dependents
                .entry(dep.as_str())
                .or_default()
                .push(task.id.as_str());
        }
    }
    let mut queue: VecDeque<&str> = in_degree
        .iter()
        .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
        .collect();
    let mut visited = 0usize;
    while let Some(node) = queue.pop_front() {
        visited += 1;
        if let Some(children) = dependents.get(node) {
            for &child in children {
                let deg = in_degree.get_mut(child).expect("registered");
                *deg -= 1;
                if *deg == 0 {
                    queue.push_back(child);
                }
            }
        }
    }
    ensure!(visited == tasks.len(), "Task dependency cycle detected");
    Ok(())
}

fn reaches(tasks: &BTreeMap<String, DagTask>, from: &str, target: &str) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack = vec![from];
    while let Some(curr) = stack.pop() {
        if curr == target {
            return true;
        }
        if let Some(t) = tasks.get(curr) {
            for dep in &t.depends_on {
                if seen.insert(dep.as_str()) {
                    stack.push(dep.as_str());
                }
            }
        }
    }
    false
}

pub(super) fn writer_conflicts(tasks: &BTreeMap<String, DagTask>) -> Vec<(String, String, String)> {
    let active: Vec<&DagTask> = tasks
        .values()
        .filter(|t| !matches!(t.status, TaskStatus::Completed | TaskStatus::Failed))
        .collect();
    let mut conflicts = Vec::new();
    for (i, a) in active.iter().enumerate() {
        for b in &active[i + 1..] {
            let same_explicit_owner = a.owner.is_some() && a.owner == b.owner;
            if same_explicit_owner || reaches(tasks, &a.id, &b.id) || reaches(tasks, &b.id, &a.id) {
                continue;
            }
            if let Some(overlap) = a
                .paths
                .iter()
                .find(|pa| b.paths.iter().any(|pb| paths_overlap(pa, pb)))
            {
                conflicts.push((a.id.clone(), b.id.clone(), overlap.clone()));
            }
        }
    }
    conflicts
}
