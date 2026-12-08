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
            let text = match self.ask(|reply| Call::Text {
                full: full_ask,
                reply,
            }) {
                Some(Some((open_text, _))) => open_text,
                _ => read_disk(&resolved.full, &resolved.shown)?,
            };
            Ok(slice_lines(&text, line, limit))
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
