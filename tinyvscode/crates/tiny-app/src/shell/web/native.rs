//! The embedded system web view (`WKWebView`, `WebView2`) behind a tab: creating it, placing
//! it over the editor area, reading what the page reports, and tracking/restoring the visible
//! Markdown block across preview refreshes and tab switches.

#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::sync::atomic::Ordering;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Context};

use super::WebTab;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use super::{Reported, ScrollAnchor, parse_scroll_ipc};

#[cfg(any(target_os = "macos", target_os = "windows"))]
const SCROLL_INIT_JS: &str = r"(function() {
  function capture() {
    var blocks = document.querySelectorAll('[data-source-line]');
    if (!blocks.length) return null;
    var chosen = blocks[blocks.length - 1];
    for (var i = 0; i < blocks.length; i++) {
      var r = blocks[i].getBoundingClientRect();
      if (r.bottom > 0.5) { chosen = blocks[i]; break; }
    }
    var rect = chosen.getBoundingClientRect();
    var line = parseInt(chosen.getAttribute('data-source-line') || '1', 10) || 1;
    var byteOff = parseInt(chosen.getAttribute('data-source-byte') || '0', 10) || 0;
    var off = -rect.top;
    var y = window.scrollY || window.pageYOffset || 0;
    return 'scroll:' + line + ':' + byteOff + ':' + off.toFixed(2) + ':' + y.toFixed(2);
  }
  window.__tinyCaptureScroll = capture;
  var ticking = false;
  function scheduleCapture() {
    if (ticking) return;
    ticking = true;
    window.requestAnimationFrame(function() {
      ticking = false;
      var msg = capture();
      if (msg && window.ipc && window.ipc.postMessage) {
        window.ipc.postMessage(msg);
      }
    });
  }
  window.addEventListener('scroll', scheduleCapture, { passive: true });
  window.addEventListener('resize', scheduleCapture, { passive: true });
})();";

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn restore_scroll_js(anchor: ScrollAnchor) -> String {
    format!(
        r"(function(targetLine, blockOffset, fallbackY) {{
  var blocks = document.querySelectorAll('[data-source-line]');
  if (!blocks.length) {{ return 'pending'; }}
  var chosen = null;
  for (var i = 0; i < blocks.length; i++) {{
    var ln = parseInt(blocks[i].getAttribute('data-source-line') || '0', 10);
    if (ln === targetLine) {{ chosen = blocks[i]; break; }}
    if (ln <= targetLine) {{ chosen = blocks[i]; }}
  }}
  if (!chosen && blocks.length) {{ chosen = blocks[0]; }}
  var targetY = fallbackY;
  var resLine = targetLine;
  var resByte = 0;
  if (chosen) {{
    var rect = chosen.getBoundingClientRect();
    var curY = window.scrollY || window.pageYOffset || 0;
    targetY = Math.max(0, curY + rect.top + blockOffset);
    resLine = parseInt(chosen.getAttribute('data-source-line') || '1', 10) || 1;
    resByte = parseInt(chosen.getAttribute('data-source-byte') || '0', 10) || 0;
  }}
  window.scrollTo(0, targetY);
  var finalY = window.scrollY || window.pageYOffset || 0;
  var finalOff = chosen ? -chosen.getBoundingClientRect().top : 0;
  var msg = 'restored:' + resLine + ':' + resByte + ':' + finalOff.toFixed(2) + ':' + finalY.toFixed(2);
  if (window.ipc && window.ipc.postMessage) {{ window.ipc.postMessage(msg); }}
  return msg;
}})({}, {:.2}, {:.2})",
        anchor.source_line.max(1),
        anchor.block_offset,
        anchor.viewport_y.max(0.0),
    )
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn record_scroll_ipc(reported: &Mutex<Reported>, payload: &str) {
    let payload = payload.trim().trim_matches('"');
    let Some((restored, anchor)) = parse_scroll_ipc(payload) else {
        return;
    };
    let Ok(mut rep) = reported.lock() else {
        return;
    };
    if restored {
        rep.scroll = Some(anchor);
        rep.restoring_scroll = None;
        rep.needs_scroll_restore = false;
    } else if rep.restoring_scroll.is_none() || anchor.viewport_y > 1.0 {
        rep.scroll = Some(anchor);
    }
}

