//! Guest buffer ownership: a reply stays valid until the next export call and its memory is
//! reused, and the host allocates input buffers only for an export that will take them back.

use std::path::{Path, PathBuf};

use crate::{NoHost, Plugin};

/// Calls before the guest's allocator reaches its steady state.
const WARM_UP: usize = 100;
/// Identical calls after warm-up; each must leave committed guest memory unchanged.
const REPEATS: usize = 1_000;

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
}

/// Runs `call` `WARM_UP + REPEATS` times on one instance, checks every reply against the first,
/// and returns the committed guest pages after warm-up and at the end.
fn pages_across_repeats(
    plugin: &mut Plugin,
    mut call: impl FnMut(&mut Plugin) -> String,
) -> (u64, u64) {
    let first = call(plugin);
    assert!(!first.is_empty(), "the first reply is empty");
    for _ in 0..WARM_UP {
        assert_eq!(call(plugin), first);
    }
    let warm = plugin.memory_pages().expect("the module runs");
    for round in 0..REPEATS {
        assert_eq!(call(plugin), first, "reply {round} after warm-up differs");
    }
    (warm, plugin.memory_pages().expect("the module runs"))
}

#[test]
fn example_replies_reuse_guest_memory_after_warm_up() {
    let mut panel = Plugin::from_folder(&example("plugin-panel"), Box::new(NoHost)).unwrap();
    let (warm, end) = pages_across_repeats(&mut panel, |p| {
        format!("{:?}", p.view("panel.review").unwrap())
    });
    assert_eq!(
        end, warm,
        "panel view: guest pages grew from {warm} to {end}"
    );
    let (warm, end) =
        pages_across_repeats(&mut panel, |p| p.notification("review", "approve").unwrap());
    assert_eq!(
        end, warm,
        "panel notification: pages grew from {warm} to {end}"
    );

    let mut summary = Plugin::from_folder(&example("plugin-summary"), Box::new(NoHost)).unwrap();
    let (warm, end) = pages_across_repeats(&mut summary, |p| {
        p.run("summary", "branch=main\nstaged=src/a.rs\nchanged=b.toml\n")
            .unwrap()
    });
    assert_eq!(
        end, warm,
        "summary run: guest pages grew from {warm} to {end}"
    );

    let mut todo = Plugin::from_folder(&example("plugin-todo"), Box::new(NoHost)).unwrap();
    let (warm, end) =
        pages_across_repeats(&mut todo, |p| format!("{:?}", p.view("todo.list").unwrap()));
    assert_eq!(
        end, warm,
        "todo view: guest pages grew from {warm} to {end}"
    );
}

/// A module whose allocator traps: any input written for an export would surface that trap.
const TRAPPING_ALLOC: &str = r#"
  (module
    (memory (export "memory") 1)
    (func (export "tiny_alloc") (param $len i32) (result i32)
      unreachable))
"#;

#[test]
fn host_allocates_no_inputs_for_a_missing_export() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        "name = \"bare\"\napi = 2\n[[command]]\nid = \"bare.run\"\ntitle = \"Run\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("plugin.wasm"),
        wat::parse_str(TRAPPING_ALLOC).unwrap(),
    )
    .unwrap();
    let mut plugin = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();
    for _ in 0..3 {
        let err = format!("{:#}", plugin.view("bare.view").unwrap_err());
        assert!(err.contains("does not export `tiny_view`"), "{err}");
    }
}
