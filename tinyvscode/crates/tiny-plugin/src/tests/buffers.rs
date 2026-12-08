//! Guest buffer ownership: a reply stays valid until the next export call and its memory is
//! reused, and the host allocates input buffers only for an export that will take them back.

use std::path::{Path, PathBuf};

use super::examples::RadarMockHost;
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
pub(super) fn pages_across_repeats(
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

    let mut radar =
        Plugin::from_folder(&example("plugin-radar"), Box::new(RadarMockHost::new())).unwrap();
    let (warm, end) = pages_across_repeats(&mut radar, |p| {
        format!("{:?}", p.view("radar.panel").unwrap())
    });
    assert_eq!(
        end, warm,
        "radar view: guest pages grew from {warm} to {end}"
    );
    let large_ctx = format!("branch=main\nnotes={}\n", "x".repeat(8 * 1024));
    let (warm, end) =
        pages_across_repeats(&mut radar, |p| p.run("radar.scan", &large_ctx).unwrap());
    assert_eq!(
        end, warm,
        "radar run: guest pages grew from {warm} to {end}"
    );
    let large_event =
        serde_json::json!({ "path": "src/lib.rs", "pad": "y".repeat(8 * 1024) }).to_string();
    let (warm, end) = pages_across_repeats(&mut radar, |p| {
        p.event("editor:saved", &large_event).unwrap();
        "ok".to_owned()
    });
    assert_eq!(
        end, warm,
        "radar event: guest pages grew from {warm} to {end}"
    );
    let large_args = serde_json::json!({ "tag": "FIXME", "pad": "z".repeat(8 * 1024) });
    let (warm, end) = pages_across_repeats(&mut radar, |p| {
        p.agent_tool("scan_markers", &large_args).unwrap()
    });
    assert_eq!(
        end, warm,
        "radar agent_tool: guest pages grew from {warm} to {end}"
    );
}

const PACKED_PROBE: &str = r#"
  (module
    (memory (export "memory") 1)
    (data (i32.const 16) "hello")
    (data (i32.const 32) "a\ffz")
    (func (export "tiny_alloc") (param $len i32) (result i32) (i32.const 0))
    (func (export "tiny_run") (param $cp i32) (param $cl i32) (param $xp i32) (param $xl i32) (result i64)
      (local $k i32)
      (local.set $k (i32.load8_u (local.get $cp)))
      (if (result i64) (i32.eq (local.get $k) (i32.const 48)) ;; '0' -> empty
        (then (i64.const 0))
        (else (if (result i64) (i32.eq (local.get $k) (i32.const 49)) ;; '1' -> valid UTF-8
          (then (i64.or (i64.shl (i64.const 16) (i64.const 32)) (i64.const 5)))
          (else (if (result i64) (i32.eq (local.get $k) (i32.const 50)) ;; '2' -> invalid UTF-8
            (then (i64.or (i64.shl (i64.const 32) (i64.const 32)) (i64.const 3)))
            (else (if (result i64) (i32.eq (local.get $k) (i32.const 51)) ;; '3' -> MAX_OUTPUT_BYTES + 1
              (then (i64.const 4194305))
              (else (if (result i64) (i32.eq (local.get $k) (i32.const 52)) ;; '4' -> past end
                (then (i64.or (i64.shl (i64.const 65530) (i64.const 32)) (i64.const 16)))
                (else ;; '5' -> u32::MAX offset overflow
                  (i64.or (i64.shl (i64.const 4294967295) (i64.const 32)) (i64.const 16))
                )
              ))
            ))
          ))
        ))
      )
    ))
"#;

#[test]
fn read_packed_handles_empty_valid_lossy_oversized_and_out_of_bounds_replies() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        "name = \"packed\"\napi = 2\n[[command]]\nid = \"packed.run\"\ntitle = \"Run\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("plugin.wasm"),
        wat::parse_str(PACKED_PROBE).unwrap(),
    )
    .unwrap();
    let mut plugin = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();

    assert_eq!(plugin.run("0", "").unwrap(), "");
    assert_eq!(plugin.run("1", "").unwrap(), "hello");
    assert_eq!(plugin.run("2", "").unwrap(), "a\u{FFFD}z");

    let err = format!("{:#}", plugin.run("3", "").unwrap_err());
    assert!(err.contains(&crate::MAX_OUTPUT_BYTES.to_string()), "{err}");

    let err = format!("{:#}", plugin.run("4", "").unwrap_err());
    assert!(err.contains("outside its memory"), "{err}");

    let err = format!("{:#}", plugin.run("5", "").unwrap_err());
    assert!(err.contains("outside its memory"), "{err}");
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

#[test]
fn multi_memory_module_is_refused_by_store_limits() {
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(
        dir.path().join("plugin.toml"),
        "name = \"multi\"\napi = 2\n[[command]]\nid = \"multi.run\"\ntitle = \"Run\"\n",
    )
    .unwrap();
    let multi_mem = r#"
        (module
            (memory (export "memory") 1)
            (memory 1)
            (func (export "tiny_alloc") (param i32) (result i32) i32.const 0)
            (func (export "tiny_run") (param i32 i32 i32 i32) (result i64) i64.const 0)
        )
    "#;
    std::fs::write(
        dir.path().join("plugin.wasm"),
        wat::parse_str(multi_mem).unwrap(),
    )
    .unwrap();
    let mut plugin = Plugin::from_folder(dir.path(), Box::new(NoHost)).unwrap();
    assert!(
        plugin.run("multi.run", "").is_err(),
        "multi-memory Wasm module must be rejected by StoreLimits::memories(1)"
    );
}
