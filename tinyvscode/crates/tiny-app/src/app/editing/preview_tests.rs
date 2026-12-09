//! A file with a preview that is text opens as text; its preview comes when asked for.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::app::{App, Tab};

/// Opens `path` and waits for its tab: a worker reads the file.
fn open(app: &mut App, path: &Path) {
    app.open_file_at(path, None, true);
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.tabs.is_empty() {
        app.receive();
        assert!(Instant::now() < deadline, "the file never opened");
        std::thread::yield_now();
    }
}

/// A page written as text opens as text, like Markdown. Its preview opens beside it when
/// asked for, and only in a trusted folder: a page can carry scripts.
#[test]
fn a_page_opens_as_text_and_previews_when_asked_in_a_trusted_folder() {
    for trusted in [false, true] {
        let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut app = App::for_test(home.path().into(), folder.path().into(), trusted);
        // Under the root as the app names it, as a path from the Files view is.
        let page = app.root.join("page.html");
        std::fs::write(&page, "<html><head></head><body>hi</body></html>\n").unwrap();
        open(&mut app, &page);
        assert!(
            matches!(app.tabs.as_slice(), [Tab::Editor(_)]),
            "the page opens as text"
        );
        let path = app.tabs[0].path().unwrap().to_path_buf();
        app.preview_file(&path);
        let previews = app
            .tabs
            .iter()
            .filter(|tab| matches!(tab, Tab::Web(web) if web.page_of() == Some(path.as_path())))
            .count();
        let wanted = usize::from(trusted && crate::shell::web::EMBEDDED);
        assert_eq!(previews, wanted, "trusted: {trusted}");
        assert!(matches!(app.tabs[app.active_tab], Tab::Editor(_)));
    }
}
