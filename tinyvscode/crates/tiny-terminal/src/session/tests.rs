//! Real shells in real pseudo terminals: output, input, resize, selection, titles, links,
//! images, search and prompt marks.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use alacritty_terminal::selection::SelectionType;

use super::palette::{indexed, rgb};
use super::{AnsiPalette, GridSize, Terminal, Waker};

const SIZE: GridSize = GridSize {
    columns: 40,
    lines: 6,
};

fn run(script: &str) -> (Terminal, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    let wake: Waker = Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    let dir = std::env::temp_dir();
    let program = (
        "/bin/sh".to_owned(),
        vec!["-c".to_owned(), script.to_owned()],
    );
    (
        Terminal::spawn(&dir, Some(program), SIZE, wake, 100, None).unwrap(),
        wakes,
    )
}

fn wait_for(terminal: &mut Terminal, done: impl Fn(&Terminal) -> bool) {
    let palette = AnsiPalette::default_dark();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(terminal) {
        assert!(
            Instant::now() < deadline,
            "screen was:\n{}",
            terminal.screen_text()
        );
        terminal.pump(&palette);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn shows_program_output_with_colors_and_reports_exit() {
    let palette = AnsiPalette::default_dark();
    let (mut terminal, wakes) = run("printf 'plain \\033[31mred\\033[0m\\n'");
    wait_for(&mut terminal, |t| {
        t.exited() && t.screen_text().contains("plain red")
    });
    assert!(wakes.load(Ordering::Relaxed) > 0);

    let snapshot = terminal.snapshot(&palette);
    let runs = &snapshot.rows[0];
    let red = runs
        .iter()
        .find(|run| run.text == "red")
        .expect("a separate red run");
    assert_eq!(red.fg, palette.ansi[1]);
    assert_eq!(red.column, 6);
    assert_eq!(runs[0].fg, palette.foreground);
}

#[test]
fn typed_input_reaches_the_program_and_resize_is_seen() {
    let (mut terminal, _) = run("read line; echo \"got:$line\"; stty size");
    terminal.resize(GridSize {
        columns: 50,
        lines: 9,
    });
    terminal.write(b"hello\r".to_vec());
    wait_for(&mut terminal, |t| {
        let text = t.screen_text();
        text.contains("got:hello") && text.contains("9 50")
    });
}

#[test]
fn selection_returns_the_selected_text() {
    let (mut terminal, _) = run("printf 'abcdef\\n'");
    wait_for(&mut terminal, |t| t.screen_text().contains("abcdef"));
    terminal.select_start(0, 1, SelectionType::Simple);
    terminal.select_to(0, 3);
    assert_eq!(terminal.selection_text().as_deref(), Some("bcd"));
    terminal.clear_selection();
    assert_eq!(terminal.selection_text(), None);
}

#[test]
fn palette_covers_the_256_color_cube() {
    let palette = AnsiPalette::default_dark();
    assert_eq!(indexed(&palette, 16), rgb(0, 0, 0));
    assert_eq!(indexed(&palette, 231), rgb(255, 255, 255));
    assert_eq!(indexed(&palette, 196), rgb(255, 0, 0));
    assert_eq!(indexed(&palette, 232), rgb(8, 8, 8));
    assert_eq!(indexed(&palette, 255), rgb(238, 238, 238));
}

#[test]
fn renders_emoji_cjk_rtl_osc_title_osc7_cwd_osc8_links_and_inline_images() {
    let palette = AnsiPalette::default_dark();
    let script = concat!(
        "printf '\\033]0;build-server\\007';",
        "printf '\\033]7;file://localhost/tmp\\007';",
        "printf '\\033]8;;https://example.com\\007docs page\\033]8;;\\007 ';",
        "printf '🚀 שלום 日本語\\n';",
        "printf '\\033_Ga=T,f=24,s=1,v=1,c=4,r=2;/wAA\\033\\\\done\\n'"
    );
    let (mut terminal, _) = run(script);
    wait_for(&mut terminal, |t| {
        t.exited() && t.screen_text().contains("done")
    });

    assert_eq!(terminal.osc_title(), Some("build-server"));
    assert_eq!(terminal.cwd(), Path::new("/tmp"));
    assert_eq!(terminal.smart_title(None, "sh 1"), "build-server");
    assert_eq!(terminal.smart_title(Some("api"), "sh 1"), "api");

    let snap = terminal.snapshot(&palette);
    let link_run = snap
        .rows
        .iter()
        .flatten()
        .find(|r| r.text == "docs page")
        .unwrap_or_else(|| panic!("hyperlink run missing in rows: {:?}", snap.rows));
    assert_eq!(link_run.hyperlink.as_deref(), Some("https://example.com"));
    assert!(terminal.screen_text().contains("🚀"));
    assert!(terminal.screen_text().contains("שלום"));
    assert!(terminal.screen_text().contains("日本語"));
    assert_eq!(snap.images.len(), 1);
    assert_eq!((snap.images[0].cols, snap.images[0].rows), (4, 2));
}

#[test]
fn scrollback_search_smart_case_and_osc133_prompt_jump_work() {
    let palette = AnsiPalette::default_dark();
    let script = concat!(
        "printf '\\033]133;A\\007prompt-one AlphaBeta\\n\\033]133;D;0\\007';",
        "for i in 1 2 3 4 5 6 7 8; do echo \"filler line $i\"; done;",
        "printf '\\033]133;A\\007prompt-two alphabeta\\n\\033]133;D;1\\007';",
        "printf '\\033]133;A\\007ready>\\n'"
    );
    let (mut terminal, _) = run(script);
    wait_for(&mut terminal, |t| {
        t.exited() && t.screen_text().contains("ready>")
    });

    // Lowercase query is case-insensitive -> finds both `AlphaBeta` (in scrollback) and `alphabeta`.
    let insensitive_hits = terminal.search("alphabeta");
    assert_eq!(insensitive_hits.len(), 2);
    // Mixed-case query is case-sensitive -> finds only `AlphaBeta`.
    let sensitive_hits = terminal.search("AlphaBeta");
    assert_eq!(sensitive_hits.len(), 1);
    assert_eq!(sensitive_hits[0].col_end - sensitive_hits[0].col_start, 9);

    // Scrolling to the scrollback match brings `prompt-one` onto the visible screen.
    terminal.scroll_to_abs_line(sensitive_hits[0].abs_line);
    let scrolled = terminal.snapshot(&palette);
    assert!(scrolled.display_offset > 0);
    assert!(scrolled.history_size > 0);
    assert!(terminal.screen_text().contains("prompt-one"));

    // Jumping forward returns to the newer prompt / bottom.
    terminal.scroll_to_bottom();
    let bottom_snap = terminal.snapshot(&palette);
    assert_eq!(bottom_snap.display_offset, 0);
    assert!(!bottom_snap.prompts.is_empty());
    terminal.jump_prompt(true);
    assert!(terminal.snapshot(&palette).display_offset > 0);
}

#[test]
fn osc133_prompts_and_images_keep_scrolling_past_full_scrollback_cap() {
    let palette = AnsiPalette::default_dark();
    let size = GridSize {
        columns: 40,
        lines: 6,
    };
    let woke = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&woke);
    let script = concat!(
        "printf '\\033]133;A\\007early-prompt\\n\\033]133;D;0\\007';",
        "printf '\\033_Ga=T,f=24,s=1,v=1,c=2,r=1;/wAA\\033\\\\';",
        "for i in $(seq 1 25); do printf \"line-%02d\\n\" \"$i\"; done;",
        "printf '\\033]133;A\\007final-prompt>\\n'"
    );
    let mut terminal = Terminal::spawn(
        &std::env::temp_dir(),
        Some((
            "/bin/sh".to_owned(),
            vec!["-c".to_owned(), script.to_owned()],
        )),
        size,
        Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        }),
        8,
        None,
    )
    .expect("spawn capped terminal");

    wait_for(&mut terminal, |t| {
        t.exited() && t.screen_text().contains("final-prompt>")
    });

    let snap = terminal.snapshot(&palette);
    // `history_size` saturated at 8 and rotated 15+ more lines: the early prompt and 1-row
    // image must have scrolled off the top rather than freezing on screen, while only the
    // final prompt remains on the visible viewport.
    assert_eq!(snap.history_size, 8);
    assert_eq!(snap.images.len(), 0);
    assert_eq!(snap.prompts.len(), 1);
    assert_eq!(snap.prompts[0].exit_code, None);
}

