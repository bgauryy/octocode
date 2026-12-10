//! Opt-in real-engine measurements; timings are observations, never flaky test thresholds.
use std::path::Path;
use std::time::Instant;

use crate::{NoHost, Plugin, eval_pure};

fn measure(mut call: impl FnMut(), count: usize) -> (u128, u128) {
    let mut samples = Vec::with_capacity(count);
    for _ in 0..count {
        let start = Instant::now();
        call();
        samples.push(start.elapsed().as_nanos());
    }
    samples.sort_unstable();
    (samples[count / 2], samples[count * 95 / 100])
}

#[test]
#[ignore = "release Wasm profiling; run explicitly with --ignored --nocapture"]
fn profile_real_wasm_calls_and_lifetimes() {
    let modules: Vec<_> = (0..40)
        .map(|id| {
            wat::parse_str(format!(
                r#"(module (global i32 (i32.const {id}))
                    (memory (export "memory") 1)
                    (data (i32.const 0) "{{}}")
                    (func (export "alloc") (param i32) (result i32) i32.const 8)
                    (func (export "eval") (param i32 i32) (result i64) i64.const 2))"#
            ))
            .unwrap()
        })
        .collect();
    let mut index = 0;
    let cold = measure(
        || {
            assert_eq!(eval_pure(&modules[index], "{}").unwrap(), "{}");
            index += 1;
        },
        modules.len(),
    );
    assert_eq!(eval_pure(&modules[0], "{}").unwrap(), "{}");
    let warm = measure(
        || assert_eq!(eval_pure(&modules[0], "{}").unwrap(), "{}"),
        2_000,
    );
    let large = "x".repeat(60 << 10);
    let copied = measure(
        || assert_eq!(eval_pure(&modules[0], &large).unwrap(), "{}"),
        1_000,
    );
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugin-summary");
    let mut plugin = Plugin::from_folder(&folder, Box::new(NoHost)).unwrap();
    let expected = plugin.run("summary", "branch=main\n").unwrap();
    assert!(!expected.is_empty());
    let initial_pages = plugin.memory_pages().unwrap();
    let persistent = measure(
        || assert_eq!(plugin.run("summary", "branch=main\n").unwrap(), expected),
        2_000,
    );
    assert_eq!(plugin.memory_pages(), Some(initial_pages));
    let lifecycle = measure(
        || {
            let mut plugin = Plugin::from_folder(&folder, Box::new(NoHost)).unwrap();
            assert_eq!(plugin.run("summary", "branch=main\n").unwrap(), expected);
        },
        100,
    );
    eprintln!(
        "WASM_PROFILE_NS cold_median_p95={cold:?} warm_fresh_store={warm:?} input_60k={copied:?} persistent_plugin={persistent:?} load_call_drop={lifecycle:?} stable_guest_pages={initial_pages}"
    );
}
