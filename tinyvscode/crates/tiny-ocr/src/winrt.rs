//! `Windows.Media.Ocr` (Windows 10+). Microsoft lists it among the APIs "supported only" with
//! package identity, yet unpackaged executables run it (the `windows-rs` OCR sample, `PowerToys` Text
//! Extractor, screenpipe); the probe treats any activation failure or missing OCR language as "no
//! engine", so the tool simply stays hidden where it cannot run.
//!
//! Every call here is a safe binding. Async operations block with `join()`; callers run this in
//! the worker process, never on a UI thread. With no COM apartment on the thread, windows-core
//! joins the process-wide multithreaded apartment by itself.

use anyhow::{Context, Result, anyhow, bail};
use windows::Foundation::Rect;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Media::Ocr::{OcrEngine, OcrLine};
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Storage::Streams::InMemoryRandomAccessStream;
use windows::core::HSTRING;

use super::{Line, Recognized};

const ENGINE: &str = "windows-media-ocr";

fn err(error: &windows::core::Error) -> anyhow::Error {
    // A WinRT `null` (no engine for these languages) arrives as an error with HRESULT 0.
    if error.code().is_ok() {
        anyhow!("no OCR language is installed (Settings > Time & language > Language)")
    } else {
        anyhow!("{error}")
    }
}

pub(super) fn engine() -> Option<&'static str> {
    let languages = OcrEngine::AvailableRecognizerLanguages().ok()?;
    (languages.Size().ok()? > 0).then_some(ENGINE)
}

fn supported_languages() -> Result<Vec<String>> {
    let languages = OcrEngine::AvailableRecognizerLanguages().map_err(|e| err(&e))?;
    let mut tags = Vec::new();
    for language in &languages {
        tags.push(language.LanguageTag().map_err(|e| err(&e))?.to_string());
    }
    Ok(tags)
}

/// One engine for the first asked language (a `WinRT` engine recognizes one language), else for the
/// user's profile languages, else for the first installed OCR language.
fn pick_engine(languages: &[String]) -> Result<(OcrEngine, Vec<String>)> {
    if let Some(first) = languages.first() {
        let supported = supported_languages()?;
        for tag in languages {
            let language =
                Language::CreateLanguage(&HSTRING::from(tag.as_str())).map_err(|e| err(&e))?;
            if !OcrEngine::IsLanguageSupported(&language).map_err(|e| err(&e))? {
                bail!(
                    "unsupported OCR language {tag}; supported: {}",
                    supported.join(", ")
                );
            }
        }
        let language =
            Language::CreateLanguage(&HSTRING::from(first.as_str())).map_err(|e| err(&e))?;
        let engine = OcrEngine::TryCreateFromLanguage(&language).map_err(|e| err(&e))?;
        return Ok((engine, vec![first.clone()]));
    }
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok((engine, Vec::new()));
    }
    let available = OcrEngine::AvailableRecognizerLanguages().map_err(|e| err(&e))?;
    let language = available.GetAt(0).map_err(|e| err(&e))?;
    let engine = OcrEngine::TryCreateFromLanguage(&language).map_err(|e| err(&e))?;
    Ok((engine, Vec::new()))
}

pub(super) fn recognize(image: &[u8], languages: &[String]) -> Result<Recognized> {
    let (engine, used) = pick_engine(languages)?;
    let stream = InMemoryRandomAccessStream::new().map_err(|e| err(&e))?;
    let buffer = CryptographicBuffer::CreateFromByteArray(image).map_err(|e| err(&e))?;
    stream
        .WriteAsync(&buffer)
        .and_then(|op| op.join())
        .map_err(|e| err(&e))?;
    stream.Seek(0).map_err(|e| err(&e))?;
    let decoder = BitmapDecoder::CreateAsync(&stream)
        .and_then(|op| op.join())
        .map_err(|e| err(&e))
        .context("the image could not be decoded")?;

    // The engine refuses images above its own limit; scale down to it, keeping the aspect.
    let (width, height) = (
        decoder.PixelWidth().map_err(|e| err(&e))?,
        decoder.PixelHeight().map_err(|e| err(&e))?,
    );
    let max = OcrEngine::MaxImageDimension().map_err(|e| err(&e))?;
    let (scaled_w, scaled_h) = fit(width, height, max);
    let transform = BitmapTransform::new().map_err(|e| err(&e))?;
    transform.SetScaledWidth(scaled_w).map_err(|e| err(&e))?;
    transform.SetScaledHeight(scaled_h).map_err(|e| err(&e))?;
    transform
        .SetInterpolationMode(BitmapInterpolationMode::Fant)
        .map_err(|e| err(&e))?;
    let bitmap = decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .and_then(|op| op.join())
        .map_err(|e| err(&e))
        .context("the image could not be decoded")?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .and_then(|op| op.join())
        .map_err(|e| err(&e))?;

    let mut lines = Vec::new();
    for line in &result.Lines().map_err(|e| err(&e))? {
        lines.push(line_of(&line, f64::from(scaled_w), f64::from(scaled_h))?);
    }
    Ok(Recognized {
        engine: ENGINE,
        languages: used,
        lines,
    })
}

/// Pixel size that fits `max` on the longer side, never upscaling and never zero.
fn fit(width: u32, height: u32, max: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    if longest <= max {
        return (width.max(1), height.max(1));
    }
    let scale = |side: u32| {
        u32::try_from(u64::from(side) * u64::from(max) / u64::from(longest))
            .unwrap_or(max)
            .max(1)
    };
    (scale(width), scale(height))
}

/// A `WinRT` line has no rectangle: its box is the union of its words', normalized by the bitmap.
fn line_of(line: &OcrLine, width: f64, height: f64) -> Result<Line> {
    let mut union: Option<Rect> = None;
    for word in &line.Words().map_err(|e| err(&e))? {
        let next = word.BoundingRect().map_err(|e| err(&e))?;
        union = Some(match union {
            None => next,
            Some(acc) => {
                let (left, top) = (acc.X.min(next.X), acc.Y.min(next.Y));
                Rect {
                    X: left,
                    Y: top,
                    Width: (acc.X + acc.Width).max(next.X + next.Width) - left,
                    Height: (acc.Y + acc.Height).max(next.Y + next.Height) - top,
                }
            }
        });
    }
    let rect = union.unwrap_or(Rect {
        X: 0.0,
        Y: 0.0,
        Width: 0.0,
        Height: 0.0,
    });
    let norm = |v: f32, side: f64| (f64::from(v) / side).clamp(0.0, 1.0);
    let (left, top) = (norm(rect.X, width), norm(rect.Y, height));
    let (wide, tall) = (
        norm(rect.X + rect.Width, width) - left,
        norm(rect.Y + rect.Height, height) - top,
    );
    #[expect(
        clippy::cast_possible_truncation,
        reason = "normalized fractions in 0..=1 fit f32"
    )]
    let bounds = [left as f32, top as f32, wide as f32, tall as f32];
    Ok(Line {
        text: line.Text().map_err(|e| err(&e))?.to_string(),
        confidence: None,
        bounds,
    })
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn fit_scales_only_images_above_the_engine_limit() {
        assert_eq!(fit(800, 600, 10_000), (800, 600));
        assert_eq!(fit(20_000, 10_000, 10_000), (10_000, 5_000));
        assert_eq!(fit(1, 30_000, 10_000), (1, 10_000));
        assert_eq!(fit(0, 0, 10_000), (1, 1));
    }
}
