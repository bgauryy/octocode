//! Web tabs: a page from the web, or a file the system's web view can show (images, SVG,
//! PDF, HTML).
//!
//! The app carries no browser engine and no image or PDF decoder. On macOS and Windows a tab
//! embeds the web view the system already has (`WKWebView`, `WebView2`) as a child of the
//! window, placed over the editor area. Elsewhere a tab offers to open its target in the
//! default app.
//!
//! The view is a native child window, not egui content: it is drawn above everything egui
//! draws in its rectangle, so the app hides it while a dialog or the command palette is open.
//! A browser tab keeps no cookies or history between runs (it is a private session).
//!
//! Addresses and the tab's state are here; `native` drives the embedded view and `bar` draws
//! the bar above it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

mod bar;
mod native;

#[cfg(test)]
mod tests;

/// File extensions that open as a preview rather than as text.
const PREVIEWED: [&str; 11] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg", "pdf", "html", "htm",
];

/// Whether this build can embed a web view.
pub const EMBEDDED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Whether a file opens as a preview by default.
pub fn is_previewed(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            PREVIEWED
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// A `file://` URL for a path, with everything outside the unreserved set percent-encoded.
pub fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for byte in path.to_string_lossy().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                url.push(char::from(byte));
            }
            // Windows paths: `C:\dir` becomes `/C:/dir`.
            b'\\' => url.push('/'),
            b':' => url.push(':'),
            other => {
                write!(url, "%{other:02X}").expect("invariant: writing to a String cannot fail");
            }
        }
    }
    if !url.starts_with("file:///") {
        url.insert(7, '/');
    }
    url
}

/// Turns what was typed into the address box into a URL to load: an address without a
/// scheme gets `https://`. `None` for anything but a web address.
pub fn web_url(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    let lower = typed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(typed.to_owned());
    }
    // Another scheme (file:, javascript:, data:) is not something to type here.
    let scheme_end = typed.find(':');
    let looks_like_host_port = scheme_end.is_some_and(|at| {
        typed[at + 1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
    });
    if scheme_end.is_some() && !looks_like_host_port {
        return None;
    }
    Some(format!("https://{typed}"))
}

/// Opens a file or URL in the system's default app. The target is handed over as one
/// argument and never through a shell: an address can contain characters a shell acts on.
pub fn open_externally(target: &str) -> std::io::Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        std::process::Command::new("xdg-open")
    };
    let mut child = command
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    // The launcher exits at once; waiting for it keeps it from lingering as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Saved reading position in a rendered Markdown preview: the top-most visible block's
/// source coordinates plus its pixel offset from the viewport top.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScrollAnchor {
    /// 1-based line number of the visible `[data-source-line]` block.
    pub source_line: usize,
    /// 0-based UTF-8 byte offset of that block in the Markdown source.
    pub source_byte: usize,
    /// Pixels scrolled past the top of that block (`viewport_top - block_top`).
    pub block_offset: f64,
    /// Viewport `window.scrollY` in CSS pixels.
    pub viewport_y: f64,
}

/// Parses `"scroll:<line>:<byte>:<offset>:<y>"` or `"restored:<line>:<byte>:<offset>:<y>"`.
pub fn parse_scroll_ipc(payload: &str) -> Option<(bool, ScrollAnchor)> {
    let (restored, rest) = if let Some(s) = payload.strip_prefix("restored:") {
        (true, s)
    } else if let Some(s) = payload.strip_prefix("scroll:") {
        (false, s)
    } else {
        return None;
    };
    let mut parts = rest.split(':');
    let source_line = parts.next()?.parse::<usize>().ok()?;
    let source_byte = parts.next()?.parse::<usize>().ok()?;
    let block_offset = parts.next()?.parse::<f64>().ok()?;
    let viewport_y = parts.next()?.parse::<f64>().ok()?;
    if !block_offset.is_finite() || !viewport_y.is_finite() {
        return None;
    }
    Some((
        restored,
        ScrollAnchor {
            source_line: source_line.max(1),
            source_byte,
            block_offset,
            viewport_y: viewport_y.max(0.0),
        },
    ))
}

/// What the page reported since the last frame, written by the web view's callbacks.
#[derive(Default)]
struct Reported {
    title: Option<String>,
    url: Option<String>,
    scroll: Option<ScrollAnchor>,
    restoring_scroll: Option<ScrollAnchor>,
    needs_scroll_restore: bool,
}

/// What the tab's bar asks the app to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Nothing,
    /// Open the previewed file as text instead.
    OpenAsText(PathBuf),
    /// Could not start the default app.
    Problem(String),
}

