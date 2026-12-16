//! rustup's answers kept in one file for the processes after this one: an MCP
//! server lists its tools with the languages whose server resolves, which on a
//! rustup proxy asks `rustup which` (a process, about 10 ms) before the server
//! can answer `initialize`.
//!
//! An answer is served only while every path rustup read to give it is as it
//! was ([`super::input_paths`], read before rustup ran), and the binary it
//! named is unchanged. Writing an answer drops the answers whose paths
//! changed, so the file holds only answers that still hold: it grows with the
//! workspaces asked between two changes of rustup's settings or toolchains,
//! which empty it.
use super::Question;
use octocode_engine::stamp::{Link, SourceStamp, cache_stamp};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One path as an answer saw it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Seen {
    path: PathBuf,
    /// Stat'ed as the link itself (the proxy), not what it points to.
    itself: bool,
    /// `None`: nothing had the name.
    stamp: Option<SourceStamp>,
}

impl Seen {
    /// `path` as it is now; `None` when it exists but its stamp cannot prove
    /// it unchanged later (no change time), or it is no UTF-8 path.
    pub(super) fn of(path: PathBuf, link: Link) -> Option<Self> {
        path.to_str()?;
        let meta = match link {
            Link::Follow => std::fs::metadata(&path),
            Link::Itself => std::fs::symlink_metadata(&path),
        };
        let stamp = match meta {
            Ok(meta) => Some(cache_stamp(&meta)?),
            Err(_) => None,
        };
        Some(Self {
            path,
            itself: link == Link::Itself,
            stamp,
        })
    }

    fn holds(&self) -> bool {
        let link = if self.itself {
            Link::Itself
        } else {
            Link::Follow
        };
        Self::of(self.path.clone(), link).is_some_and(|now| now == *self)
    }
}

/// `paths` as they are now; `None` when one cannot be proven later.
pub(super) fn stamps(paths: &[(PathBuf, Link)]) -> Option<Vec<Seen>> {
    paths
        .iter()
        .map(|(path, link)| Seen::of(path.clone(), *link))
        .collect()
}

/// The file's contents.
#[derive(Default, Deserialize, Serialize)]
struct Answers {
    answers: Vec<Kept>,
}

/// One kept answer: its question, what rustup read, and the binary it named.
#[derive(Clone, Deserialize, Serialize)]
struct Kept {
    proxy: PathBuf,
    workspace: PathBuf,
    home: Option<PathBuf>,
    toolchain: Option<String>,
    inputs: Vec<Seen>,
    binary: Option<Seen>,
}

impl Kept {
    /// A toolchain name that is not UTF-8 is never kept ([`record`]), so it
    /// matches no kept answer.
    fn answers(&self, question: &Question) -> bool {
        let toolchain = match &question.toolchain {
            None => None,
            Some(toolchain) => match toolchain.to_str() {
                Some(toolchain) => Some(toolchain),
                None => return false,
            },
        };
        self.proxy == question.proxy
            && self.workspace == question.workspace
            && self.home == question.home
            && self.toolchain.as_deref() == toolchain
    }

    /// Every path is as rustup saw it.
    fn holds(&self) -> bool {
        self.inputs.iter().chain(&self.binary).all(Seen::holds)
    }
}

fn read(store: &Path) -> Answers {
    // A store past the LSP layer's one read bound reads as empty: rustup is
    // asked again, and the next answer rewrites the store from scratch.
    octocode_io::read::read_file_limited(store, crate::MAX_LSP_SOURCE_BYTES)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// A kept answer: the binary rustup named, `None` when the toolchain lacks
/// the component.
pub(super) struct Recalled(pub(super) Option<PathBuf>);

/// The answer `store` keeps for `question` when the paths rustup read are
/// still `now` (read by the caller after its proof) and the binary it named is
/// unchanged.
pub(super) fn recall(store: &Path, question: &Question, now: &[Seen]) -> Option<Recalled> {
    let kept = read(store)
        .answers
        .into_iter()
        .find(|kept| kept.answers(question))?;
    if kept.inputs != now || !kept.binary.iter().all(Seen::holds) {
        return None;
    }
    Some(Recalled(kept.binary.map(|binary| binary.path)))
}

/// Keep rustup's answer to `question` in `store`: `binary` as rustup named it,
/// with the paths it read as `inputs` saw them. Best effort: an answer that
/// cannot be written is asked again by the next process.
pub(super) fn record(store: &Path, question: &Question, inputs: Vec<Seen>, binary: Option<Seen>) {
    let toolchain = match &question.toolchain {
        Some(toolchain) => match toolchain.to_str() {
            Some(toolchain) => Some(toolchain.to_owned()),
            None => return,
        },
        None => None,
    };
    if [
        Some(&question.proxy),
        Some(&question.workspace),
        question.home.as_ref(),
    ]
    .into_iter()
    .flatten()
    .any(|path| path.to_str().is_none())
    {
        return;
    }
    let mut file = read(store);
    file.answers
        .retain(|kept| !kept.answers(question) && kept.holds());
    file.answers.push(Kept {
        proxy: question.proxy.clone(),
        workspace: question.workspace.clone(),
        home: question.home.clone(),
        toolchain,
        inputs,
        binary,
    });
    let Ok(bytes) = serde_json::to_vec(&file) else {
        return;
    };
    if let Some(dir) = store.parent()
        && octocode_io::atomic::create_private_dir_all(dir).is_err()
    {
        return;
    }
    let _ = octocode_io::atomic::write_atomic(store, &bytes, false);
}
