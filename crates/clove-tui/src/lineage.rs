//! The clone list's fork tree (`clove_core::lineage`), with the desktop
//! app's folding rules (`apps/desktop/src/components/map/lineage.ts`).

use clove_core::CloneInfo;
use std::collections::HashSet;

/// A lineage folds once its parent has more forks than this (at any depth)...
pub const MAX_FORKS: usize = 3;
/// ...or goes deeper than this many forks of forks.
pub const MAX_DEPTH: usize = 2;

/// Lineages opened or closed by hand; the rest follow [`foldable`].
#[derive(Debug, Clone, Default)]
pub struct Folds {
    pub open: HashSet<String>,
    pub closed: HashSet<String>,
}

impl Folds {
    pub fn set(&mut self, name: &str, open: bool) {
        if open {
            self.closed.remove(name);
            self.open.insert(name.to_string());
        } else {
            self.open.remove(name);
            self.closed.insert(name.to_string());
        }
    }
}

pub use clove_core::lineage::{Forest, TreeRow};

/// Big enough to fold by default.
pub fn foldable(f: &Forest, name: &str) -> bool {
    f.descendants(name) > MAX_FORKS || f.height(name) > MAX_DEPTH
}

/// Its forks are hidden: by hand if opened or closed, else when big.
pub fn folded(f: &Forest, name: &str, folds: &Folds) -> bool {
    if f.kids(name).is_empty() || folds.open.contains(name) {
        return false;
    }
    folds.closed.contains(name) || foldable(f, name)
}

/// What a folded parent says after its name.
pub fn folded_note(r: &TreeRow) -> Option<String> {
    (!r.open && r.forks > 0).then(|| format!("+{} fork{}", r.forks, if r.forks == 1 { "" } else { "s" }))
}

/// The list's rows (see [`Forest::rows`]); folded lineages hide their forks.
/// A filter (lowercase) shows matches and their ancestors, unfolded.
pub fn tree_rows<'a>(clones: &'a [CloneInfo], filter: &str, folds: &Folds) -> Vec<TreeRow<'a>> {
    let f = Forest::new(clones);
    let matches = |c: &CloneInfo| {
        filter.is_empty()
            || c.name.to_lowercase().contains(filter)
            || c.branch
                .as_deref()
                .is_some_and(|b| b.to_lowercase().contains(filter))
    };
    let open = |c: &CloneInfo| !filter.is_empty() || !folded(&f, &c.name, folds);
    f.rows(clones, &matches, &open)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(name: &str, from: Option<&str>, at: u64) -> CloneInfo {
        CloneInfo {
            name: name.into(),
            path: Default::default(),
            mounted: true,
            branch: Some(name.into()),
            head: None,
            dirty: None,
            ahead: None,
            behind: None,
            image_bytes: 0,
            own_bytes: 0,
            created_at: at,
            golden_generation: 1,
            timings: vec![],
            total_ms: 0.0,
            failed_steps: vec![],
            issue: None,
            removing_when_free: false,
            operation: None,
            status_pending: false,
            forked_from: from.map(String::from),
            checkpoints: 0,
            port_offset: None,
            id: None,
            group: None,
            placed: false,
        }
    }

    fn names(rows: &[TreeRow]) -> Vec<String> {
        rows.iter()
            .map(|r| format!("{}{}", r.gutter(), r.clone.name))
            .collect()
    }

    #[test]
    fn big_lineages_fold_until_opened() {
        let mut cs = vec![c("x", None, 1)];
        for i in 0..4 {
            cs.push(c(&format!("x-{i}"), Some("x"), 2 + i));
        }
        let mut folds = Folds::default();
        let rows = tree_rows(&cs, "", &folds);
        assert_eq!(names(&rows), ["x"]);
        assert_eq!(folded_note(&rows[0]).as_deref(), Some("+4 forks"));
        folds.set("x", true);
        assert_eq!(tree_rows(&cs, "", &folds).len(), 5);
        // Deep but small folds too.
        let deep = vec![
            c("a", None, 1),
            c("b", Some("a"), 2),
            c("c", Some("b"), 3),
            c("d", Some("c"), 4),
        ];
        assert_eq!(names(&tree_rows(&deep, "", &Folds::default())), ["a"]);
        // A filter shows a match with its ancestors, folded or not.
        assert_eq!(
            names(&tree_rows(&deep, "c", &Folds::default())),
            ["a", "└─ b", "   └─ c"]
        );
    }
}
