//! The image formats a classification judges, sniffed from the head of the bytes.

/// The format clasify judges under `assets` (a PNG with its IHDR, or a JPEG),
/// from the head of the bytes.
pub fn judgeable_image_format(bytes: &[u8]) -> Option<&'static str> {
    match imagesize::image_type(bytes) {
        Ok(imagesize::ImageType::Png)
            if bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") && bytes.len() >= 33 =>
        {
            Some("png")
        }
        Ok(imagesize::ImageType::Jpeg) => Some("jpeg"),
        _ => None,
    }
}

/// Whether `head` starts a PNG or JPEG image clasify accepts under `assets`.
pub fn is_judgeable_image(head: &[u8]) -> bool {
    judgeable_image_format(head).is_some()
}