impl WebTab {
    /// Creates the embedded view once the window exists. Must run on the UI thread.
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[expect(
        clippy::print_stderr,
        reason = "TINYEDITOR_TIMING logs each page load: a screenshot has no native web view"
    )]
    pub fn ensure(&mut self, window: &eframe::Frame, ctx: &Context, log: bool) {
        if self.view.is_some() || self.problem.is_some() {
            return;
        }
        self.log = log;
        let previewing = self.preview_of.is_some();
        let is_plugin_form = self.plugin_form.is_some();
        let is_md_preview = self.page_of().is_some();
        let submissions = Arc::clone(&self.submissions);
        let (titles, pages, scrolls) = (
            Arc::clone(&self.reported),
            Arc::clone(&self.reported),
            Arc::clone(&self.reported),
        );
        let (wake_title, wake_page, wake_submit) = (ctx.clone(), ctx.clone(), ctx.clone());
        let mut builder = wry::WebViewBuilder::new()
            .with_visible(false)
            .with_incognito(true)
            .with_navigation_handler(move |url| {
                let lower = url.to_ascii_lowercase();
                if is_plugin_form {
                    if lower.starts_with("tinyplugin://submit")
                        || lower.starts_with("tinyplugin:submit")
                    {
                        if let Ok(mut queue) = submissions.lock() {
                            queue.push(url);
                        }
                        wake_submit.request_repaint();
                        return false;
                    }
                    return lower.starts_with("about:") || lower.starts_with("data:");
                }
                lower.starts_with("http://")
                    || lower.starts_with("https://")
                    || lower.starts_with("about:")
                    || (previewing && lower.starts_with("file://"))
            })
            .with_document_title_changed_handler(move |title| {
                if let Ok(mut reported) = titles.lock() {
                    reported.title = Some(title);
                }
                wake_title.request_repaint();
            })
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, wry::PageLoadEvent::Finished) {
                    if log {
                        eprintln!("tinyeditor: web tab loaded {url}");
                    }
                    if let Ok(mut reported) = pages.lock() {
                        reported.url = Some(url);
                        if reported.restoring_scroll.is_some() || reported.scroll.is_some() {
                            reported.needs_scroll_restore = true;
                        }
                    }
                    wake_page.request_repaint();
                }
            });
        if is_md_preview {
            builder = builder
                .with_initialization_script(SCROLL_INIT_JS)
                .with_ipc_handler(move |req| {
                    record_scroll_ipc(&scrolls, req.body());
                });
        }
        if let Some((html, _)) = &self.page {
            builder = builder.with_html(html);
        } else if !self.url.is_empty() {
            builder = builder.with_url(&self.url);
        }
        match builder.build_as_child(window) {
            Ok(view) => self.view = Some(view),
            Err(err) => self.problem = Some(format!("The system web view did not start: {err}")),
        }
    }

    /// Without an embedded web view there is nothing to create.
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    pub fn ensure(&mut self, _window: &eframe::Frame, _ctx: &Context, _log: bool) {
        self.problem
            .get_or_insert_with(|| "This build has no embedded web view.".to_owned());
    }

    /// Puts the view over `rect` (in egui points), or hides it with `None`.
    pub fn place(&self, rect: Option<egui::Rect>) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(view) = &self.view {
            if let Some(rect) = rect.filter(|rect| rect.width() >= 1.0 && rect.height() >= 1.0) {
                let bounds = wry::Rect {
                    position: wry::dpi::LogicalPosition::new(rect.left(), rect.top()).into(),
                    size: wry::dpi::LogicalSize::new(rect.width(), rect.height()).into(),
                };
                let _ = view.set_bounds(bounds);
                let _ = view.set_visible(true);
                let became_visible = !self.was_visible.swap(true, Ordering::AcqRel);
                let reload_pending = self
                    .reported
                    .lock()
                    .is_ok_and(|r| r.needs_scroll_restore || r.restoring_scroll.is_some());
                if became_visible
                    && !reload_pending
                    && self.page_of().is_some()
                    && let Some(anchor) = self.scroll_anchor()
                    && (anchor.viewport_y > 0.5 || anchor.source_line > 1)
                {
                    let _ = view.evaluate_script(&restore_scroll_js(anchor));
                    if self.log
                        && let Some(doc) = self.page_of().map(|p| p.display().to_string())
                    {
                        self.log_tab_switch_restore(&doc, anchor);
                    }
                }
            } else {
                self.was_visible.store(false, Ordering::Release);
                let _ = view.set_visible(false);
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = rect;
    }

    /// Takes the title, address, and pending scroll restoration reported by the page.
    #[cfg_attr(
        any(target_os = "macos", target_os = "windows"),
        expect(
            clippy::print_stderr,
            reason = "TINYEDITOR_TIMING logs what each page shows: a screenshot has no web view"
        )
    )]
    pub(super) fn sync(&mut self) {
        let mut restore_now = None;
        if let Ok(mut reported) = self.reported.lock() {
            if let Some(title) = reported.title.take().filter(|title| !title.is_empty())
                && self.preview_of.is_none()
                && self.page.is_none()
            {
                self.title = title.chars().take(40).collect();
            }
            if reported.needs_scroll_restore {
                reported.needs_scroll_restore = false;
                restore_now = reported.restoring_scroll.or(reported.scroll);
            }
            if let Some(url) = reported.url.take() {
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                if self.log
                    && let Some(view) = &self.view
                {
                    let said = view.evaluate_script_with_callback(
                        "(document.title || '') + ' | ' + (document.body ? document.body.innerText : '')",
                        |shown| {
                            let shown: String = shown.chars().take(200).collect();
                            eprintln!("tinyeditor: web tab shows {shown}");
                        },
                    );
                    if let Err(err) = said {
                        eprintln!("tinyeditor: web tab could not be read: {err}");
                    }
                }
                if self.page.is_none() {
                    self.address.clone_from(&url);
                    self.url = url;
                } else if !self.did_initial_scroll_probe
                    && self.page_of().is_some()
                    && let Ok(raw) = std::env::var("TINYEDITOR_MD_SCROLL_Y")
                    && let Ok(target_y) = raw.parse::<f64>()
                    && target_y > 0.0
                {
                    self.did_initial_scroll_probe = true;
                    #[cfg(any(target_os = "macos", target_os = "windows"))]
                    self.probe_initial_scroll(target_y);
                }
            }
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(anchor) = restore_now.filter(|a| a.viewport_y > 0.5 || a.source_line > 1) {
            self.apply_scroll_restore(anchor);
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = restore_now;
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[expect(
        clippy::print_stderr,
        reason = "TINYEDITOR_TIMING logs Markdown preview scroll restoration metrics"
    )]
    fn apply_scroll_restore(&self, before: ScrollAnchor) {
        let Some(view) = &self.view else {
            return;
        };
        let reported = Arc::clone(&self.reported);
        let log = self.log;
        let doc = self
            .page_of()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let js = restore_scroll_js(before);
        let _ = view.evaluate_script_with_callback(&js, move |reply| {
            record_scroll_ipc(&reported, &reply);
            if log && let Some((_, after)) = parse_scroll_ipc(reply.trim().trim_matches('"')) {
                eprintln!(
                    "tinyeditor: markdown scroll restored path={doc} line={} byte={} before_y={:.1} after_y={:.1}",
                    after.source_line, after.source_byte, before.viewport_y, after.viewport_y
                );
            }
        });
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[expect(
        clippy::print_stderr,
        reason = "TINYEDITOR_TIMING logs initial scroll capture and tab-switch restoration"
    )]
    fn probe_initial_scroll(&self, target_y: f64) {
        let Some(view) = &self.view else {
            return;
        };
        let log = self.log;
        let doc = self
            .page_of()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let js = format!(
            "setTimeout(function() {{ \
               if (!document.querySelectorAll('[data-source-line]').length) return; \
               window.scrollTo(0, {target_y:.1}); \
               var m = window.__tinyCaptureScroll ? window.__tinyCaptureScroll() : ''; \
               if (m && window.ipc && window.ipc.postMessage) {{ window.ipc.postMessage(m); }} \
             }}, 250);"
        );
        let _ = view.evaluate_script(&js);
        let reported = Arc::clone(&self.reported);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(360));
            if log
                && let Ok(rep) = reported.lock()
                && let Some(cap) = rep.scroll
            {
                eprintln!(
                    "tinyeditor: markdown scroll captured path={doc} line={} byte={} offset={:.1} y={:.1}",
                    cap.source_line, cap.source_byte, cap.block_offset, cap.viewport_y
                );
            }
        });
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[expect(
        clippy::print_stderr,
        reason = "TINYEDITOR_TIMING logs tab-switch scroll restoration"
    )]
    fn log_tab_switch_restore(&self, doc: &str, before: ScrollAnchor) {
        let Some(view) = &self.view else {
            return;
        };
        let doc = doc.to_owned();
        let _ = view.evaluate_script_with_callback(
            "window.__tinyCaptureScroll ? window.__tinyCaptureScroll() : ''",
            move |reply| {
                if let Some((_, after)) = parse_scroll_ipc(reply.trim().trim_matches('"')) {
                    eprintln!(
                        "tinyeditor: markdown scroll tab-switch path={doc} line={} byte={} before_y={:.1} after_y={:.1}",
                        after.source_line, after.source_byte, before.viewport_y, after.viewport_y
                    );
                }
            },
        );
    }

    pub(super) fn load(&mut self, url: String) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(view) = &self.view
            && let Err(err) = view.load_url(&url)
        {
            self.problem = Some(format!("{url} did not load: {err}"));
        }
        self.address.clone_from(&url);
        self.url = url;
    }

    pub(super) fn script(&self, script: &str) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(view) = &self.view {
            let _ = view.evaluate_script(script);
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = script;
    }
}
