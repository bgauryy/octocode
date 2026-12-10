//! Release-profile microbenchmarks and 30-cycle workspace switch/evict retention check.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use eframe::egui::{self, Id, text_edit::TextEditState};
use tiny_core::agent::acp::AcpEvent;
use tiny_core::config::{Store, WorkspaceSpec};

use crate::app::{App, Msg, Tab};
use crate::editor::buffer::PieceBuffer;
use crate::editor::files::{Editor, Node, best_matches};
use crate::editor::highlight::{Language, State as LexState, language};

fn median_u128(mut samples: Vec<u128>) -> u128 {
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn current_rss_kib() -> u64 {
    let pid = std::process::id().to_string();
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()
        .and_then(|out| String::from_utf8_lossy(&out.stdout).trim().parse().ok())
        .unwrap_or(0)
}

fn bench_quick_open_and_positions() -> (u128, u128, u128, u128, String) {
    let paths: Vec<String> = (0..200_000)
        .map(|i| {
            format!(
                "repos/svc-{}/crates/pkg-{}/src/module_{i}.rs",
                i % 60,
                i % 250
            )
        })
        .collect();
    let mut qo_samples = Vec::new();
    for _ in 0..9 {
        let t0 = Instant::now();
        let top = best_matches("s", paths.iter().map(String::as_str), 40);
        std::hint::black_box(top);
        qo_samples.push(t0.elapsed().as_micros());
    }

    let mut sixteen_mib = String::with_capacity(16_800_000);
    for i in 0..340_000 {
        let _ = writeln!(
            sixteen_mib,
            "pub fn compute_row_{i:06}(v: usize) -> usize {{ v + 1 }}"
        );
    }
    sixteen_mib.truncate(16 << 20);
    let pbuf = PieceBuffer::from_text(&sixteen_mib);
    let tail_char = pbuf.len_chars() - 120;
    let _ = pbuf.snapshot();

    let (mut pb_ns, mut ascii_ns, mut arc_ns) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..21 {
        let t0 = Instant::now();
        std::hint::black_box(pbuf.char_to_position(tail_char));
        pb_ns.push(t0.elapsed().as_nanos());

        let t1 = Instant::now();
        std::hint::black_box(tiny_core::lsp::position_of(&sixteen_mib, tail_char));
        ascii_ns.push(t1.elapsed().as_nanos());

        let t2 = Instant::now();
        std::hint::black_box(pbuf.snapshot());
        arc_ns.push(t2.elapsed().as_nanos());
    }
    (
        median_u128(qo_samples),
        median_u128(pb_ns),
        median_u128(ascii_ns),
        median_u128(arc_ns),
        sixteen_mib,
    )
}

fn bench_ui_store_and_highlight(
    base: &Path,
    sixteen_mib: &str,
) -> (u128, usize, f64, u64, u128, f64, u128) {
    let tree_dir = base.join("tree-3k");
    std::fs::create_dir_all(&tree_dir).unwrap();
    for i in 0..3_000 {
        std::fs::write(tree_dir.join(format!("item_{i:04}.rs")), "").unwrap();
    }
    let mut tree = Node::root(&tree_dir);
    let ctx = tiny_ui::typeface::test_context();
    let mut tree_us = Vec::new();
    let mut shapes_emitted = 0usize;
    for _ in 0..9 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 220.0),
            )),
            ..Default::default()
        };
        let t0 = Instant::now();
        let mut out = ctx.run_ui(input, |ui| {
            tiny_ui::scroll::vertical()
                .max_height(200.0)
                .show(ui, |ui| {
                    let _ = tree.show_inline(ui);
                });
        });
        tree_us.push(t0.elapsed().as_micros());
        shapes_emitted = out.shapes.len();
        out.textures_delta.clear();
    }

    let store_dir = base.join("store");
    let (store, _) = Store::open(&store_dir).unwrap();
    let ansi = b"\x1b[38;2;120;180;240mCompiling crate_x v0.1.0 (/workspace/crates/x)\x1b[0m\r\n"
        .repeat(1_850);
    let ansi_slice = &ansi[..128 << 10];
    let t_snap0 = Instant::now();
    for id in 1..=64u64 {
        store.save_terminal_snapshot(id, ansi_slice).unwrap();
    }
    let snap_64_ms = t_snap0.elapsed().as_secs_f64() * 1000.0;
    let redb_bytes = std::fs::metadata(store_dir.join("state.redb"))
        .unwrap()
        .len();

    let deep = base.join("a/b/c/d/e/f/g/h/i/j/k/l");
    std::fs::create_dir_all(&deep).unwrap();
    store.trust(&base.join("a/b")).unwrap();
    let mut trust_us = Vec::new();
    for _ in 0..21 {
        let t0 = Instant::now();
        assert!(store.is_trusted(&deep).unwrap());
        trust_us.push(t0.elapsed().as_micros());
    }

    let rust_lang: &Language = language(Path::new("x.rs")).unwrap();
    let sample_lines: Vec<&str> = sixteen_mib.lines().take(100_000).collect();
    let t_tok0 = Instant::now();
    let mut st = LexState::Code;
    for &ln in &sample_lines {
        st = rust_lang.line(ln, st).1;
    }
    std::hint::black_box(st);
    let tokenize_100k_ms = t_tok0.elapsed().as_secs_f64() * 1000.0;

    let mut term_view = crate::terminal::view::TermView::default();
    let font = egui::FontId::monospace(13.0);
    let fg = egui::Color32::WHITE;
    let runs: Vec<String> = (0..200)
        .map(|i| format!("cargo test --locked pkg_{i:03} ... ok"))
        .collect();
    let mut warm = ctx.run_ui(egui::RawInput::default(), |ui| {
        for r in &runs {
            std::hint::black_box(term_view.cached_run_galley(ui, r, &font, fg));
        }
    });
    warm.textures_delta.clear();
    let mut term_us = Vec::new();
    for _ in 0..15 {
        let t0 = Instant::now();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for r in &runs {
                std::hint::black_box(term_view.cached_run_galley(ui, r, &font, fg));
            }
        });
        term_us.push(t0.elapsed().as_micros());
        out.textures_delta.clear();
    }
    (
        median_u128(tree_us),
        shapes_emitted,
        snap_64_ms,
        redb_bytes,
        median_u128(trust_us),
        tokenize_100k_ms,
        median_u128(term_us),
    )
}

