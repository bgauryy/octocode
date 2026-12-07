//! Real shells in real pseudo terminals: output, input, resize, selection, titles, links,
//! images, search and prompt marks.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use alacritty_terminal::selection::SelectionType;

use super::palette::rgb;
use super::{GridSize, Palette, Terminal, Waker};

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
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(terminal) {
        assert!(
            Instant::now() < deadline,
            "screen was:\n{}",
            terminal.screen_text()
        );
        terminal.pump(&Palette::DARK);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn shows_program_output_with_colors_and_reports_exit() {
    let (mut terminal, wakes) = run("printf 'plain \\033[31mred\\033[0m\\n'");
    wait_for(&mut terminal, |t| {
        t.exited() && t.screen_text().contains("plain red")
    });
    assert!(wakes.load(Ordering::Relaxed) > 0);

    let snapshot = terminal.snapshot(&Palette::DARK);
    let runs = &snapshot.rows[0];
    let red = runs
        .iter()
        .find(|run| run.text == "red")
        .expect("a separate red run");
    assert_eq!(red.fg, Palette::DARK.ansi[1]);
    assert_eq!(red.column, 6);
    assert_eq!(runs[0].fg, Palette::DARK.foreground);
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
    let palette = Palette::DARK;
    assert_eq!(palette.indexed(16), rgb(0, 0, 0));
    assert_eq!(palette.indexed(231), rgb(255, 255, 255));
    assert_eq!(palette.indexed(196), rgb(255, 0, 0));
    assert_eq!(palette.indexed(232), rgb(8, 8, 8));
    assert_eq!(palette.indexed(255), rgb(238, 238, 238));
}

#[test]
fn renders_emoji_cjk_rtl_osc_title_osc7_cwd_osc8_links_and_inline_images() {
    let script = concat!(
        "printf '\\033]0;build-server\\007';",
        "printf '\\033]7;file://localhost/tmp\\007';",
        "printf '\\033]8;;https://example.com\\007docs\\033]8;;\\007 ';",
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

    let snap = terminal.snapshot(&Palette::DARK);
    let link_run = snap
        .rows
        .iter()
        .flatten()
        .find(|r| r.text == "docs")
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
    let scrolled = terminal.snapshot(&Palette::DARK);
    assert!(scrolled.display_offset > 0);
    assert!(scrolled.history_size > 0);
    assert!(terminal.screen_text().contains("prompt-one"));

    // Jumping forward returns to the newer prompt / bottom.
    terminal.scroll_to_bottom();
    let bottom_snap = terminal.snapshot(&Palette::DARK);
    assert_eq!(bottom_snap.display_offset, 0);
    assert!(!bottom_snap.prompts.is_empty());
    terminal.jump_prompt(true);
    assert!(terminal.snapshot(&Palette::DARK).display_offset > 0);
}

#[test]
fn osc133_prompts_and_images_keep_scrolling_past_full_scrollback_cap() {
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

    let snap = terminal.snapshot(&Palette::DARK);
    // `history_size` saturated at 8 and rotated 15+ more lines: the early prompt and 1-row
    // image must have scrolled off the top rather than freezing on screen, while only the
    // final prompt remains on the visible viewport.
    assert_eq!(snap.history_size, 8);
    assert_eq!(snap.images.len(), 0);
    assert_eq!(snap.prompts.len(), 1);
    assert_eq!(snap.prompts[0].exit_code, None);
}