pub struct WebTab {
    title: String,
    /// The text in the address box.
    address: String,
    /// The URL the page is at, as last reported.
    url: String,
    /// The file this tab previews; `None` for a browser tab.
    pub preview_of: Option<PathBuf>,
    reported: Arc<Mutex<Reported>>,
    /// Why there is no embedded view, when there is none.
    problem: Option<String>,
    focus_address: bool,
    /// Print what each loaded page shows (with `TINYEDITOR_TIMING`), since a screenshot of
    /// the window does not include a native web view.
    log: bool,
    /// For a page made by the app (a Markdown preview): its HTML, and the file it shows.
    page: Option<(String, PathBuf)>,
    /// Plugin identifier when this tab renders a CSP-locked local plugin form (`ui.open_form`).
    pub plugin_form: Option<String>,
    submissions: Arc<Mutex<Vec<String>>>,
    was_visible: AtomicBool,
    did_initial_scroll_probe: bool,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    view: Option<wry::WebView>,
}

impl WebTab {
    /// A browser tab. With an address it loads that page; without, the address box waits.
    pub fn browser(address: &str) -> Self {
        let url = web_url(address).unwrap_or_default();
        Self {
            title: "New page".to_owned(),
            address: url.clone(),
            focus_address: url.is_empty(),
            url,
            preview_of: None,
            reported: Arc::default(),
            problem: None,
            log: false,
            page: None,
            plugin_form: None,
            submissions: Arc::default(),
            was_visible: AtomicBool::new(false),
            did_initial_scroll_probe: false,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            view: None,
        }
    }

    /// A CSP-locked local HTML settings form owned by `plugin_id` (`ui.open_form`).
    pub fn plugin_form(plugin_id: &str, title: &str, csp_html: String) -> Self {
        let mut tab = Self::browser("");
        title.clone_into(&mut tab.title);
        tab.focus_address = false;
        tab.page = Some((csp_html, PathBuf::new()));
        tab.plugin_form = Some(plugin_id.to_owned());
        tab
    }

    /// Drains any `tinyplugin://submit?...` URLs intercepted since the last frame.
    pub fn take_plugin_submissions(&mut self) -> Vec<(String, String)> {
        let Some(plugin_id) = &self.plugin_form else {
            return Vec::new();
        };
        let Ok(mut guard) = self.submissions.lock() else {
            return Vec::new();
        };
        guard
            .drain(..)
            .map(|url| (plugin_id.clone(), url))
            .collect()
    }

    /// A page the app made from a file (a Markdown preview), titled after the file.
    pub fn page(source: &Path, html: String) -> Self {
        let mut tab = Self::browser("");
        tab.title = format!(
            "Preview {}",
            source.file_name().unwrap_or_default().to_string_lossy()
        );
        tab.focus_address = false;
        tab.page = Some((html, source.to_owned()));
        tab
    }

    /// The file a made page shows.
    pub fn page_of(&self) -> Option<&Path> {
        self.page
            .as_ref()
            .filter(|_| self.plugin_form.is_none())
            .map(|(_, source)| source.as_path())
    }

    /// Replaces a made page with a newer rendering of its file, preserving the visible
    /// paragraph anchor so it is restored as soon as the refreshed HTML finishes loading.
    pub fn set_page(&mut self, html: String) {
        if self.page_of().is_some()
            && let Ok(mut rep) = self.reported.lock()
            && rep.restoring_scroll.is_none()
            && let Some(anchor) = rep.scroll
            && (anchor.viewport_y > 0.5 || anchor.source_line > 1)
        {
            rep.restoring_scroll = Some(anchor);
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(view) = &self.view {
            // A view that is going away has nothing to show the page on.
            let _ = view.load_html(&html);
        }
        if let Some((current, _)) = &mut self.page {
            *current = html;
        }
    }

    /// Last tracked or restored reading anchor of this Markdown preview tab.
    pub fn scroll_anchor(&self) -> Option<ScrollAnchor> {
        self.reported
            .lock()
            .ok()
            .and_then(|rep| rep.restoring_scroll.or(rep.scroll))
    }

    /// Sets the reading anchor explicitly (used by tests and programmatic jumps).
    #[cfg(test)]
    pub fn set_scroll_anchor(&mut self, anchor: ScrollAnchor) {
        if let Ok(mut rep) = self.reported.lock() {
            rep.scroll = Some(anchor);
        }
    }

    /// A preview of a local file.
    pub fn preview(path: &Path) -> Self {
        let url = file_url(path);
        Self {
            title: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            address: url.clone(),
            focus_address: false,
            url,
            preview_of: Some(path.to_owned()),
            reported: Arc::default(),
            problem: None,
            log: false,
            page: None,
            plugin_form: None,
            submissions: Arc::default(),
            was_visible: AtomicBool::new(false),
            did_initial_scroll_probe: false,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            view: None,
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The address a browser tab is at, for the saved session.
    pub fn url(&self) -> &str {
        &self.url
    }
}
