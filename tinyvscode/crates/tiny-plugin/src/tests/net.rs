use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::manifest::{is_blocked_ssrf_host, is_blocked_ssrf_ip};
use crate::net::{NetRequest, fetch_checked_in};

fn scratch_root() -> tempfile::TempDir {
    let base =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/tiny-plugin-tests");
    let _ = std::fs::create_dir_all(&base);
    tempfile::TempDir::new_in(base).expect("tempdir")
}

#[test]
fn ssrf_ip_classifier_blocks_v4_v6_cgnat_imds_ula_and_ipv4_mapped() {
    for blocked in [
        "127.0.0.1",
        "0.0.0.0",
        "10.24.0.5",
        "172.16.4.1",
        "192.168.1.9",
        "169.254.169.254",
        "100.64.0.1",
        "::1",
        "::",
        "fe80::1",
        "fd00::1234",
        "::ffff:127.0.0.1",
        "::ffff:169.254.169.254",
    ] {
        let ip: IpAddr = blocked.parse().expect("ip");
        assert!(is_blocked_ssrf_ip(ip), "expected {blocked} to be blocked");
    }

    for public in ["93.184.216.34", "1.1.1.1", "2606:4700:4700::1111"] {
        let ip: IpAddr = public.parse().expect("ip");
        assert!(!is_blocked_ssrf_ip(ip), "expected {public} to be allowed");
    }

    assert!(is_blocked_ssrf_host("[::ffff:169.254.169.254]"));
    assert!(is_blocked_ssrf_host("2130706433"));
    assert!(is_blocked_ssrf_host("0x7f000001"));
    assert!(is_blocked_ssrf_host("sub.localhost"));
    assert!(!is_blocked_ssrf_host("api.github.com"));
}

#[test]
fn fetch_checked_in_pins_connect_to_isolates_0700_scratch_and_blocks_ssrf_redirect() {
    let tmp = scratch_root();
    let scratch = tmp.path().join("run/net");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();

    let srv = std::thread::spawn(move || {
        // Request 1: POST echo
        let (mut s1, _) = listener.accept().expect("accept 1");
        let mut buf = [0u8; 4096];
        let n = s1.read(&mut buf).expect("read 1");
        let req_text = String::from_utf8_lossy(&buf[..n]).into_owned();
        assert!(req_text.contains("secret-token-body"), "{req_text}");
        s1.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\npinned!")
            .expect("write 1");
        drop(s1);

        // Request 2: 302 redirect to metadata IP
        let (mut s2, _) = listener.accept().expect("accept 2");
        let _ = s2.read(&mut buf);
        s2.write_all(
            b"HTTP/1.1 302 Found\r\nLocation: https://[::ffff:169.254.169.254]/latest/meta-data\r\nContent-Length: 0\r\n\r\n",
        )
        .expect("write 2");
    });

    let perms = vec![format!("http://127.0.0.1:{port}/*"), "*://*/*".to_owned()];
    let resp = fetch_checked_in(
        &NetRequest {
            url: format!("http://127.0.0.1:{port}/echo"),
            method: "POST".to_owned(),
            headers: BTreeMap::from([("X-Test".to_owned(), "1".to_owned())]),
            body: Some("secret-token-body".to_owned()),
            body_base64: None,
            timeout_ms: Some(5_000),
        },
        &perms,
        false,
        Some(&scratch),
        None,
    )
    .expect("fetch echo");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, "pinned!");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&scratch)
            .expect("scratch metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }
    let leftover: Vec<_> = std::fs::read_dir(&scratch).expect("read scratch").collect();
    assert!(leftover.is_empty(), "temp request body must be removed");

    let Err(redir_err) = fetch_checked_in(
        &NetRequest {
            url: format!("http://127.0.0.1:{port}/redir"),
            method: "GET".to_owned(),
            headers: BTreeMap::new(),
            body: None,
            body_base64: None,
            timeout_ms: Some(5_000),
        },
        &perms,
        false,
        Some(&scratch),
        None,
    ) else {
        panic!("expected SSRF redirect to fail");
    };
    assert!(
        redir_err.to_string().contains("SSRF"),
        "unexpected error: {redir_err}"
    );
    srv.join().expect("server thread");
}

