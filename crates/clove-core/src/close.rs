//! `close`: give up on a clone's pull request. Closes the PR on GitHub, moves
//! the clone to the trash, and deletes its branch here and on the remote,
//! the remote one only while it still points at the clone's commit.

use crate::git;
use crate::ops::{Removal, RemoveOptions};
use crate::prune::{Pr, PrState};
use crate::repo::Clove;
use anyhow::{Context, Result};
use serde::Serialize;

#[derive(Debug, Clone, Default)]
pub struct CloseOptions {
    /// Close even with uncommitted changes: they go to the trash with the clone.
    pub force: bool,
    /// Leave the remote branch alone.
    pub keep_remote: bool,
    /// Posted on the PR as it closes.
    pub comment: Option<String>,
}

/// What happens to the PR.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum PrStep {
    Close { number: u32, url: String },
    AlreadyMerged { number: u32 },
    AlreadyClosed { number: u32 },
    NoPr,
}

/// What happens to the branch on the remote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum RemoteStep {
    /// It points at the clone's commit: deleted, with a lease on that commit.
    Delete {
        remote: String,
        branch: String,
        tip: String,
    },
    /// Someone pushed since: it stays.
    KeepMoved {
        remote: String,
        branch: String,
        tip: String,
    },
    /// `--keep-remote`.
    Keep { remote: String, branch: String },
    /// Not on the remote, or the clone is on no branch.
    Absent,
}

/// What `close` will do, worked out before anything changes.
#[derive(Debug, Clone, Serialize)]
pub struct ClosePlan {
    pub clone: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub pr: PrStep,
    pub remote: RemoteStep,
    /// One line per action, in the order they run.
    pub steps: Vec<String>,
}

/// What `close` did.
#[derive(Debug, Clone, Serialize)]
pub struct Closed {
    pub clone: String,
    pub pr: PrStep,
    pub remote: RemoteStep,
    /// Moved to the trash (false: deleted, or waiting until nothing uses it).
    pub trashed: bool,
    /// Something still uses the clone: it goes, with its branch, once nothing does.
    pub when_free: Vec<String>,
    pub remote_deleted: bool,
    /// One line per thing done or left alone.
    pub done: Vec<String>,
}

/// The decision, from what GitHub, the remote and the clone say. Refuses a
/// clone with uncommitted changes, or one git couldn't inspect, unless `force`.
pub fn decide(
    clone: &str,
    pr: Option<&Pr>,
    head: Option<&str>,
    remote: Option<(&str, &str, Option<&str>)>,
    dirty: Option<bool>,
    o: &CloseOptions,
) -> Result<(PrStep, RemoteStep), String> {
    if !o.force {
        match dirty {
            Some(false) => {}
            Some(true) => {
                return Err(format!(
                    "`{clone}` has uncommitted changes; commit them, or `clove close --force {clone}`: they go to the trash with the clone"
                ));
            }
            None => {
                return Err(format!(
                    "couldn't check `{clone}` for uncommitted changes; `clove close --force {clone}` closes it anyway"
                ));
            }
        }
    }
    let pr = match pr {
        None => PrStep::NoPr,
        Some(p) => match p.state {
            PrState::Open => PrStep::Close {
                number: p.number,
                url: p.url.clone(),
            },
            PrState::Merged => PrStep::AlreadyMerged { number: p.number },
            PrState::Closed => PrStep::AlreadyClosed { number: p.number },
        },
    };
    let remote = match remote {
        None | Some((_, _, None)) => RemoteStep::Absent,
        Some((r, b, Some(_))) if o.keep_remote => RemoteStep::Keep {
            remote: r.into(),
            branch: b.into(),
        },
        Some((r, b, Some(tip))) if head.is_some_and(|h| !h.is_empty() && tip.starts_with(h)) => {
            RemoteStep::Delete {
                remote: r.into(),
                branch: b.into(),
                tip: tip.into(),
            }
        }
        Some((r, b, Some(tip))) => RemoteStep::KeepMoved {
            remote: r.into(),
            branch: b.into(),
            tip: tip.into(),
        },
    };
    Ok((pr, remote))
}

fn short(oid: &str) -> &str {
    &oid[..oid.len().min(10)]
}

