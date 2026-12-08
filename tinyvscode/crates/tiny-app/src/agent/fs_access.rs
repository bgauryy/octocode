//! `ACP` v1 `fs/read_text_file` and `fs/write_text_file` backed by open tabs + confined disk.

use std::path::Path;

use anyhow::{Context as _, Result, anyhow, bail};
use tiny_agent::acp::FsAccess;

use super::bridge::{Bridge, no_answer};
use super::{Call, UNNAMED_CLIENT};

pub(super) fn read_disk(full: &Path, shown: &str) -> Result<String> {
    let size = std::fs::metadata(full)
        .with_context(|| format!("could not read {shown}"))?
        .len();
    if size > crate::editor::files::MAX_VIEWER_BYTES {
        bail!(
            "{shown} is {size} bytes; files larger than {} MiB cannot be read here",
            crate::editor::files::MAX_VIEWER_BYTES >> 20
        );
    }
    let bytes = std::fs::read(full).with_context(|| format!("could not read {shown}"))?;
    String::from_utf8(bytes).map_err(|_| anyhow!("{shown} is not UTF-8 text"))
}

/// Streams a closed disk file into a [`tiny_agent::window::ReadResult`] using a fixed `64 KiB`
/// buffer so reading one line from a `64 MiB` file never allocates the whole file on heap.
pub(super) fn read_disk_paged(
    full: &Path,
    shown: &str,
    line: Option<usize>,
    limit: Option<usize>,
    unsaved: Option<bool>,
) -> Result<tiny_agent::window::ReadResult> {
    let size = std::fs::metadata(full)
        .with_context(|| format!("could not read {shown}"))?
        .len();
    if size > crate::editor::files::MAX_VIEWER_BYTES {
        bail!(
            "{shown} is {size} bytes; files larger than {} MiB cannot be read here",
            crate::editor::files::MAX_VIEWER_BYTES >> 20
        );
    }
    let file = std::fs::File::open(full).with_context(|| format!("could not read {shown}"))?;
    tiny_agent::window::ReadResult::from_reader(file, shown, line, limit, unsaved)
}

impl FsAccess for Bridge {
    fn read_text_file(
        &mut self,
        relative_path: &str,
        line: Option<usize>,
        limit: Option<usize>,
    ) -> Result<String> {
        let res = (|| {
            let resolved = self.resolve(relative_path)?;
            let full_ask = resolved.full.clone();
            match self.ask(|reply| Call::Text {
                full: full_ask,
                reply,
            }) {
                Some(Some((open_text, _))) => Ok(slice_lines(&open_text, line, limit)),
                _ if line.is_some() || limit.is_some() => {
                    read_disk_sliced(&resolved.full, &resolved.shown, line, limit)
                }
                _ => read_disk(&resolved.full, &resolved.shown),
            }
        })();
        self.record_step(
            UNNAMED_CLIENT,
            "fs/read",
            Some(relative_path),
            line,
            false,
            &res,
        );
        res
    }

    fn write_text_file(&mut self, relative_path: &str, content: &str) -> Result<()> {
        let res = (|| {
            let resolved = self.resolve(relative_path)?;
            let asked = self.ask(|reply| Call::Write {
                full: resolved.full.clone(),
                shown: resolved.shown.clone(),
                content: content.to_owned(),
                expected_revision: None,
                reply,
            });
            match asked {
                Some(Some(done)) => done.map(|_| ()),
                Some(None) => self
                    .write_disk_serialized(UNNAMED_CLIENT, &resolved, content, None)
                    .map(|_| ()),
                None => Err(no_answer("nothing was written")),
            }
        })();
        self.record_step(
            UNNAMED_CLIENT,
            "fs/write",
            Some(relative_path),
            None,
            res.is_ok(),
            &res,
        );
        res
    }
}

fn slice_lines(text: &str, line: Option<usize>, limit: Option<usize>) -> String {
    if line.is_none() && limit.is_none() {
        return text.to_owned();
    }
    let start = line.unwrap_or(1).saturating_sub(1);
    let max = limit.unwrap_or(usize::MAX);
    text.split_inclusive('\n')
        .skip(start)
        .take(max)
        .collect::<String>()
}

/// Streams only the requested `[line..line+limit)` range from a closed disk file without
/// buffering the entire file in memory.
fn read_disk_sliced(
    full: &Path,
    shown: &str,
    line: Option<usize>,
    limit: Option<usize>,
) -> Result<String> {
    use std::io::{BufRead as _, BufReader};

    let size = std::fs::metadata(full)
        .with_context(|| format!("could not read {shown}"))?
        .len();
    if size > crate::editor::files::MAX_VIEWER_BYTES {
        bail!(
            "{shown} is {size} bytes; files larger than {} MiB cannot be read here",
            crate::editor::files::MAX_VIEWER_BYTES >> 20
        );
    }
    let start = line.unwrap_or(1).saturating_sub(1);
    let max = limit.unwrap_or(usize::MAX);
    if max == 0 {
        return Ok(String::new());
    }
    let file = std::fs::File::open(full).with_context(|| format!("could not read {shown}"))?;
    let mut reader = BufReader::new(file);
    let mut raw = Vec::new();
    let mut out = String::new();
    let mut idx = 0usize;
    let mut taken = 0usize;
    while taken < max {
        raw.clear();
        let n = reader
            .read_until(b'\n', &mut raw)
            .with_context(|| format!("could not read {shown}"))?;
        if n == 0 {
            break;
        }
        let s = std::str::from_utf8(&raw).map_err(|_| anyhow!("{shown} is not UTF-8 text"))?;
        if idx >= start {
            out.push_str(s);
            taken += 1;
        }
        idx += 1;
    }
    Ok(out)
}
