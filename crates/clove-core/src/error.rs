//! Refusals a caller acts on (offer `--force`, name who holds a clone) rather
//! than only shows. Each one travels inside `anyhow::Error`, under any context
//! added on the way up; [`Refusal::of`] finds it.

use crate::backend::VolumeUser;
use crate::procs::Holder;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A volume can't be unmounted while these processes use it. Empty when
    /// lsof named nobody. `holders`: the same, described for a person.
    Busy {
        users: Vec<VolumeUser>,
        holders: Vec<Holder>,
    },
    /// Renaming `clone` would move its folder from under these processes.
    InUse { clone: String, users: Vec<String> },
    /// A golden image build stopped on request; the current image is untouched.
    Cancelled { why: String },
    /// `clove update` without autostash found uncommitted changes in `clone`.
    Dirty { clone: String },
}

impl Refusal {
    /// A busy volume mounted at `mount`, its users described.
    pub(crate) fn busy(mount: &Path, users: Vec<VolumeUser>) -> Refusal {
        let holders = crate::procs::holders(mount, &users);
        Refusal::Busy { users, holders }
    }

    pub fn of(e: &anyhow::Error) -> Option<&Refusal> {
        e.downcast_ref::<Refusal>()
            .or_else(|| e.chain().find_map(|c| c.downcast_ref::<Refusal>()))
    }

    /// A stable name for frontends to match on: `busy`, `in_use`, `dirty`.
    pub fn kind(&self) -> &'static str {
        match self {
            Refusal::Busy { .. } => "busy",
            Refusal::InUse { .. } => "in_use",
            Refusal::Cancelled { .. } => "cancelled",
            Refusal::Dirty { .. } => "dirty",
        }
    }

    /// Who holds it, as people read it: `zsh (pid 12)` for a busy volume.
    pub fn users(&self) -> Vec<String> {
        match self {
            Refusal::Busy { users, .. } => users
                .iter()
                .map(|u| format!("{} (pid {})", u.command, u.pid))
                .collect(),
            Refusal::InUse { users, .. } => users.clone(),
            Refusal::Cancelled { .. } | Refusal::Dirty { .. } => vec![],
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Busy { .. } => write!(f, "{}; close it or pass --force", self.reason()),
            Refusal::InUse { clone, users } => write!(
                f,
                "`{clone}` is in use by {}: renaming moves its folder, so they would lose their \
                 working directory; close them, or pass --force",
                users.join(", ")
            ),
            Refusal::Cancelled { why } => f.write_str(why),
            Refusal::Dirty { clone } => write!(
                f,
                "`{clone}` has uncommitted changes; commit them, or `clove update --autostash {clone}` to set them aside and reapply them after"
            ),
        }
    }
}

impl Refusal {
    /// Why, without what to do about it: "a Ghostty terminal is open in it
    /// (zsh, pid 12, in packages/api)". Each surface adds its own way out.
    pub fn reason(&self) -> String {
        match self {
            Refusal::Busy { users, holders } if holders.is_empty() && !users.is_empty() => {
                format!("in use by {}", self.users().join(", "))
            }
            Refusal::Busy { holders, .. } => crate::procs::busy_reason(holders),
            other => other.to_string(),
        }
    }
}

impl std::error::Error for Refusal {}

/// `e` as a person reads it: the chain down to a refusal, without the tool
/// output under it (diskutil's own words), which `{e:#}` keeps for logs.
pub fn user_message(e: &anyhow::Error) -> String {
    let Some(r) = Refusal::of(e) else {
        return format!("{e:#}");
    };
    // A refusal added as context isn't found by downcasting the chain's links.
    let r = r.to_string();
    let mut parts = vec![];
    for c in e.chain() {
        let c = c.to_string();
        let done = c == r;
        parts.push(c);
        if done {
            break;
        }
    }
    parts.join(": ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    fn user(command: &str, pid: i32) -> VolumeUser {
        VolumeUser {
            pid,
            command: command.into(),
            ports: vec![],
        }
    }

    fn busy(users: Vec<VolumeUser>) -> Refusal {
        Refusal::Busy {
            users,
            holders: vec![],
        }
    }

    #[test]
    fn busy_says_who_and_where() {
        let r = Refusal::Busy {
            users: vec![user("zsh", 71193)],
            holders: vec![Holder {
                pid: 71193,
                command: "zsh".into(),
                app: Some("Ghostty".into()),
                cwd: Some("packages/api".into()),
                idle_shell: true,
            }],
        };
        assert_eq!(
            r.to_string(),
            "a Ghostty terminal is open in it (zsh, pid 71193, in packages/api); close it or pass --force"
        );
        assert_eq!(
            r.reason(),
            "a Ghostty terminal is open in it (zsh, pid 71193, in packages/api)"
        );
        let r = busy(vec![user("zsh", 12), user("node", 40)]);
        assert_eq!(r.reason(), "in use by zsh (pid 12), node (pid 40)");
        assert_eq!(r.users(), ["zsh (pid 12)", "node (pid 40)"]);
        assert_eq!(
            busy(vec![]).to_string(),
            "a shell, editor or dev server is using it; close it or pass --force"
        );
    }

    #[test]
    fn in_use_reads_as_before() {
        let r = Refusal::InUse {
            clone: "feat".into(),
            users: vec!["node (vite)".into(), "zsh".into()],
        };
        assert_eq!(
            r.to_string(),
            "`feat` is in use by node (vite), zsh: renaming moves its folder, so they would lose \
             their working directory; close them, or pass --force"
        );
        assert_eq!(r.kind(), "in_use");
    }

    #[test]
    fn dirty_reads_as_before() {
        let r = Refusal::Dirty { clone: "feat".into() };
        assert_eq!(
            r.to_string(),
            "`feat` has uncommitted changes; commit them, or `clove update --autostash feat` to set \
             them aside and reapply them after"
        );
        assert_eq!(r.kind(), "dirty");
        let e = anyhow::Error::new(r.clone());
        assert_eq!(Refusal::of(&e), Some(&r));
    }

    #[test]
    fn found_under_any_context() {
        let busy = busy(vec![user("zsh", 12)]);
        // As an error, and as context over a tool's own error (diskutil).
        let as_error: anyhow::Result<()> = Err(anyhow::Error::new(busy.clone()));
        let e = as_error.context("unmount").context("rewind").unwrap_err();
        assert_eq!(Refusal::of(&e), Some(&busy));
        assert!(format!("{e:#}").starts_with("rewind: unmount: in use by zsh (pid 12)"));
        let tool: anyhow::Result<()> = Err(anyhow::anyhow!("Resource busy"));
        let e = tool.context(busy.clone()).context("rewind").unwrap_err();
        assert_eq!(Refusal::of(&e), Some(&busy));
        assert!(format!("{e:#}").ends_with("Resource busy"));
        assert_eq!(
            user_message(&e),
            "rewind: in use by zsh (pid 12); close it or pass --force"
        );
        assert_eq!(Refusal::of(&anyhow::anyhow!("no such checkpoint")), None);
    }
}