#[test]
fn fetch_checked_in_cancel_flag_terminates_stalled_curl() {
    let tmp = scratch_root();
    let scratch = tmp.path().join("run/net");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let server_done = Arc::new(AtomicBool::new(false));
    let server_done_bg = Arc::clone(&server_done);

    let srv = std::thread::spawn(move || {
        if let Ok((_sock, _)) = listener.accept() {
            while !server_done_bg.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    });

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_bg = Arc::clone(&cancel);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(120));
        cancel_bg.store(true, Ordering::Release);
    });

    let started = Instant::now();
    let Err(err) = fetch_checked_in(
        &NetRequest {
            url: format!("http://127.0.0.1:{port}/hang"),
            method: "GET".to_owned(),
            headers: BTreeMap::new(),
            body: None,
            body_base64: None,
            timeout_ms: Some(20_000),
        },
        &[format!("http://127.0.0.1:{port}/*")],
        false,
        Some(&scratch),
        Some(&cancel),
    ) else {
        panic!("expected cancelled net.fetch");
    };
    server_done.store(true, Ordering::Release);
    srv.join().expect("join server");

    assert!(err.to_string().contains("cancelled"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn fetch_checked_in_negotiates_gzip_and_blocks_decompressed_bomb_over_cap() {
    use flate2::Compression;
    use flate2::write::GzEncoder;

    let tmp = scratch_root();
    let scratch = tmp.path().join("run/net-gz");
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();

    let srv = std::thread::spawn(move || {
        // 1. Valid gzip-compressed JSON response
        let (mut s1, _) = listener.accept().expect("accept 1");
        let mut req_buf = [0u8; 4096];
        let n = s1.read(&mut req_buf).expect("read 1");
        let req_head = String::from_utf8_lossy(&req_buf[..n]).to_ascii_lowercase();
        assert!(
            req_head.contains("accept-encoding:") && req_head.contains("gzip"),
            "expected curl --compressed Accept-Encoding header, got: {req_head}"
        );
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(br#"{"status":"compressed-ok"}"#).unwrap();
        let body = gz.finish().unwrap();
        write!(
            s1,
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .unwrap();
        s1.write_all(&body).unwrap();
        drop(s1);

        // 2. Small gzip bomb (~6 KiB wire) that inflates past 4 MiB MAX_RESPONSE_BODY_BYTES
        let (mut s2, _) = listener.accept().expect("accept 2");
        let _ = s2.read(&mut req_buf);
        let mut bomb_gz = GzEncoder::new(Vec::new(), Compression::fast());
        bomb_gz
            .write_all(&vec![b'A'; crate::net::MAX_RESPONSE_BODY_BYTES + 128_000])
            .unwrap();
        let bomb = bomb_gz.finish().unwrap();
        assert!(bomb.len() < 32_768);
        let _ = write!(
            s2,
            "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
            bomb.len()
        );
        let _ = s2.write_all(&bomb);
    });

    let perms = vec![format!("http://127.0.0.1:{port}/*")];
    let ok = fetch_checked_in(
        &NetRequest {
            url: format!("http://127.0.0.1:{port}/gz"),
            method: "GET".to_owned(),
            headers: BTreeMap::new(),
            body: None,
            body_base64: None,
            timeout_ms: Some(5_000),
        },
        &perms,
        false,
        Some(&scratch),
        None,
    )
    .expect("gzipped response should decode");
    assert_eq!(ok.body, r#"{"status":"compressed-ok"}"#);

    let bomb_res = fetch_checked_in(
        &NetRequest {
            url: format!("http://127.0.0.1:{port}/bomb"),
            method: "GET".to_owned(),
            headers: BTreeMap::new(),
            body: None,
            body_base64: None,
            timeout_ms: Some(5_000),
        },
        &perms,
        false,
        Some(&scratch),
        None,
    );
    assert!(
        bomb_res.is_err(),
        "expected > 4 MiB decompressed gzip bomb to be rejected"
    );
    srv.join().expect("server thread");
}
