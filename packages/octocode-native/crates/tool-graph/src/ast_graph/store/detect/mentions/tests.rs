use super::*;
use octocode_engine::cpu;
use std::collections::HashSet;
use std::sync::Mutex;

fn word_set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn mention_scan_honors_cpu_budget_share_and_reuses_persistent_workers() {
    let dir = tempfile::tempdir().expect("tempdir");
    for idx in 0..16 {
        std::fs::write(
            dir.path().join(format!("m_{idx:02}.ts")),
            format!("export const v{idx} = mod.targetCall({idx});\n"),
        )
        .expect("write");
    }
    let stems = BTreeSet::new();
    let names = word_set(&["targetCall"]);
    let cores = cpu::host_cores();

    // 1. Saturated CpuBudget (share == 1) restricts scan_mentions to 1 worker thread.
    let busy = (0..cores * 2)
        .map(|_| cpu::host().enter())
        .collect::<Vec<_>>();
    assert_eq!(cpu::host().share(), 1);
    let single_threads = Mutex::new(HashSet::new());
    let hits = scan_mentions(dir.path(), &stems, &names, &|| {
        single_threads
            .lock()
            .expect("lock")
            .insert(std::thread::current().id());
        false
    })
    .expect("scan");
    drop(busy);
    assert_eq!(hits.qualified.get("targetCall").map(Vec::len), Some(16));
    assert_eq!(
        single_threads.into_inner().expect("threads").len(),
        1,
        "saturated CpuBudget (share == 1) must run mention scan on 1 thread"
    );

    // 2. Twenty consecutive scans reuse persistent CpuPool worker threads
    // (`octocode-cpu-*`, <= host_cores() total; `stopped` is also polled on `caller_thread`
    // during directory walk and scan entry/exit).
    let caller_thread = std::thread::current().id();
    let pool_threads = Mutex::new(HashSet::new());
    for _ in 0..20 {
        let scanned = scan_mentions(dir.path(), &stems, &names, &|| {
            let cur = std::thread::current();
            if cur.id() != caller_thread {
                assert!(
                    cur.name().is_some_and(|n| n.starts_with("octocode-cpu-")),
                    "off-caller mention worker must run on octocode-cpu-*, got {:?}",
                    cur.name()
                );
                pool_threads.lock().expect("lock").insert(cur.id());
            }
            false
        })
        .expect("scan");
        assert_eq!(scanned.qualified.get("targetCall").map(Vec::len), Some(16));
    }
    let distinct = pool_threads.into_inner().expect("threads").len();
    assert!(
        distinct <= cores,
        "20 mention scans used {distinct} pool worker threads (> {cores} host cores)"
    );
}
