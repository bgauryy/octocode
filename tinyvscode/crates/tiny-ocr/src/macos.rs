//! Apple Vision (`VNRecognizeTextRequest`, macOS 10.15+; automatic language detection 13+).

use anyhow::{Context, Result, bail};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObjectProtocol};
use objc2::{AllocAnyThread, sel};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};
use objc2_vision::{
    VNImageRequestHandler, VNRecognizeTextRequest, VNRecognizedTextObservation, VNRequest,
    VNRequestTextRecognitionLevel,
};

use super::{Line, Recognized, top_left_box};

const ENGINE: &str = "apple-vision";

pub(super) fn engine() -> Option<&'static str> {
    AnyClass::get(c"VNRecognizeTextRequest").map(|_| ENGINE)
}

fn languages_of(request: &VNRecognizeTextRequest) -> Result<Vec<String>> {
    #[expect(
        unsafe_code,
        reason = "objc2-vision marks this query unsafe; it only reads the request's configuration"
    )]
    // SAFETY: `request` is a live, fully initialized VNRecognizeTextRequest; the method takes no
    // arguments besides the error out-pointer objc2 manages, and exists since macOS 12, the
    // oldest system tinyeditor supports (docs/RELEASING.md).
    let found = unsafe { request.supportedRecognitionLanguagesAndReturnError() };
    let list = found.map_err(|err| anyhow::anyhow!("{}", err.localizedDescription()))?;
    Ok(list.iter().map(|s| s.to_string()).collect())
}

pub(super) fn recognize(image: &[u8], languages: &[String]) -> Result<Recognized> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    request.setUsesLanguageCorrection(true);
    if languages.is_empty() {
        // macOS 13+; sending the selector on macOS 12 would raise "unrecognized selector".
        if request.respondsToSelector(sel!(setAutomaticallyDetectsLanguage:)) {
            request.setAutomaticallyDetectsLanguage(true);
        }
    } else {
        let supported = languages_of(&request)?;
        let unknown: Vec<&str> = languages
            .iter()
            .filter(|l| !supported.iter().any(|s| s.eq_ignore_ascii_case(l)))
            .map(String::as_str)
            .collect();
        if !unknown.is_empty() {
            bail!(
                "unsupported OCR language(s) {}; supported: {}",
                unknown.join(", "),
                supported.join(", ")
            );
        }
        let names: Vec<Retained<NSString>> =
            languages.iter().map(|l| NSString::from_str(l)).collect();
        request.setRecognitionLanguages(&NSArray::from_retained_slice(&names));
    }

    let data = NSData::with_bytes(image);
    let handler = VNImageRequestHandler::initWithData_options(
        VNImageRequestHandler::alloc(),
        &data,
        &NSDictionary::new(),
    );
    let as_request: &VNRequest = &request;
    handler
        .performRequests_error(&NSArray::from_slice(&[as_request]))
        .map_err(|err| anyhow::anyhow!("{}", err.localizedDescription()))
        .context("the image could not be decoded or recognized")?;

    let lines = request
        .results()
        .map(|found| found.iter().filter_map(|obs| line_of(&obs)).collect())
        .unwrap_or_default();
    Ok(Recognized {
        engine: ENGINE,
        languages: languages.to_vec(),
        lines,
    })
}

fn line_of(observation: &VNRecognizedTextObservation) -> Option<Line> {
    let best = observation.topCandidates(1).firstObject()?;
    #[expect(
        unsafe_code,
        reason = "objc2-vision marks this getter unsafe; it returns a plain CGRect by value"
    )]
    // SAFETY: `observation` is a live VNRecognizedTextObservation from a finished request;
    // `boundingBox` is a read-only property returning a CGRect value, with no pointers to keep.
    let rect = unsafe { observation.boundingBox() };
    Some(Line {
        text: best.string().to_string(),
        confidence: Some(best.confidence()),
        bounds: top_left_box(
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        ),
    })
}