fn init_stub_git(dir: &Path) {
    std::fs::create_dir_all(dir.join(".git/objects")).unwrap();
    std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
}

fn bench_workspace_retention_cycles(base: &Path) -> (usize, Vec<(usize, u64)>) {
    let ws0 = base.join("ws_0");
    init_stub_git(&ws0);
    let mut app = App::for_test(base.join("app-home"), ws0, true);
    let mut cycle_rss = Vec::new();
    let mut tracked_ids = Vec::new();
    for c in 1..=30usize {
        let dir = base.join(format!("ws_{c}"));
        init_stub_git(&dir);
        let fpath = dir.join("lib.rs");
        std::fs::write(&fpath, "pub fn seed() -> usize { 1 }\n".repeat(400)).unwrap();
        app.switch_workspace(WorkspaceSpec::SingleFolder(dir));
        let mut ed = Editor::open(&fpath).unwrap();
        let text_id = Id::unique(("editor-text", ed.id));
        tracked_ids.push(text_id);
        TextEditState::default().store(&app.ctx, text_id);
        ed.text.push_str("// edit\n");
        ed.changed(Instant::now());
        ed.save(true).unwrap();
        app.tabs.push(Tab::Editor(ed));
        app.files = (0..4_000).map(|i| format!("pkg/f_{i}.rs")).collect();
        if let Some(parked) = app.parked_workspaces.last_mut() {
            parked.agent.acp.connection_id = c as u64;
            for _ in 0..300 {
                parked
                    .tx
                    .send(Msg::Acp(
                        c as u64,
                        AcpEvent::AgentChunk {
                            session_id: "s".into(),
                            text: "delta ".into(),
                        },
                    ))
                    .unwrap();
            }
        }
        app.poll_parked_workspaces();
        app.enforce_warm_budgets();
        if matches!(c, 1 | 10 | 20 | 30) {
            cycle_rss.push((c, current_rss_kib()));
        }
    }
    assert!(app.parked_count() <= super::super::MAX_WARM_WORKSPACES);
    let surviving = tracked_ids
        .iter()
        .filter(|&&id| TextEditState::load(&app.ctx, id).is_some())
        .count();
    assert!(
        surviving <= super::super::MAX_WARM_WORKSPACES + 1,
        "leaked egui TextEditState across evicted workspaces: {surviving}/30 survived"
    );
    (surviving, cycle_rss)
}

#[test]
#[ignore = "manual release profiling harness (--release -- --ignored --nocapture)"]
fn profile_all_fixed_hotpaths_and_workspace_retention() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/profile-suite");
    std::fs::create_dir_all(&base).unwrap();
    let fixture = tempfile::TempDir::new_in(&base).unwrap();
    let base = fixture.path();

    let (qo_us, pb_ns, ascii_ns, arc_ns, sixteen_mib) = bench_quick_open_and_positions();
    let (tree_us, shapes, snap_ms, redb_bytes, trust_us, tok_ms, term_us) =
        bench_ui_store_and_highlight(base, &sixteen_mib);
    let (surviving, cycle_rss) = bench_workspace_retention_cycles(base);

    eprintln!(
        "PROFILE_JSON={{\"quickOpen200kUs\":{qo_us},\"pieceBufPos16MiBNs\":{pb_ns},\"asciiPos16MiBNs\":{ascii_ns},\"snapshotArcCloneNs\":{arc_ns},\"showInline3kFilesUs\":{tree_us},\"showInline3kShapes\":{shapes},\"save64TermSnaps8MiBRawMs\":{snap_ms:.2},\"redbBytesAfter8MiBRaw\":{redb_bytes},\"isTrusted12DeepUs\":{trust_us},\"tokenize100kLinesMs\":{tok_ms:.2},\"term200RunsCachedUs\":{term_us},\"survivingTextStatesOf30\":{surviving},\"cycleRssKib\":{cycle_rss:?}}}"
    );
}
