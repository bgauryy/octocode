use std::path::PathBuf;
use std::sync::Arc;

use super::*;

fn tiny_png_b64() -> String {
    // Build a real 2x2 RGBA PNG in-memory using `::png::Encoder`.
    let mut png_bytes = Vec::new();
    {
        let mut enc = ::png::Encoder::new(&mut png_bytes, 2, 2);
        enc.set_color(::png::ColorType::Rgba);
        enc.set_depth(::png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let pixels: [u8; 16] = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 255,
        ];
        writer.write_image_data(&pixels).unwrap();
    }
    encode_b64(&png_bytes)
}

fn encode_b64(bytes: &[u8]) -> String {
    const LUT: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let digit = |index: u8| char::from(LUT[usize::from(index)]);
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(digit(b0 >> 2));
        out.push(digit(((b0 & 0x03) << 4) | (b1 >> 4)));
        if chunk.len() > 1 {
            out.push(digit(((b1 & 0x0F) << 2) | (b2 >> 6)));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(digit(b2 & 0x3F));
        } else {
            out.push('=');
        }
    }
    out
}

#[test]
fn kitty_chunked_png_query_and_file_rejection_work_byte_by_byte() {
    let b64 = tiny_png_b64();
    let mid = b64.len() / 2;
    let stream = format!(
        "hello\x1b_Gi=7,a=q,t=d,f=24,s=1,v=1;AAAA\x1b\\\
         \x1b_Gi=9,a=T,f=100,c=6,r=3,m=1;{}\x1b\\\
         \x1b_Gm=0;{}\x1b\\\
         \x1b_Gi=11,a=T,t=f;L2V0Yy9wYXNzd2Q=\x1b\\world",
        &b64[..mid],
        &b64[mid..]
    );

    let mut scanner = EscapeScanner::new();
    let mut pass = Vec::new();
    let mut cmds = Vec::new();
    // Feed 1 byte at a time to prove chunk-split resilience.
    for b in stream.bytes() {
        scanner.feed(&[b], &mut pass, &mut cmds);
    }

    let mut all_text = Vec::new();
    for c in &cmds {
        if let ScannerCommand::FlushPassthrough(chunk) = c {
            all_text.extend_from_slice(chunk);
        }
    }
    all_text.extend_from_slice(&pass);
    assert_eq!(std::str::from_utf8(&all_text).unwrap(), "helloworld");
    assert!(cmds.iter().any(|c| matches!(
        c,
        ScannerCommand::PtyReply(r) if r == b"\x1b_Gi=7;OK\x1b\\"
    )));
    assert!(cmds.iter().any(|c| matches!(
        c,
        ScannerCommand::StoreImage {
            id: Some(9),
            image,
            place: Some(CellSizing { cols: Some(6), rows: Some(3), do_not_move_cursor: false }),
        } if image.width == 2 && image.height == 2 && image.byte_len() == 16
    )));
    // `t=f` must be rejected with an error reply and never stored.
    assert!(cmds.iter().any(|c| matches!(
        c,
        ScannerCommand::PtyReply(r) if std::str::from_utf8(r).unwrap().contains("Gi=11;EBADF")
    )));
}

#[test]
fn kitty_zlib_rgba_iterm2_osc1337_and_osc7_cwd_parse_cleanly() {
    let raw_rgba = [128u8; 16]; // 2x2 RGBA
    // Valid RFC 1950 zlib stream with one stored deflate block (len=16, nlen=0xFFEF) + Adler-32.
    let mut zlib = vec![0x78, 0x01, 0x01, 16, 0, 0xEF, 0xFF];
    zlib.extend_from_slice(&raw_rgba);
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in &raw_rgba {
        s1 = (s1 + u32::from(b)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
    let compressed_b64 = encode_b64(&zlib);
    let png_b64 = tiny_png_b64();

    let stream = format!(
        "\x1b_Ga=T,f=32,s=2,v=2,o=z;{compressed_b64}\x1b\\\
         \x1b]1337;File=inline=1;width=8;height=4:{png_b64}\x07\
         \x1b]7;file://localhost/tmp/%D7%A9%D7%9C%D7%95%D7%9D\x1b\\"
    );

    let mut scanner = EscapeScanner::new();
    let mut pass = Vec::new();
    let mut cmds = Vec::new();
    scanner.feed(stream.as_bytes(), &mut pass, &mut cmds);

    assert!(pass.is_empty());
    let stored_count = cmds
        .iter()
        .filter(|c| matches!(c, ScannerCommand::StoreImage { .. }))
        .count();
    assert_eq!(stored_count, 2);
    assert!(cmds.iter().any(|c| matches!(
        c,
        ScannerCommand::CwdChanged(p) if p == &PathBuf::from("/tmp/שלום")
    )));
}

#[test]
fn image_store_enforces_lru_memory_budget() {
    let mut store = TerminalImageStore::new();
    let chunk_w = 1024u32;
    let chunk_h = 1024u32; // 4 MiB each
    let buf = Arc::new(vec![0u8; usize::try_from(chunk_w * chunk_h * 4).unwrap()]);

    // Insert 8 x 4 MiB = 32 MiB; budget is 24 MiB so oldest 2 must be evicted.
    for id in 1..=8u32 {
        store.insert_image(
            Some(id),
            DecodedImage {
                width: chunk_w,
                height: chunk_h,
                rgba: Arc::clone(&buf),
            },
        );
    }
    assert!(store.total_bytes() <= MAX_IMAGE_STORE_BYTES);
    assert!(!store.has_image(1));
    assert!(!store.has_image(2));
    assert!(store.has_image(8));

    // Refreshing image 3 via `get_decoded` must protect it from eviction on the next insert.
    assert!(store.get_decoded(3).is_some());
    store.insert_image(
        Some(9),
        DecodedImage {
            width: chunk_w,
            height: chunk_h,
            rgba: Arc::clone(&buf),
        },
    );
    assert!(store.has_image(3));
    assert!(!store.has_image(4));
    assert!(store.has_image(9));
}

#[test]
fn osc133_prompt_marks_parse_and_shift_with_scrollback() {
    let mut scanner = EscapeScanner::new();
    let mut pass = Vec::new();
    let mut cmds = Vec::new();
    scanner.feed(
        b"out\n\x1b]133;A\x07$ \x1b]133;B\x07\x1b]133;C\x07\x1b]133;D;42\x07\x1b]133;A\x1b\\",
        &mut pass,
        &mut cmds,
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ScannerCommand::PromptStart))
    );
    assert!(
        cmds.iter()
            .any(|c| matches!(c, ScannerCommand::CommandFinished(Some(42))))
    );

    let mut store = TerminalImageStore::new();
    store.record_prompt(0);
    store.record_command_finished(Some(0));
    store.record_prompt(3);
    store.on_grid_scrolled(2, -10);
    assert_eq!(
        store.prompts().iter().copied().collect::<Vec<_>>(),
        vec![
            PromptMark {
                abs_line: -2,
                exit_code: Some(0),
            },
            PromptMark {
                abs_line: 1,
                exit_code: None,
            },
        ]
    );
}

