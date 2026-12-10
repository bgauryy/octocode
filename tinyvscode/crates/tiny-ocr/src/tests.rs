use super::*;

const HELLO: &[u8] = include_bytes!("../tests/fixtures/ocr-hello.png");

fn near(got: [f32; 4], want: [f32; 4]) -> bool {
    got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6)
}

#[test]
fn top_left_box_flips_the_vertical_origin_and_clamps() {
    let flipped = top_left_box(0.25, 0.5, 0.5, 0.25);
    assert!(near(flipped, [0.25, 0.25, 0.5, 0.25]), "{flipped:?}");
    let clamped = top_left_box(-0.1, 0.9, 0.5, 0.5);
    assert!(near(clamped, [0.0, 0.0, 0.4, 0.1]), "{clamped:?}");
}

#[test]
fn empty_input_is_refused_before_any_recognizer_runs() {
    let err = recognize(&[], &[]).unwrap_err().to_string();
    assert!(err.contains("empty"), "{err}");
}

#[test]
fn line_serializes_its_bounds_as_box() {
    let line = Line {
        text: "a".to_owned(),
        confidence: Some(1.0),
        bounds: [0.0, 0.0, 1.0, 1.0],
    };
    let json = serde_json::to_value(&line).unwrap();
    assert_eq!(json["box"], serde_json::json!([0.0, 0.0, 1.0, 1.0]));
    assert!(json.get("bounds").is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn vision_reads_the_fixture_lines_in_order() {
    assert_eq!(engine(), Some("apple-vision"));
    let found = recognize(HELLO, &[]).unwrap();
    let texts: Vec<&str> = found.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["TINY-OCR-4711", "second line of text"], "{found:?}");
    for line in &found.lines {
        assert!(line.confidence.is_some_and(|c| (0.0..=1.0).contains(&c)));
        let [x, y, w, h] = line.bounds;
        assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0 && x + w <= 1.0 && y + h <= 1.0);
    }
    assert!(
        found.lines[0].bounds[1] < found.lines[1].bounds[1],
        "first line sits higher"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn vision_refuses_an_unsupported_language_and_lists_the_supported_ones() {
    let err = recognize(HELLO, &["xx-NOPE".to_owned()])
        .unwrap_err()
        .to_string();
    assert!(err.contains("xx-NOPE") && err.contains("en-US"), "{err}");
    let found = recognize(HELLO, &["en-US".to_owned()]).unwrap();
    assert_eq!(found.languages, ["en-US"]);
}

#[test]
fn non_images_are_refused_by_their_leading_bytes() {
    assert_eq!(image_format(HELLO), Some("png"));
    assert_eq!(image_format(b"GIF89a...."), Some("gif"));
    assert_eq!(image_format(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
    assert_eq!(image_format(b"\0\0\0\x18ftypheic"), Some("heic"));
    assert_eq!(image_format(b"%PDF-1.7"), None);
    let err = recognize(b"fn main() {}", &[]).unwrap_err().to_string();
    assert!(err.contains("not a supported image"), "{err}");
}

#[cfg(target_os = "macos")]
#[test]
fn vision_survives_a_truncated_image() {
    // A cut-off file either fails to decode or decodes to fewer lines; it never crashes.
    match recognize(&HELLO[..HELLO.len() / 2], &[]) {
        Ok(found) => assert!(found.lines.len() <= 2),
        Err(err) => assert!(
            format!("{err:#}").contains("could not be decoded"),
            "{err:#}"
        ),
    }
}

#[test]
fn a_missing_confidence_is_left_out_of_the_json() {
    let line = Line {
        text: "a".to_owned(),
        confidence: None,
        bounds: [0.0; 4],
    };
    assert!(
        serde_json::to_value(&line)
            .unwrap()
            .get("confidence")
            .is_none()
    );
}

#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn platforms_without_a_recognizer_report_none() {
    assert_eq!(engine(), None);
    assert!(recognize(HELLO, &[]).is_err());
}