fn plan_steps(
    clone: &str,
    branch: Option<&str>,
    pr: &PrStep,
    remote: &RemoteStep,
    trash: bool,
) -> Vec<String> {
    let mut v = vec![match pr {
        PrStep::Close { number, .. } => format!("close PR #{number}"),
        PrStep::AlreadyMerged { number } => format!("PR #{number} is merged already: leave it"),
        PrStep::AlreadyClosed { number } => format!("PR #{number} is closed already: leave it"),
        PrStep::NoPr => "no PR for this branch".into(),
    }];
    v.push(if trash {
        format!("move clone {clone} to the trash (`clove restore` brings it back)")
    } else {
        format!("delete clone {clone} (the trash is off)")
    });
    if let Some(b) = branch {
        v.push(format!("delete branch {b}"));
    }
    v.push(match remote {
        RemoteStep::Delete { remote, branch, .. } => format!("delete {remote}/{branch}"),
        RemoteStep::KeepMoved { remote, branch, tip } => {
            format!(
                "keep {remote}/{branch}: it moved to {} since the clone's commit",
                short(tip)
            )
        }
        RemoteStep::Keep { remote, branch } => format!("keep {remote}/{branch} (--keep-remote)"),
        RemoteStep::Absent => "no remote branch to delete".into(),
    });
    v
}

impl Clove {
    /// Asks GitHub and the remote, checks the clone, changes nothing.
    pub fn close_plan(&self, name: &str, o: &CloseOptions) -> Result<ClosePlan> {
        let info = self.info_live(name)?;
        let branch = info.branch.clone();
        // `info.head` is abbreviated; the remote's tip is a full id.
        let head = git::out(&info.path, &["rev-parse", "HEAD"])
            .or_else(|_| {
                git::out(
                    &self.root,
                    &[
                        "rev-parse",
                        &format!("refs/heads/{}", branch.as_deref().unwrap_or("-")),
                    ],
                )
            })
            .ok()
            .map(|h| h.trim().to_string())
            .filter(|h| !h.is_empty())
            .or(info.head.clone());
        let dirty = if o.force {
            Some(false)
        } else {
            match self.require_clean_clone(name) {
                Ok(()) => Some(false),
                Err(e) if format!("{e:#}").contains("has uncommitted changes") => Some(true),
                Err(_) => None,
            }
        };
        let pr = match &branch {
            Some(b) => self.live_pr(b)?,
            None => None,
        };
        let upstream = branch.as_deref().map(|b| self.upstream_of(b));
        let tip = match &upstream {
            Some((r, b)) => remote_tip(&self.root, r, b)?,
            None => None,
        };
        let remote = upstream
            .as_ref()
            .map(|(r, b)| (r.as_str(), b.as_str(), tip.as_deref()));
        let (pr, remote) =
            decide(name, pr.as_ref(), head.as_deref(), remote, dirty, o).map_err(anyhow::Error::msg)?;
        let trash = self.trash_enabled();
        Ok(ClosePlan {
            steps: plan_steps(name, branch.as_deref(), &pr, &remote, trash),
            clone: name.to_string(),
            branch,
            head,
            pr,
            remote,
        })
    }

