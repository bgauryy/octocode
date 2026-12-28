//! The ignore and dot-entry rule a search applies itself, entry by entry,
//! instead of inside the `ignore` walker. Shared by localSearch, structureSearch and
//! structural search.

use super::{DirRules, GlobalIgnore, IgnoreRules, ListedRules, Probe, UnreadableRule};
use crate::types::IgnorePolicy;
use std::ffi::OsStr;
use std::path::Path;

/// Whether an entry name is a dot name: the one hidden-name rule every local
/// tool shares (`Skipped::Hidden` is decided by it).
pub fn is_hidden_name(name: &OsStr) -> bool {
    name.as_encoded_bytes().first() == Some(&b'.')
}

/// Why the walk leaves an entry out on its own (see [`EntryRule`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skipped {
    Ignored,
    Hidden,
}

/// The ignore rules and the dot-entry rule, applied by the search instead
/// of inside the `ignore` walker (which walks everything its overrides and
/// types admit), so every entry either rule leaves out is reported to the
/// path filter instead of vanishing inside the walker.
///
/// An include glob or a `language` type only narrows (`Selection`): it
/// never admits an entry these rules leave out, so a dot file needs
/// `includeHidden` and an ignored one `includeIgnored`, as on
/// structureSearch (unlike ripgrep's `-g` and `-t`). An ignore rule decides
/// first ([`IgnoreRules`], the walker's rules for one path); else an
/// ignore-file `!` re-include admits the entry; else a dot entry below the
/// root (on Windows also one with the hidden attribute) is hidden.
pub struct EntryRule {
    /// Dot entries are left out (no `includeHidden`).
    hidden: bool,
    /// The ignore rules; `None` with `includeIgnored`. Loaded when an entry
    /// is first judged, so a walk replayed from a snapshot that judges none
    /// reads no rule file.
    ignored: Option<LazyRules>,
}

/// The ignore rules of a walk of `root`, loaded on first use.
struct LazyRules {
    root: std::path::PathBuf,
    global: GlobalIgnore,
    rules: std::sync::OnceLock<IgnoreRules>,
}

impl LazyRules {
    fn get(&self) -> &IgnoreRules {
        self.rules
            .get_or_init(|| IgnoreRules::with_global(&self.root, self.global.clone()))
    }
}

impl EntryRule {
    /// The rule of a walk of `root` under `policy` and `global`; `None`
    /// when the policy lifts both the ignore and the dot rule.
    pub fn of(root: &Path, policy: IgnorePolicy, global: GlobalIgnore) -> Option<Self> {
        let rule = Self {
            hidden: !policy.include_hidden,
            ignored: (!policy.include_ignored).then(|| LazyRules {
                root: root.to_path_buf(),
                global,
                rules: std::sync::OnceLock::new(),
            }),
        };
        (rule.hidden || rule.ignored.is_some()).then_some(rule)
    }

    /// The ignore files the walk met that exist but could not be read: they
    /// applied no rules, so the entries they would leave out were searched.
    /// Rules never loaded met no file.
    pub(crate) fn unreadable_ignore_files(&self) -> Vec<UnreadableRule> {
        self.ignored
            .as_ref()
            .and_then(|lazy| lazy.rules.get())
            .map(IgnoreRules::unreadable_rule_files)
            .unwrap_or_default()
    }

    /// The rules of the directory `dir` a walk enters, from what its
    /// listing shows of its rule files; `None` with `includeIgnored`.
    pub(crate) fn enter(&self, dir: &Path, listed: Option<ListedRules>) -> Option<DirRules> {
        self.ignored
            .as_ref()
            .map(|lazy| lazy.get().enter(dir, listed))
    }

    /// Whether the rules leave `entry` out, and which. With `rules` (its
    /// directory's, [`Self::enter`]) the decision has no cache lookup; both
    /// decide the same, and neither has an effect.
    pub fn skips(
        &self,
        rules: Option<&DirRules>,
        entry: Probe<'_>,
        is_dir: bool,
    ) -> Option<Skipped> {
        if entry.depth == 0 {
            return None;
        }
        let path = entry.path;
        let decided = self
            .ignored
            .as_ref()
            .map_or(ignore::Match::None, |ignored| match rules {
                Some(rules) => ignored.get().decide_in(rules, path, is_dir),
                None => ignored.get().decide_entry(path, is_dir),
            });
        if decided.is_ignore() {
            return Some(Skipped::Ignored);
        }
        (self.hidden && !decided.is_whitelist() && is_hidden_entry(path)).then_some(Skipped::Hidden)
    }
}

fn is_hidden_entry(path: &Path) -> bool {
    if path.file_name().is_some_and(is_hidden_name) {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        if std::fs::symlink_metadata(path)
            .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
        {
            return true;
        }
    }
    false
}