#[test]
fn dec_2026_multi_read_sync_defers_intermediate_wakes_and_search_keeps_newest_hits() {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&wakes);
    let wake: Waker = Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    // Emit 2,500 matching lines followed by a newest screen marker, then test DEC 2026 across two
    // separate writes separated by 35 ms.
    let script = concat!(
        "stty -echo;",
        "awk 'BEGIN { for (i = 0; i < 2500; i++) printf \"hit_token_%04d\\n\", i }';",
        "printf '\\033[?2026hFIRST_HALF ';",
        "printf 'ENTERED_SYNC' > /dev/null;",
        "sleep 0.08;",
        "printf 'SECOND_HALF\\033[?2026l\\n'"
    );
    let mut terminal = Terminal::spawn(
        &std::env::temp_dir(),
        Some((
            "/bin/sh".to_owned(),
            vec!["-c".to_owned(), script.to_owned()],
        )),
        GridSize {
            columns: 80,
            lines: 24,
        },
        wake,
        10_000,
        None,
    )
    .unwrap();

    // Wait until `FIRST_HALF ` has entered the grid and `SyncGate` is actively holding, then
    // verify zero additional wakes fire while `sleep 0.08` holds `?2026h` open across chunks.
    let enter_deadline = Instant::now() + Duration::from_secs(5);
    while !terminal.is_sync_holding() {
        assert!(Instant::now() < enter_deadline, "never entered ?2026h hold");
        std::thread::sleep(Duration::from_millis(2));
    }
    wakes.store(0, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(30));
    assert!(terminal.is_sync_holding());
    let mid_wakes = wakes.load(Ordering::SeqCst);
    assert_eq!(
        mid_wakes, 0,
        "intermediate PTY activity inside ?2026h bypassed SyncGate ({mid_wakes} wakes)"
    );
    wait_for(&mut terminal, |t| {
        t.exited() && t.screen_text().contains("FIRST_HALF SECOND_HALF")
    });
    assert!(wakes.load(Ordering::SeqCst) >= 1);

    // Even with 2,500 > MAX_HITS (2,000) matches in scrollback, the newest match (`hit_token_2499`)
    // near the bottom of the buffer must be reachable rather than hidden behind old hits.
    let hits = terminal.search("hit_token_");
    assert_eq!(hits.len(), 2_000);
    terminal.scroll_to_abs_line(hits.last().unwrap().abs_line);
    assert!(
        terminal.screen_text().contains("hit_token_2499"),
        "newest hit was hidden by early scrollback cap; screen:\n{}",
        terminal.screen_text()
    );
}