    /// Carries out `plan`: the PR first, then the clone and its local branch,
    /// then the remote branch.
    pub fn close(
        &self,
        plan: &ClosePlan,
        o: &CloseOptions,
        r: &dyn crate::events::Reporter,
    ) -> Result<Closed> {
        let mut done = vec![];
        if let PrStep::Close { number, .. } = &plan.pr {
            let comment = o.comment.as_deref().filter(|c| !c.trim().is_empty());
            self.forge()?.close_pr(*number, comment)?;
            done.push(format!("closed PR #{number}"));
        }
        let pr_number = match &plan.pr {
            PrStep::Close { number, .. }
            | PrStep::AlreadyMerged { number }
            | PrStep::AlreadyClosed { number } => Some(*number),
            PrStep::NoPr => None,
        };
        let opts = RemoveOptions {
            force: o.force,
            delete_branch: true,
            // GitHub keeps a PR's commits (refs/pull/N/head) and the trash
            // keeps the clone's, so `-D` loses nothing then. Otherwise `-d`
            // keeps a branch whose commits are nowhere else.
            branch_merged: pr_number.is_some() || self.trash_enabled(),
            reason: Some(match pr_number {
                Some(n) => format!("clove close: PR #{n}"),
                None => "clove close".into(),
            }),
            ..Default::default()
        };
        let mut when_free = vec![];
        match self.remove_or_defer(&plan.clone, &opts, r)? {
            Removal::Removed => {}
            Removal::WhenFree(users) => when_free = users,
        }
        let trashed = when_free.is_empty()
            && self
                .last_removal(&plan.clone)
                .and_then(|e| e.trash)
                .is_some_and(|id| self.in_trash(&id));
        done.push(match (trashed, when_free.is_empty()) {
            (_, false) => format!(
                "{} is in use by {}: it goes, with its branch, once they exit",
                plan.clone,
                when_free.join(", ")
            ),
            (true, true) => format!(
                "moved {} to the trash: `clove restore {}` brings it back",
                plan.clone, plan.clone
            ),
            (false, true) => format!("deleted {}", plan.clone),
        });
        if let Some(b) = &plan.branch
            && when_free.is_empty()
        {
            if git::ref_exists(&self.root, &format!("refs/heads/{b}")) {
                done.push(format!("kept branch {b}: it has commits found nowhere else"));
            } else {
                done.push(format!("deleted branch {b}"));
            }
        }
        let mut remote_deleted = false;
        match &plan.remote {
            RemoteStep::Delete { remote, branch, tip } => {
                // The lease makes the push refuse if the branch moved since the plan.
                let lease = format!("--force-with-lease=refs/heads/{branch}:{tip}");
                match git::run_ok(
                    &self.root,
                    &[
                        "push",
                        "--quiet",
                        &lease,
                        remote,
                        &format!(":refs/heads/{branch}"),
                    ],
                ) {
                    Ok(()) => {
                        remote_deleted = true;
                        done.push(format!("deleted {remote}/{branch}"));
                    }
                    Err(e) => done.push(format!("kept {remote}/{branch}: {e:#}")),
                }
            }
            RemoteStep::KeepMoved { remote, branch, tip } => done.push(format!(
                "kept {remote}/{branch}: it moved to {} since the clone's commit",
                short(tip)
            )),
            RemoteStep::Keep { remote, branch } => done.push(format!("kept {remote}/{branch}")),
            RemoteStep::Absent => {}
        }
        Ok(Closed {
            clone: plan.clone.clone(),
            pr: plan.pr.clone(),
            remote: plan.remote.clone(),
            trashed,
            when_free,
            remote_deleted,
            done,
        })
    }

    /// The branch's PR as GitHub has it now, not the cached one.
    fn live_pr(&self, branch: &str) -> Result<Option<Pr>> {
        let forge = self.forge()?;
        let asks = [("clone".to_string(), branch.to_string())];
        let mut prs = forge
            .lookup_prs(&asks)
            .with_context(|| format!("asking {} for the branch's PR", forge.name()))?;
        Ok(prs.remove("clone"))
    }

    fn forge(&self) -> Result<Box<dyn crate::forge::Forge>> {
        crate::forge::detect(&self.root, &self.config.base).map_err(|_| {
            anyhow::anyhow!(
                "can't ask GitHub about the PR (no GitHub remote, or no `gh`); `clove rm` removes the clone"
            )
        })
    }

    /// The remote and branch name `branch` pushes to: its upstream, or the
    /// base's remote under the same name.
    fn upstream_of(&self, branch: &str) -> (String, String) {
        let up = git::out(
            &self.root,
            &[
                "rev-parse",
                "--abbrev-ref",
                "--symbolic-full-name",
                &format!("{branch}@{{upstream}}"),
            ],
        )
        .ok()
        .and_then(|u| git::split_remote_ref(&self.root, u.trim()));
        up.unwrap_or_else(|| {
            let remote = git::split_remote_ref(&self.root, &self.config.base)
                .map(|(r, _)| r)
                .unwrap_or_else(|| "origin".into());
            (remote, branch.to_string())
        })
    }
}

