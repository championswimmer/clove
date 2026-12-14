//! The code host behind the base's remote, where PRs live. GitHub is the
//! only one so far.

mod github;

use crate::prune::Pr;
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::Path;

pub trait Forge {
    /// "GitHub", for messages.
    fn name(&self) -> &'static str;
    /// PRs for (id, branch) pairs, by id: the newest same-repo PR whose head
    /// is the branch, or PR N itself for a `pr/N` branch, with its attention.
    fn lookup_prs(&self, asks: &[(String, String)]) -> Result<BTreeMap<String, Pr>>;
    /// Closes PR `number`, with `comment` posted on it if given.
    fn close_pr(&self, number: u32, comment: Option<&str>) -> Result<()>;
    /// The ref on the remote that holds PR `number`'s head.
    fn pr_ref(&self, number: u32) -> String;
}

/// The forge of the base's remote, or why there is none.
pub fn detect(root: &Path, base: &str) -> Result<Box<dyn Forge>, String> {
    Ok(Box::new(github::GitHub::detect(root, base)?))
}

/// [`Forge::pr_ref`] on the base's remote. A remote no forge claims (a plain
/// git server, a test's local repo) gets GitHub's layout.
pub fn pr_ref(root: &Path, base: &str, number: u32) -> String {
    detect(root, base).map_or_else(|_| github::pr_ref(number), |f| f.pr_ref(number))
}
