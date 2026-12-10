//! The `ocr` tool on the host: whether this machine offers it, the short-lived worker process that
//! decodes one image with the OS recognizer, and the `Bridge` side that runs that worker.
//!
//! Images are attacker-chosen files and the OS image decoders have shipped memory-corruption bugs,
//! so the decoding never happens in the editor or headless host: each call starts
//! `tinyeditor --ocr-worker <file>`, reads one JSON document from its stdout, and kills its process
//! group when the call is cancelled.

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{self, RecvTimeoutError};

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use tiny_agent::proc_group;
use tiny_agent::window::{CallContext, OcrLines, OcrQuery};

use super::{ACCEPT_RETRY, Bridge, MAX_VIEWER_BYTES};
mod snapshot;

/// The flag that turns the `tinyeditor` binary into one OCR worker run.
pub const WORKER_FLAG: &str = "--ocr-worker";

/// The recognizer id this machine offers, probed once per process; `None` hides `ocr`.
pub fn engine() -> Option<&'static str> {
    static ENGINE: OnceLock<Option<&'static str>> = OnceLock::new();
    *ENGINE.get_or_init(|| {
        // A fresh thread keeps the probe out of the caller's COM apartment on Windows.
        std::thread::spawn(tiny_ocr::engine).join().ok().flatten()
    })
}

/// `tinyeditor --ocr-worker <file> [--language <tag>]...`: recognizes one image and prints one
/// JSON document (`{engine, languages, lines}` or `{error}`) on stdout.
pub fn worker(mut args: impl Iterator<Item = std::ffi::OsString>) -> Result<()> {
    let path = args.next().context("--ocr-worker needs an image path")?;
    let mut languages = Vec::new();
    while let Some(flag) = args.next() {
        match (
            flag.to_str(),
            args.next().and_then(|v| v.into_string().ok()),
        ) {
            (Some("--language"), Some(tag)) => languages.push(tag),
            _ => bail!("--ocr-worker accepts only --language <tag> after the path"),
        }
    }
    let reply = match recognize_file(Path::new(&path), &languages) {
        Ok(found) => serde_json::to_value(found)?,
        Err(err) => json!({ "error": format!("{err:#}") }),
    };
    let failed = reply.get("error").is_some();
    let mut out = std::io::stdout().lock();
    writeln!(out, "{reply}")?;
    out.flush()?;
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

fn recognize_file(path: &Path, languages: &[String]) -> Result<tiny_ocr::Recognized> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .context("could not open the image")?
        .take(MAX_VIEWER_BYTES + 1)
        .read_to_end(&mut bytes)
        .context("could not read the image")?;
    anyhow::ensure!(
        bytes.len() as u64 <= MAX_VIEWER_BYTES,
        "images larger than {} MiB cannot be recognized here",
        MAX_VIEWER_BYTES >> 20
    );
    tiny_ocr::recognize(&bytes, languages)
}

/// Runs the worker on the confined workspace image `query.path` and records the step.
pub(super) fn run(bridge: &Bridge, call: &CallContext, query: &OcrQuery) -> Result<OcrLines> {
    let res = snapshot::recognize(bridge, call, query);
    bridge.tracked(call, "ocr", Some(&query.path), None, false, res)
}

fn recognize_in_worker(path: &Path, call: &CallContext, query: &OcrQuery) -> Result<OcrLines> {
    anyhow::ensure!(engine().is_some(), "ocr is not available on this machine");
    // The worker enforces the size limit as it reads, so it is checked in one place.
    let mut cmd = Command::new(std::env::current_exe().context("locating tinyeditor")?);
    cmd.arg(WORKER_FLAG).arg(path);
    for tag in &query.languages {
        cmd.arg("--language").arg(tag);
    }
    run_worker(cmd, call)
        .and_then(|reply| parse_reply(&reply))
        .with_context(|| format!("ocr of {}", query.path))
}

fn run_worker(mut cmd: Command, call: &CallContext) -> Result<Value> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    proc_group::own_group(&mut cmd);
    let mut child = cmd.spawn().context("could not start the OCR worker")?;
    let mut stdout = child.stdout.take().context("OCR worker stdout")?;
    let (send, done) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = send.send(stdout.read_to_string(&mut text).map(|_| text));
    });
    let text = loop {
        if call.is_cancelled() {
            proc_group::kill_group(child.id());
            let _ = child.wait();
            bail!("cancelled");
        }
        match done.recv_timeout(ACCEPT_RETRY) {
            Ok(read) => break read.context("reading the OCR worker")?,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("the OCR worker output was lost"),
        }
    };
    let status = child.wait().context("waiting for the OCR worker")?;
    match serde_json::from_str::<Value>(text.trim()) {
        Ok(reply) => Ok(reply),
        Err(_) => bail!("the OCR worker stopped ({status}) without an answer"),
    }
}

fn parse_reply(reply: &Value) -> Result<OcrLines> {
    if let Some(error) = reply["error"].as_str() {
        bail!("{error}");
    }
    let strings = |key: &str| -> Vec<String> {
        reply[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect()
    };
    Ok(OcrLines {
        snapshot: None,
        engine: reply["engine"]
            .as_str()
            .context("OCR worker answer has no engine")?
            .to_owned(),
        languages: strings("languages"),
        lines: reply["lines"]
            .as_array()
            .context("OCR worker answer has no lines")?
            .clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_errors_and_answers_parse_into_tool_results() {
        let err = parse_reply(&json!({"error": "not a supported image"})).unwrap_err();
        assert_eq!(err.to_string(), "not a supported image");
        let lines = parse_reply(&json!({
            "engine": "apple-vision", "languages": ["en-US"],
            "lines": [{"text": "a", "confidence": 1.0, "box": [0, 0, 1, 1]}]
        }))
        .unwrap();
        assert_eq!(lines.engine, "apple-vision");
        assert_eq!(lines.languages, ["en-US"]);
        assert_eq!(lines.lines.len(), 1);
        assert!(parse_reply(&json!({"lines": []})).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_cancelled_call_kills_the_worker_and_reports_it() {
        let cancel = tiny_agent::window::CancelToken::new();
        let call = CallContext {
            tool: "ocr",
            client: None,
            cancel: cancel.clone(),
        };
        let mut cmd = Command::new("sleep");
        cmd.arg("600");
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(ACCEPT_RETRY);
            cancel.cancel();
        });
        let started = std::time::Instant::now();
        let err = run_worker(cmd, &call).unwrap_err();
        canceller.join().unwrap();
        assert_eq!(err.to_string(), "cancelled");
        assert!(
            started.elapsed() < std::time::Duration::from_mins(1),
            "the sleep was killed"
        );
    }

    #[test]
    fn the_probe_matches_the_platform() {
        assert_eq!(engine().is_some(), tiny_ocr::engine().is_some());
    }
}