#[cfg(unix)]
fn wait_for_detached(home: &Path, id: u64) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while crate::daemon::list_sessions(home)
        .iter()
        .any(|session| session.id == id && session.attached)
    {
        assert!(Instant::now() < deadline, "session {id} did not detach");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(unix)]
#[test]
fn reattach_replay_suppresses_stale_queries_while_live_queries_still_reply() {
    use crate::daemon::{in_process::InProcessDaemon, socket_path};

    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-replay-tests");
    std::fs::create_dir_all(&base).unwrap();
    let tmp = tempfile::TempDir::new_in(base).unwrap();
    let (home, folder) = (tmp.path().join("home"), tmp.path().join("ws"));
    std::fs::create_dir_all(&folder).unwrap();
    let _daemon = InProcessDaemon::start(socket_path(&home)).unwrap();
    let grid = GridSize {
        columns: 80,
        lines: 24,
    };
    let script = concat!(
        "stty -echo;",
        "printf '\\033]11;?\\007\\033[6nBEFORE_REATTACH\\n'; read trigger;",
        "stty -icanon min 0 time 2;",
        "stale=$(dd bs=64 count=1 2>/dev/null | od -An -tx1 | tr -d ' \\n');",
        "printf 'STALE_HEX=[%s]\\n' \"$stale\"; printf '\\033[6n';",
        "stty -icanon min 1 time 20;",
        "live=$(dd bs=32 count=1 2>/dev/null | od -An -tx1 | tr -d ' \\n');",
        "printf 'LIVE_HEX=[%s]\\n' \"$live\""
    );
    let prog = Some((
        "/bin/sh".to_owned(),
        vec!["-c".to_owned(), script.to_owned()],
    ));
    let first = Terminal::spawn_persistent(
        &home,
        &folder,
        &folder,
        0,
        None,
        prog,
        grid,
        Arc::new(|| {}),
        1_000,
        None,
    )
    .unwrap();

    // Wait for `BEFORE_REATTACH` directly on `first`'s grid without pumping `first`, so
    // `first` never sends a PTY reply while the daemon buffers the stale queries in replay.
    let deadline = Instant::now() + Duration::from_secs(10);
    let id = loop {
        if let Some(id) = first.daemon_id()
            && first.screen_text().contains("BEFORE_REATTACH")
        {
            break id;
        }
        assert!(
            Instant::now() < deadline,
            "screen:\n{}",
            first.screen_text()
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    drop(first);
    wait_for_detached(&home, id);

    let shell = Some(("/bin/sh".to_owned(), Vec::new()));
    let mut terminal = Terminal::spawn_persistent(
        &home,
        &folder,
        &folder,
        id,
        None,
        shell,
        grid,
        Arc::new(|| {}),
        1_000,
        None,
    )
    .unwrap();
    wait_for(&mut terminal, |t| {
        t.screen_text().contains("BEFORE_REATTACH")
    });
    terminal.write(b"go\n".to_vec());
    wait_for(&mut terminal, |t| {
        t.exited() && t.screen_text().contains("LIVE_HEX=[")
    });
    let screen = terminal.screen_text();
    assert!(
        screen.contains("STALE_HEX=[]"),
        "stale query reply leaked:\n{screen}"
    );
    assert!(
        screen.contains("LIVE_HEX=[1b5b"),
        "live query unanswered:\n{screen}"
    );
    terminal.mark_kill_on_close();
}