/// Where `branch` points right now (`git ls-remote`) where a push to
/// `remote` goes, its push URL, if it exists there.
fn remote_tip(root: &std::path::Path, remote: &str, branch: &str) -> Result<Option<String>> {
    if !git::has_remote(root, remote) {
        return Ok(None);
    }
    let url = git::out(root, &["remote", "get-url", "--push", remote])?;
    let out = git::out(
        root,
        &[
            "ls-remote",
            "--heads",
            url.trim(),
            &format!("refs/heads/{branch}"),
        ],
    )
    .with_context(|| format!("asking {remote} for {branch}"))?;
    Ok(out.split_whitespace().next().map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(state: PrState) -> Pr {
        Pr {
            number: 42,
            state,
            head_oid: "abc".into(),
            title: "t".into(),
            url: "https://github.com/o/r/pull/42".into(),
            attention: None,
        }
    }

    const ORIGIN: Option<(&str, &str, Option<&str>)> = Some(("origin", "feat/x", Some("abc")));

    fn run(
        pr: Option<&Pr>,
        remote: Option<(&str, &str, Option<&str>)>,
        dirty: Option<bool>,
        o: &CloseOptions,
    ) -> Result<(PrStep, RemoteStep), String> {
        decide("feat-x", pr, Some("abc"), remote, dirty, o)
    }

    #[test]
    fn an_open_pr_is_closed_and_the_remote_branch_deleted() {
        let (p, r) = run(Some(&pr(PrState::Open)), ORIGIN, Some(false), &Default::default()).unwrap();
        assert_eq!(
            p,
            PrStep::Close {
                number: 42,
                url: "https://github.com/o/r/pull/42".into()
            }
        );
        assert_eq!(
            r,
            RemoteStep::Delete {
                remote: "origin".into(),
                branch: "feat/x".into(),
                tip: "abc".into()
            }
        );
    }

    #[test]
    fn a_merged_or_closed_pr_is_left_alone() {
        let (p, _) = run(
            Some(&pr(PrState::Merged)),
            ORIGIN,
            Some(false),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(p, PrStep::AlreadyMerged { number: 42 });
        let (p, r) = run(
            Some(&pr(PrState::Closed)),
            ORIGIN,
            Some(false),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(p, PrStep::AlreadyClosed { number: 42 });
        assert!(matches!(r, RemoteStep::Delete { .. }), "{r:?}");
    }

    #[test]
    fn no_pr_still_removes_and_deletes_an_unmoved_remote_branch() {
        let (p, r) = run(None, ORIGIN, Some(false), &Default::default()).unwrap();
        assert_eq!(p, PrStep::NoPr);
        assert!(matches!(r, RemoteStep::Delete { .. }), "{r:?}");
        let (_, r) = run(
            None,
            Some(("origin", "feat/x", None)),
            Some(false),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(r, RemoteStep::Absent, "never pushed");
        let (_, r) = run(None, None, Some(false), &Default::default()).unwrap();
        assert_eq!(r, RemoteStep::Absent, "on no branch");
    }

    #[test]
    fn a_remote_branch_that_moved_stays() {
        let moved = Some(("origin", "feat/x", Some("def")));
        let (_, r) = run(Some(&pr(PrState::Open)), moved, Some(false), &Default::default()).unwrap();
        assert_eq!(
            r,
            RemoteStep::KeepMoved {
                remote: "origin".into(),
                branch: "feat/x".into(),
                tip: "def".into()
            }
        );
        let short = decide(
            "feat-x",
            None,
            Some("ab"),
            ORIGIN,
            Some(false),
            &Default::default(),
        )
        .unwrap();
        assert!(
            matches!(short.1, RemoteStep::Delete { .. }),
            "an abbreviated head still matches"
        );
        let (_, r) = decide("feat-x", None, None, ORIGIN, Some(false), &Default::default()).unwrap();
        assert!(
            matches!(r, RemoteStep::KeepMoved { .. }),
            "no local commit to compare: {r:?}"
        );
    }

    #[test]
    fn keep_remote_keeps_it() {
        let o = CloseOptions {
            keep_remote: true,
            ..Default::default()
        };
        let (_, r) = run(Some(&pr(PrState::Open)), ORIGIN, Some(false), &o).unwrap();
        assert_eq!(
            r,
            RemoteStep::Keep {
                remote: "origin".into(),
                branch: "feat/x".into()
            }
        );
    }

    #[test]
    fn a_dirty_clone_is_refused_unless_forced() {
        let open = pr(PrState::Open);
        let e = run(Some(&open), ORIGIN, Some(true), &Default::default()).unwrap_err();
        assert!(e.contains("uncommitted changes") && e.contains("--force"), "{e}");
        let e = run(Some(&open), ORIGIN, None, &Default::default()).unwrap_err();
        assert!(e.contains("couldn't check"), "{e}");
        let force = CloseOptions {
            force: true,
            ..Default::default()
        };
        assert!(run(Some(&open), ORIGIN, Some(true), &force).is_ok());
    }

    #[test]
    fn the_plan_reads_in_order() {
        let steps = plan_steps(
            "feat-x",
            Some("feat/x"),
            &PrStep::Close {
                number: 42,
                url: String::new(),
            },
            &RemoteStep::KeepMoved {
                remote: "origin".into(),
                branch: "feat/x".into(),
                tip: "0123456789abcdef".into(),
            },
            true,
        );
        assert_eq!(
            steps,
            [
                "close PR #42",
                "move clone feat-x to the trash (`clove restore` brings it back)",
                "delete branch feat/x",
                "keep origin/feat/x: it moved to 0123456789 since the clone's commit",
            ]
        );
    }
}
