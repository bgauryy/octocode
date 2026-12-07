//! The app's one-line notices as notifications, keyed by their text.

use crate::notification::{Level, Notification, Source};

/// The key prefix of notifications made by [`Notification::from_notice`].
pub const NOTICE_KEY_PREFIX: &str = "notice:";
/// Notices longer than this keep a short prefix plus a 64-bit hash in `key` rather than
/// copying the whole body a second time.
const MAX_NOTICE_KEY_TEXT: usize = 256;
const NOTICE_KEY_HEAD: usize = 128;

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn notice_key(text: &str) -> String {
    if text.len() <= MAX_NOTICE_KEY_TEXT {
        return format!("{NOTICE_KEY_PREFIX}{text}");
    }
    let mut cut = NOTICE_KEY_HEAD.min(text.len());
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!(
        "{NOTICE_KEY_PREFIX}{}#{:016x}",
        &text[..cut],
        fnv1a64(text.as_bytes())
    )
}

impl Notification {
    /// The app's one-line notices: the first line is the title, the rest the body. Notices with
    /// the same text replace each other; an error is a [`Level::Error`] and stays until dismissed.
    pub fn from_notice(text: &str, error: bool) -> Self {
        let level = if error { Level::Error } else { Level::Info };
        let (title, body) = match text.split_once('\n') {
            Some((title, rest)) if !rest.trim().is_empty() => (title, Some(rest.trim_end())),
            _ => (text.trim_end(), None),
        };
        let mut notification = Self::new(notice_key(text), title, level, Source::App);
        notification.body = body.map(str::to_owned);
        notification
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Center;
    use crate::test_support::{FakeStore, LIMITS};

    #[test]
    fn from_notice_keeps_today_s_behavior() {
        let ok = Notification::from_notice("Committed", false);
        assert_eq!(
            (ok.title.as_str(), ok.level, ok.body.as_deref()),
            ("Committed", Level::Info, None)
        );
        assert!(ok.is_timed());
        assert_eq!(ok.source, Source::App);

        let err = Notification::from_notice("git failed\nfatal: no upstream\n", true);
        assert_eq!(err.title, "git failed");
        assert_eq!(err.body.as_deref(), Some("fatal: no upstream"));
        assert!(!err.is_timed());
        assert!(err.key.starts_with(NOTICE_KEY_PREFIX));

        let store = FakeStore::default();
        let mut center = Center::new(LIMITS);
        center.post(Notification::from_notice("Committed", false), &store);
        center.post(Notification::from_notice("Committed", false), &store);
        center.post(Notification::from_notice("Pushed", false), &store);
        assert_eq!(center.visible().len(), 2, "the same text does not stack");
    }

    #[test]
    fn long_from_notice_bounds_key_and_still_deduplicates() {
        let body = "detail line\n".repeat(1_000);
        let text_a = format!("Build failed\n{body}tail-a");
        let text_b = format!("Build failed\n{body}tail-b");
        let a1 = Notification::from_notice(&text_a, true);
        let a2 = Notification::from_notice(&text_a, true);
        let b = Notification::from_notice(&text_b, true);
        assert!(a1.key.starts_with(NOTICE_KEY_PREFIX));
        assert!(a1.key.len() < 256, "key length: {}", a1.key.len());
        assert_eq!(a1.key, a2.key);
        assert_ne!(a1.key, b.key);
    }
}
