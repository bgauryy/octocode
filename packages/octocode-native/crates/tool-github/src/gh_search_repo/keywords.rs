//! A repository search's keywords ([`crate::gh_shared::keywords`]): the one
//! classic form GitHub answers, or the refusal with the searches that ask it.
use crate::gh_shared::keywords::{Dash, parse as read};
pub(super) use crate::gh_shared::keywords::{Keywords, Refusal, words};
use octocode_runtime_base::id::ToolId;

/// `keywords` as one repository search.
pub(super) fn parse(keywords: &[String]) -> Result<Keywords, Refusal> {
    let read = read(keywords, Dash::Excludes)?;
    match read.classic() {
        Some(_) => Ok(read),
        None => Err(read.split(ToolId::GhSearchRepo)),
    }
}