#[test]
fn dec_mode_2026_sync_output_and_decrqm_work_chunked_and_compound() {
    let mut scanner = EscapeScanner::new();
    let mut pass = Vec::new();
    let mut cmds = Vec::new();
    let stream = b"\x1b[?2026$p\x1b[?2026h\x1b[?2026$pframe-body\x1b[?2026l\x1b[?2026$p\x1b[?1049;2026hX\x1bc";
    for &byte in stream {
        scanner.feed(&[byte], &mut pass, &mut cmds);
    }
    let replies: Vec<Vec<u8>> = cmds
        .iter()
        .filter_map(|c| match c {
            ScannerCommand::PtyReply(r) => Some(r.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        replies,
        vec![
            b"\x1b[?2026;2$y".to_vec(),
            b"\x1b[?2026;1$y".to_vec(),
            b"\x1b[?2026;2$y".to_vec(),
        ]
    );
    let begins = cmds
        .iter()
        .filter(|c| matches!(c, ScannerCommand::BeginSyncUpdate))
        .count();
    let ends = cmds
        .iter()
        .filter(|c| matches!(c, ScannerCommand::EndSyncUpdate))
        .count();
    assert_eq!((begins, ends), (2, 2));
}

#[test]
fn osc_7501_query_upsert_lifetime_reset_and_hierarchical_clear() {
    use super::program_status::{PaneProgramStatus, ProgramState};

    let mut scanner = EscapeScanner::new();
    let mut pass = Vec::new();
    let mut cmds = Vec::new();
    // 1. Capability query `?` + blocked record with base64 `Apply?` (`QXBwbHk/`) + child sub-task
    //    + done record, followed by `OSC 133;D;130` and `OSC 133;A` prompt start.
    scanner.feed(
        b"\x1b]7501;?\x1b\\\
          \x1b]7501;state=blocked:id=agent/perm:kind=permission:app=claude:msg=QXBwbHk/\x1b\\\
          \x1b]7501;state=working:id=agent/sub:progress=65\x07\
          \x1b]7501;state=done:id=build:app=cargo\x1b\\",
        &mut pass,
        &mut cmds,
    );

    let mut status = PaneProgramStatus::default();
    let mut replies = Vec::new();
    for cmd in cmds.drain(..) {
        match cmd {
            ScannerCommand::PtyReply(r) => replies.push(r),
            ScannerCommand::ProgramStatus(act) => status.apply_osc7501(act),
            _ => {}
        }
    }
    assert_eq!(replies, vec![b"\x1b]7501;1\x1b\\".to_vec()]);
    let dom = status.dominant().expect("dominant blocked record");
    assert_eq!(dom.state, ProgramState::Blocked);
    assert_eq!(dom.msg.as_deref(), Some("Apply?"));
    assert_eq!(status.records().len(), 3);

    // `OSC 133;D;130` + `OSC 133;A` must drop `working` and `blocked` while keeping `done`.
    scanner.feed(
        b"\x1b]133;D;130\x1b\\\x1b]133;A\x1b\\",
        &mut pass,
        &mut cmds,
    );
    for cmd in cmds.drain(..) {
        match cmd {
            ScannerCommand::CommandFinished(c) => status.on_command_finished(c),
            ScannerCommand::PromptStart => status.on_prompt_start(),
            _ => {}
        }
    }
    assert_eq!(status.last_exit_code, Some(130));
    assert_eq!(status.records().len(), 1);
    assert_eq!(status.dominant().unwrap().state, ProgramState::Done);

    // Hierarchical `state=clear:id=tree` removes `tree` and `tree/leaf` while leaving `other`.
    scanner.feed(
        b"\x1b]7501;state=error:id=tree\x1b\\\
          \x1b]7501;state=error:id=tree/leaf\x1b\\\
          \x1b]7501;state=error:id=other\x1b\\\
          \x1b]7501;state=clear:id=tree\x1b\\",
        &mut pass,
        &mut cmds,
    );
    for cmd in cmds.drain(..) {
        if let ScannerCommand::ProgramStatus(act) = cmd {
            status.apply_osc7501(act);
        }
    }
    assert_eq!(
        status
            .records()
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        vec!["build", "other"]
    );
    status.on_user_input();
    assert!(status.records().is_empty());
}
