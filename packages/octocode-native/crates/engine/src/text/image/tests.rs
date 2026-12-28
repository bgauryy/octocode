use super::*;

fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.resize(33, 0);
    bytes
}

fn jpeg_with_app0_and_sof(sof_marker: u8, width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![
        0xff, 0xd8, // SOI
        0xff, 0xe0, 0x00, 0x10, // APP0 (16 bytes incl. length)
    ];
    bytes.extend_from_slice(b"JFIF\0\x01\x01\0\x00\x01\x00\x01\0\0");
    // Extra 0xFF fill bytes before SOF marker are valid per ITU T.81 B.1.1.2.
    bytes.extend_from_slice(&[0xff, 0xff, sof_marker, 0x00, 0x0b, 0x08]);
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
    bytes
}

#[test]
fn png_sniff_and_dimensions_parse_ihdr_and_reject_short_prefixes() {
    let valid = png_header(1920, 1080);
    assert_eq!(judgeable_image_format(&valid), Some("png"));
    assert!(is_judgeable_image(&valid));
    assert_eq!(judgeable_image_dimensions(&valid), Some((1920, 1080)));

    let short = &valid[..32];
    assert_eq!(judgeable_image_format(short), None);
    assert_eq!(judgeable_image_dimensions(short), None);
}

#[test]
fn jpeg_sniff_and_dimensions_walk_segments_and_skip_dht_dac() {
    for marker in [0xc0_u8, 0xc2, 0xc9, 0xde] {
        let valid = jpeg_with_app0_and_sof(marker, 640, 480);
        assert_eq!(judgeable_image_format(&valid), Some("jpeg"));
        assert_eq!(judgeable_image_dimensions(&valid), Some((640, 480)));
    }

    // 0xC4 is DHT (Huffman table), not SOF; parser must skip it and read the real SOF2 after it.
    let mut with_dht = vec![
        0xff, 0xd8, // SOI
        0xff, 0xc4, 0x00, 0x08, 1, 2, 3, 4, 5, 6, // DHT segment
        0xff, 0xc2, 0x00, 0x07, 0x08, 0x01, 0x00, 0x02, 0x00, // SOF2: height=256, width=512
    ];
    assert_eq!(judgeable_image_dimensions(&with_dht), Some((512, 256)));

    // Truncated segment or bare SOI head is recognized as jpeg format on head, but has no dimensions.
    assert_eq!(judgeable_image_format(&[0xff, 0xd8, 0xff]), Some("jpeg"));
    assert_eq!(judgeable_image_dimensions(&[0xff, 0xd8, 0xff]), None);
    with_dht.truncate(with_dht.len() - 1);
    assert_eq!(judgeable_image_dimensions(&with_dht), None);
}
