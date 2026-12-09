//! Multi-agent dependency DAG, atomic task claiming, writer-conflict detector, and transitive
//! `stale` propagation shared by `A2AHub` and `--agent-mcp` (`agent_tasks`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
    Failed,
    Stale,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DagTask {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goals: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kpis: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    #[serde(default)]
    pub status: TaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Strict `validate.rs`-compatible item schema for `tasks[]`.
#[must_use]
pub fn task_item_schema() -> Value {
    let str_list = |max: usize| json!({"type": "array", "maxItems": max, "items": {"type": "string", "minLength": 1}});
    json!({
        "type": "object",
        "required": ["id", "title"],
        "additionalProperties": false,
        "properties": {
            "id": {"type": "string", "minLength": 1},
            "title": {"type": "string", "minLength": 1},
            "owner": {"type": "string"},
            "paths": str_list(16),
            "dependsOn": str_list(16),
            "goals": {"type": "string"},
            "kpis": str_list(12),
            "references": str_list(16),
            "status": {"type": "string", "enum": ["pending", "in_progress", "completed", "failed", "stale"]},
            "summary": {"type": "string"}
        }
    })
}

#[derive(Clone, Default)]
pub struct TaskBoard {
    pub tasks: BTreeMap<String, DagTask>,
}

impl TaskBoard {
    pub fn apply(&mut self, args: &Value, default_owner: Option<&str>) -> Result<Value> {
        let action = args
            .get("taskAction")
            .or_else(|| args.get("action"))
            .and_then(Value::as_str)
            .unwrap_or("status");
        match action {
            "set" => self.apply_set(args),
            "claim" => self.apply_claim(args, default_owner),
            "update" => self.apply_update(args),
            "changed" => self.apply_changed(args),
            "clear" => {
                self.tasks.clear();
                Ok(self.snapshot(None))
            }
            "status" | "tasks" => Ok(self.snapshot(None)),
            other => bail!("Unsupported task DAG action `{other}`"),
        }
    }

    fn apply_set(&mut self, args: &Value) -> Result<Value> {
        let raw = args["tasks"]
            .as_array()
            .context("`set` requires `tasks` array")?;
        let mut next = BTreeMap::new();
        for item in raw {
            let mut task: DagTask =
                serde_json::from_value(item.clone()).context("Invalid task entry")?;
            let clean_id = task.id.trim().to_owned();
            let clean_title = task.title.trim().to_owned();
            task.id = clean_id;
            task.title = clean_title;
            ensure!(
                !task.id.is_empty() && !task.title.is_empty(),
                "Task requires non-empty `id` and `title`"
            );
            task.paths = task
                .paths
                .into_iter()
                .map(|p| clean_path(&p))
                .filter(|p| !p.is_empty())
                .collect();
            ensure!(
                next.insert(task.id.clone(), task).is_none(),
                "Duplicate task `id`"
            );
        }
        validate_graph(&next)?;
        self.tasks = next;
        Ok(self.snapshot(None))
    }

    fn apply_claim(&mut self, args: &Value, default_owner: Option<&str>) -> Result<Value> {
        let owner = args
            .get("owner")
            .and_then(Value::as_str)
            .or(default_owner)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .context("`claim` requires a non-empty `owner`")?;
        let ready = self.ready_ids();
        let target_id = if let Some(explicit) = args.get("taskId").and_then(Value::as_str) {
            let task = self
                .tasks
                .get(explicit)
                .with_context(|| format!("Unknown task `{explicit}`"))?;
            if task.status == TaskStatus::InProgress && task.owner.as_deref() != Some(owner) {
                bail!(
                    "Task `{explicit}` is already in progress by `{}`",
                    task.owner.as_deref().unwrap_or("unknown")
                );
            }
            ensure!(
                ready.iter().any(|r| r == explicit)
                    || (task.status == TaskStatus::InProgress
                        && task.owner.as_deref() == Some(owner)),
                "Task `{explicit}` is blocked by dependencies or writer conflicts"
            );
            explicit.to_owned()
        } else {
            ready
                .into_iter()
                .find(|id| {
                    self.tasks
                        .get(id)
                        .is_some_and(|t| t.owner.is_none() || t.owner.as_deref() == Some(owner))
                })
                .context("No ready unclaimed tasks available")?
        };
        let task = self.tasks.get_mut(&target_id).expect("verified target_id");
        task.owner = Some(owner.to_owned());
        task.status = TaskStatus::InProgress;
        validate_no_new_conflict(&self.tasks, &target_id)?;
        let mut snap = self.snapshot(None);
        snap["claimed"] = json!(target_id);
        Ok(snap)
    }

    fn apply_update(&mut self, args: &Value) -> Result<Value> {
        let id = args["taskId"]
            .as_str()
            .context("`update` requires `taskId`")?;
        let status_val = args
            .get("taskStatus")
            .or_else(|| args.get("status"))
            .cloned()
            .context("`update` requires `taskStatus` (or `status`)")?;
        let status: TaskStatus =
            serde_json::from_value(status_val).context("Invalid task `status`")?;
        let task = self
            .tasks
            .get_mut(id)
            .with_context(|| format!("Unknown task `{id}`"))?;
        task.status = status;
        if let Some(owner) = args.get("owner").and_then(Value::as_str) {
            task.owner = (!owner.trim().is_empty()).then(|| owner.trim().to_owned());
        }
        if let Some(summary) = args.get("summary").and_then(Value::as_str) {
            task.summary = (!summary.trim().is_empty()).then(|| summary.trim().to_owned());
        }
        Ok(self.snapshot(None))
    }

    fn apply_changed(&mut self, args: &Value) -> Result<Value> {
        let mut seeds = BTreeSet::new();
        if let Some(tid) = args.get("taskId").and_then(Value::as_str) {
            ensure!(self.tasks.contains_key(tid), "Unknown task `{tid}`");
            seeds.insert(tid.to_owned());
        }
        if let Some(raw_path) = args.get("path").and_then(Value::as_str) {
            let target = clean_path(raw_path);
            for (id, t) in &self.tasks {
                if t.paths.iter().any(|p| paths_overlap(p, &target)) {
                    seeds.insert(id.clone());
                }
            }
        }
        ensure!(!seeds.is_empty(), "Pass `taskId` or `path` to `changed`");
        let stale = self.mark_downstream_stale(&seeds);
        Ok(self.snapshot(Some(stale)))
    }

    fn mark_downstream_stale(&mut self, seeds: &BTreeSet<String>) -> Vec<String> {
        let mut queue: VecDeque<String> = seeds.iter().cloned().collect();
        let mut visited = seeds.clone();
        let mut marked = Vec::new();
        while let Some(curr) = queue.pop_front() {
            for (id, task) in &self.tasks {
                if task.depends_on.iter().any(|d| d == &curr) && visited.insert(id.clone()) {
                    queue.push_back(id.clone());
                }
            }
        }
        for id in &visited {
            if !seeds.contains(id)
                && let Some(t) = self.tasks.get_mut(id)
                && matches!(t.status, TaskStatus::Completed | TaskStatus::InProgress)
            {
                t.status = TaskStatus::Stale;
                marked.push(id.clone());
            }
        }
        marked
    }

    #[must_use]
    pub fn ready_ids(&self) -> Vec<String> {
        let conflicts = writer_conflicts(&self.tasks);
        let conflicted: BTreeSet<&str> = conflicts
            .iter()
            .flat_map(|(a, b, _)| [a.as_str(), b.as_str()])
            .collect();
        self.tasks
            .values()
            .filter(|t| matches!(t.status, TaskStatus::Pending | TaskStatus::Stale))
            .filter(|t| {
                !conflicted.contains(t.id.as_str())
                    && t.depends_on.iter().all(|dep| {
                        self.tasks
                            .get(dep)
                            .is_some_and(|d| d.status == TaskStatus::Completed)
                    })
            })
            .map(|t| t.id.clone())
            .collect()
    }

    #[must_use]
    pub fn snapshot(&self, newly_stale: Option<Vec<String>>) -> Value {
        let conflicts = writer_conflicts(&self.tasks);
        let ready = self.ready_ids();
        let ready_set: BTreeSet<&str> = ready.iter().map(String::as_str).collect();
        let blocked: Vec<String> = self
            .tasks
            .values()
            .filter(|t| {
                matches!(t.status, TaskStatus::Pending | TaskStatus::Stale)
                    && !ready_set.contains(t.id.as_str())
            })
            .map(|t| t.id.clone())
            .collect();
        let conflict_rows: Vec<Value> = conflicts
            .into_iter()
            .map(|(a, b, p)| json!({"tasks": [a, b], "path": p}))
            .collect();
        let mut out = json!({
            "tasks": self.tasks.values().collect::<Vec<_>>(),
            "ready": ready,
            "blocked": blocked,
            "writerConflicts": conflict_rows,
        });
        if let Some(stale) = newly_stale {
            out["stale"] = json!(stale);
        }
        out
    }
}

fn validate_no_new_conflict(tasks: &BTreeMap<String, DagTask>, id: &str) -> Result<()> {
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

pub(super) fn clean_path(raw: &str) -> String {
    raw.trim().replace('\\', "/").trim_matches('/').to_owned()
}

pub(super) fn paths_overlap(a: &str, b: &str) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && (a == b
            || a.strip_prefix(b).is_some_and(|s| s.starts_with('/'))
            || b.strip_prefix(a).is_some_and(|s| s.starts_with('/')))
}

fn validate_graph(tasks: &BTreeMap<String, DagTask>) -> Result<()> {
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

fn writer_conflicts(tasks: &BTreeMap<String, DagTask>) -> Vec<(String, String, String)> {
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
