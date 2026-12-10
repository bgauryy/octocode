use super::*;

#[test]
fn inline_image_decodes_off_thread_and_survives_surrounding_stream_updates() {
    let ctx = tiny_ui::typeface::test_context();
    let folder = Folder::Worktree(std::path::PathBuf::from("."));
    let mut encoded = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
        12,
        6,
        image::Rgba([255, 0, 0, 255]),
    ))
    .write_to(&mut encoded, image::ImageFormat::Png)
    .unwrap();
    let bytes: Arc<[u8]> = encoded.into_inner().into();
    let mut original = Picture::inline(bytes.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let texture = loop {
        match original.preview(&ctx, &folder) {
            Thumbnail::Ready(texture) => break texture,
            Thumbnail::Unavailable => panic!("valid PNG must decode"),
            Thumbnail::Loading => {
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    };
    assert_eq!(texture.resolution(), [12, 6]);
    let mut reparsed = Picture::inline(bytes);
    reparsed.keep(&original);
    assert!(
        matches!(reparsed.preview(&ctx, &folder), Thumbnail::Ready(t) if t.id() == texture.id())
    );
    assert!(reparsed.size(4.0).x <= 4.0);
    let draw = |events| {
        ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                let response = ui.allocate_response(egui::vec2(100.0, 60.0), egui::Sense::click());
                original.inspect(ui, &texture, response);
            },
        )
        .drop_without_applying_deltas();
    };
    draw(vec![]);
    let pos = egui::pos2(30.0, 30.0);
    for pressed in [true, false] {
        draw(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    assert_eq!(
        ctx.data(|d| d.get_temp::<bool>(Id::unique(("chat-image-preview", original.id)))),
        Some(true)
    );
}

#[test]
fn invalid_images_remain_unavailable_and_remote_urls_are_not_loaded() {
    let folder = Folder::Worktree(std::path::PathBuf::from("."));
    assert!(decode(&folder, &Source::Inline(Arc::from(&b"not an image"[..]))).is_none());
    assert!(Picture::workspace("https://example.invalid/picture.png").is_none());
    assert!(decode(&folder, &Source::Workspace(Arc::from("../outside.png"))).is_none());
}
