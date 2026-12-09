use std::path::Path;

use super::{ScrollAnchor, WebTab, file_url, is_previewed, parse_scroll_ipc, web_url};

#[test]
fn typed_addresses_become_web_urls_and_nothing_else() {
    assert_eq!(
        web_url("example.com").as_deref(),
        Some("https://example.com")
    );
    assert_eq!(
        web_url(" docs.rs/egui ").as_deref(),
        Some("https://docs.rs/egui")
    );
    assert_eq!(
        web_url("localhost:3000").as_deref(),
        Some("https://localhost:3000")
    );
    assert_eq!(
        web_url("http://localhost:3000/a").as_deref(),
        Some("http://localhost:3000/a")
    );
    assert_eq!(
        web_url("HTTPS://Example.com").as_deref(),
        Some("HTTPS://Example.com")
    );
    for refused in [
        "",
        "   ",
        "two words",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,x",
    ] {
        assert_eq!(web_url(refused), None, "{refused}");
    }
}

#[test]
fn file_urls_are_encoded() {
    assert_eq!(file_url(Path::new("/a/b.png")), "file:///a/b.png");
    assert_eq!(
        file_url(Path::new("/my docs/é#1?.svg")),
        "file:///my%20docs/%C3%A9%231%3F.svg"
    );
    assert_eq!(
        file_url(Path::new("C:\\dir\\x y.pdf")),
        "file:///C:/dir/x%20y.pdf"
    );
}

#[test]
fn previews_go_by_extension() {
    for name in ["a.PNG", "b.jpeg", "c.ico", "d.pdf"] {
        assert!(is_previewed(Path::new(name)), "{name}");
        assert!(
            !crate::app::App::has_live_preview(Path::new(name)),
            "{name}"
        );
    }
    // Text with a preview opens as text, and the preview is one click away.
    for name in ["b.md", "c.svg", "e.html", "f.HTM", "README.markdown"] {
        assert!(!is_previewed(Path::new(name)), "{name}");
        assert!(crate::app::App::has_live_preview(Path::new(name)), "{name}");
    }
    for name in ["a.rs", "png", "c.png.txt", "Makefile"] {
        assert!(!is_previewed(Path::new(name)), "{name}");
        assert!(
            !crate::app::App::has_live_preview(Path::new(name)),
            "{name}"
        );
    }
}

#[test]
fn tabs_start_with_the_right_address() {
    let tab = WebTab::browser("example.com");
    assert_eq!(
        (tab.url(), tab.title()),
        ("https://example.com", "New page")
    );
    assert!(tab.preview_of.is_none());
    let empty = WebTab::browser("");
    assert!(empty.url().is_empty() && empty.focus_address);
    let preview = WebTab::preview(Path::new("/x/logo one.svg"));
    assert_eq!(preview.url(), "file:///x/logo%20one.svg");
    assert_eq!(preview.title(), "logo one.svg");
}

#[test]
fn markdown_preview_preserves_scroll_anchor_across_page_refresh() {
    let path = Path::new("/workspace/docs/guide.md");
    let mut tab = WebTab::page(path, "<h1>Guide</h1>".to_owned());
    let (restored, parsed) = parse_scroll_ipc("scroll:84:1920:14.50:3012.75").unwrap();
    assert!(!restored);
    assert_eq!(
        parsed,
        ScrollAnchor {
            source_line: 84,
            source_byte: 1920,
            block_offset: 14.5,
            viewport_y: 3012.75,
        }
    );

    tab.set_scroll_anchor(parsed);
    tab.set_page("<h1>Guide v2</h1>".to_owned());
    assert_eq!(tab.scroll_anchor(), Some(parsed));

    let (is_restored, after) = parse_scroll_ipc("restored:84:1924:14.50:3012.75").unwrap();
    assert!(is_restored);
    assert_eq!(after.source_line, 84);
    assert!((after.viewport_y - 3012.75).abs() < f64::EPSILON);
}
