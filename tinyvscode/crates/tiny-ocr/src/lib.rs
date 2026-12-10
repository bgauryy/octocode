//! The operating system's own text recognizer behind one small API: Apple Vision
//! (`VNRecognizeTextRequest`) on macOS, `Windows.Media.Ocr` on Windows 10+; every other platform
//! reports no engine.
//!
//! [`engine`] answers whether this machine can recognize text at all; the host lists its `ocr`
//! tool only when it does. [`recognize`] decodes one image and returns every recognized line with
//! its confidence and a normalized top-left box. Decoding attacker-chosen images runs the OS image
//! decoders, so hosts call [`recognize`] inside a short-lived worker process, never in their own.
//!
//! This is the one library crate that talks to OS frameworks, so it denies `unsafe_code` instead
//! of forbidding it; each `unsafe` call carries `#[expect(unsafe_code, reason = "...")]` and a
//! `SAFETY:` comment.
#![deny(unsafe_code)]

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(windows)]
mod winrt;
#[cfg(windows)]
use winrt as os;

use anyhow::Result;
use serde::Serialize;

/// One recognized line of text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    pub text: String,
    /// The recognizer's confidence, `0.0..=1.0`; absent where the recognizer reports none
    /// (`Windows.Media.Ocr`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    /// `[x, y, width, height]` as fractions of the image, origin at the top-left corner.
    #[serde(rename = "box")]
    pub bounds: [f32; 4],
}

/// Every line the recognizer found in one image, in its reading order.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Recognized {
    pub engine: &'static str,
    /// The languages asked for; empty when the recognizer chose them itself.
    pub languages: Vec<String>,
    pub lines: Vec<Line>,
}

/// The id of the text recognizer this machine offers (`apple-vision`, `windows-media-ocr`), or
/// `None` when it has none.
#[must_use]
pub fn engine() -> Option<&'static str> {
    #[cfg(any(target_os = "macos", windows))]
    {
        os::engine()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        None
    }
}

/// Recognizes the text in one encoded image (png, jpeg, tiff, heic, gif, bmp, webp). With no
/// `languages`, the recognizer picks them (automatic detection where the OS supports it). A
/// language the recognizer does not support is refused with the supported list.
pub fn recognize(image: &[u8], languages: &[String]) -> Result<Recognized> {
    anyhow::ensure!(!image.is_empty(), "the image file is empty");
    anyhow::ensure!(
        image_format(image).is_some(),
        "not a supported image (png, jpeg, tiff, heic, gif, bmp, webp)"
    );
    #[cfg(any(target_os = "macos", windows))]
    {
        os::recognize(image, languages)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = languages;
        anyhow::bail!("this platform has no text recognizer")
    }
}

/// The image format named by the file's leading bytes, or `None` for anything else.
fn image_format(bytes: &[u8]) -> Option<&'static str> {
    let at = |offset: usize, magic: &[u8]| bytes.get(offset..offset + magic.len()) == Some(magic);
    if at(0, b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if at(0, &[0xFF, 0xD8, 0xFF]) {
        Some("jpeg")
    } else if at(0, b"II*\0") || at(0, b"MM\0*") {
        Some("tiff")
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        Some("gif")
    } else if at(0, b"BM") {
        Some("bmp")
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        Some("webp")
    } else if at(4, b"ftyp")
        && [b"heic", b"heix", b"mif1", b"msf1", b"heis", b"hevc"]
            .iter()
            .any(|brand| at(8, *brand))
    {
        Some("heic")
    } else {
        None
    }
}

/// Converts a bottom-left-origin normalized rectangle (Vision's frame) to `[x, y, w, h]` with a
/// top-left origin, clamped to the image.
#[cfg_attr(
    not(target_os = "macos"),
    allow(dead_code, reason = "used by the macOS recognizer and tests")
)]
fn top_left_box(x: f64, y: f64, width: f64, height: f64) -> [f32; 4] {
    let clamp = |v: f64| v.clamp(0.0, 1.0);
    let (x0, x1) = (clamp(x), clamp(x + width));
    let (y0, y1) = (clamp(1.0 - (y + height)), clamp(1.0 - y));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "normalized fractions in 0..=1 fit f32"
    )]
    [x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32]
}

#[cfg(test)]
mod tests;
