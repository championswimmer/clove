//! The words a list shows for one clone's state (`clove ls`'s CHANGES, the
//! TUI's column). Frontends pick the colours.

use crate::repo::CloneInfo;
use crate::update::Strategy;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusPart {
    /// Broken outside clove; cleanup finishes removing it.
    Issue(String),
    /// An update stopped on conflicts.
    Conflicts(Strategy),
    RemovingWhenFree,
    Unmounted,
    Dirty,
    Ahead(u32),
    Behind(u32),
    Clean,
    /// Mounted, but git wasn't asked (yet).
    Unknown,
}

impl std::fmt::Display for StatusPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StatusPart::Issue(s) => f.write_str(s),
            StatusPart::Conflicts(op) => write!(f, "{}: conflicts", op.word()),
            StatusPart::RemovingWhenFree => f.write_str("removing when free"),
            StatusPart::Unmounted => f.write_str("unmounted"),
            StatusPart::Dirty => f.write_str("dirty"),
            StatusPart::Ahead(n) => write!(f, "↑{n}"),
            StatusPart::Behind(n) => write!(f, "↓{n}"),
            StatusPart::Clean => f.write_str("clean"),
            StatusPart::Unknown => f.write_str("·"),
        }
    }
}

impl CloneInfo {
    /// Its state, most pressing first: one part, or dirty/ahead/behind together.
    pub fn state(&self) -> Vec<StatusPart> {
        if let Some(issue) = &self.issue {
            return vec![StatusPart::Issue(issue.clone())];
        }
        if let Some(op) = self.operation {
            return vec![StatusPart::Conflicts(op)];
        }
        if self.removing_when_free {
            return vec![StatusPart::RemovingWhenFree];
        }
        if !self.mounted {
            return vec![StatusPart::Unmounted];
        }
        let mut parts = vec![];
        if self.dirty == Some(true) {
            parts.push(StatusPart::Dirty);
        }
        if let Some(a) = self.ahead.filter(|a| *a > 0) {
            parts.push(StatusPart::Ahead(a));
        }
        if let Some(b) = self.behind.filter(|b| *b > 0) {
            parts.push(StatusPart::Behind(b));
        }
        if parts.is_empty() {
            parts.push(if self.dirty.is_some() {
                StatusPart::Clean
            } else {
                StatusPart::Unknown
            });
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clone() -> CloneInfo {
        CloneInfo {
            name: "c".into(),
            path: Default::default(),
            mounted: true,
            branch: None,
            head: None,
            dirty: Some(false),
            ahead: Some(0),
            behind: Some(0),
            image_bytes: 0,
            own_bytes: 0,
            created_at: 0,
            golden_generation: 1,
            timings: vec![],
            total_ms: 0.0,
            failed_steps: vec![],
            issue: None,
            removing_when_free: false,
            operation: None,
            status_pending: false,
            forked_from: None,
            checkpoints: 0,
            port_offset: None,
            id: None,
            group: None,
            placed: false,
        }
    }

    fn words(c: &CloneInfo) -> Vec<String> {
        c.state().iter().map(ToString::to_string).collect()
    }

    #[test]
    fn clean_dirty_ahead_behind() {
        let mut c = clone();
        assert_eq!(words(&c), ["clean"]);
        c.dirty = Some(true);
        c.ahead = Some(2);
        c.behind = Some(3);
        assert_eq!(words(&c), ["dirty", "↑2", "↓3"]);
        c.dirty = None;
        c.ahead = None;
        c.behind = None;
        assert_eq!(c.state(), [StatusPart::Unknown]);
    }

    #[test]
    fn the_most_pressing_state_wins() {
        let mut c = clone();
        c.dirty = Some(true);
        c.mounted = false;
        assert_eq!(c.state(), [StatusPart::Unmounted]);
        c.removing_when_free = true;
        assert_eq!(c.state(), [StatusPart::RemovingWhenFree]);
        c.operation = Some(Strategy::Rebase);
        assert_eq!(words(&c), ["rebase: conflicts"]);
        c.issue = Some("worktree deleted".into());
        assert_eq!(words(&c), ["worktree deleted"]);
    }
}
