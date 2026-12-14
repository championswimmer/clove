//! Forks of forks as a tree, and the order to remove them in.

use crate::repo::CloneInfo;
use anyhow::Result;
use std::collections::{HashMap, HashSet};

/// Who forked from whom, among the clones listed. A clone whose parent is
/// gone (removed without its forks) is a root.
pub struct Forest<'a> {
    parent: HashMap<&'a str, &'a str>,
    kids: HashMap<&'a str, Vec<&'a CloneInfo>>,
}

impl<'a> Forest<'a> {
    pub fn new(clones: &'a [CloneInfo]) -> Self {
        let names: HashSet<&str> = clones.iter().map(|c| c.name.as_str()).collect();
        let mut parent: HashMap<&str, &str> = clones
            .iter()
            .filter_map(|c| {
                let p = c.forked_from.as_deref()?;
                (p != c.name && names.contains(p)).then_some((c.name.as_str(), p))
            })
            .collect();
        // A loop of names (they get reused) breaks at the clone that closes it.
        for c in clones {
            let mut seen = HashSet::new();
            let mut up = parent.get(c.name.as_str()).copied();
            while let Some(u) = up {
                if u == c.name {
                    parent.remove(c.name.as_str());
                    break;
                }
                if !seen.insert(u) {
                    break;
                }
                up = parent.get(u).copied();
            }
        }
        let mut kids: HashMap<&str, Vec<&CloneInfo>> = HashMap::new();
        for c in clones {
            if let Some(p) = parent.get(c.name.as_str()) {
                kids.entry(p).or_default().push(c);
            }
        }
        for v in kids.values_mut() {
            v.sort_by_key(|c| c.created_at);
        }
        Self { parent, kids }
    }

    /// Some clone here has a fork listed with it.
    pub fn has_forks(&self) -> bool {
        !self.parent.is_empty()
    }

    pub fn parent(&self, name: &str) -> Option<&'a str> {
        self.parent.get(name).copied()
    }

    /// Its forks, oldest first.
    pub fn kids(&self, name: &str) -> &[&'a CloneInfo] {
        self.kids.get(name).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Forks under it at any depth.
    pub fn descendants(&self, name: &str) -> usize {
        self.kids(name)
            .iter()
            .map(|k| 1 + self.descendants(&k.name))
            .sum()
    }

    /// Levels of forks below it: 0 for none, 1 for forks only, ...
    pub fn height(&self, name: &str) -> usize {
        self.kids(name)
            .iter()
            .map(|k| 1 + self.height(&k.name))
            .max()
            .unwrap_or(0)
    }

    /// Its forks at any depth, deepest first: the order to remove them in,
    /// since a clone can't go before its forks.
    pub fn forks_of(&self, name: &str) -> Vec<String> {
        let mut out: Vec<(usize, String)> = vec![];
        let mut stack: Vec<(&str, usize)> = vec![(name, 1)];
        while let Some((n, depth)) = stack.pop() {
            for k in self.kids(n) {
                out.push((depth, k.name.clone()));
                stack.push((&k.name, depth + 1));
            }
        }
        out.sort_by_key(|x| std::cmp::Reverse(x.0));
        out.into_iter().map(|(_, n)| n).collect()
    }

    /// The rows of a fork tree: roots in list order, each followed by its
    /// forks (oldest first), depth first. A clone shows when `keep` says so
    /// or one of its forks shows; its forks show only when `open` says so.
    pub fn rows(
        &self,
        clones: &'a [CloneInfo],
        keep: &dyn Fn(&CloneInfo) -> bool,
        open: &dyn Fn(&CloneInfo) -> bool,
    ) -> Vec<TreeRow<'a>> {
        struct Walk<'f, 'a> {
            f: &'f Forest<'a>,
            keep: &'f dyn Fn(&CloneInfo) -> bool,
            open: &'f dyn Fn(&CloneInfo) -> bool,
            out: Vec<TreeRow<'a>>,
        }
        impl<'a> Walk<'_, 'a> {
            fn kept(&self, c: &CloneInfo) -> bool {
                (self.keep)(c) || self.f.kids(&c.name).iter().any(|k| self.kept(k))
            }
            fn visit(&mut self, c: &'a CloneInfo, depth: usize, rails: Vec<bool>, last: bool) {
                if !self.kept(c) {
                    return;
                }
                let open = (self.open)(c);
                self.out.push(TreeRow {
                    clone: c,
                    depth,
                    parent: self.f.parent(&c.name),
                    rails: rails.clone(),
                    last,
                    forks: self.f.descendants(&c.name),
                    open,
                });
                if !open {
                    return;
                }
                let kids: Vec<&'a CloneInfo> = self
                    .f
                    .kids(&c.name)
                    .iter()
                    .copied()
                    .filter(|k| self.kept(k))
                    .collect();
                let n = kids.len();
                for (i, k) in kids.into_iter().enumerate() {
                    let mut r = rails.clone();
                    if depth > 0 {
                        r.push(!last);
                    }
                    self.visit(k, depth + 1, r, i + 1 == n);
                }
            }
        }
        let mut w = Walk {
            f: self,
            keep,
            open,
            out: vec![],
        };
        for c in clones.iter().filter(|c| self.parent(&c.name).is_none()) {
            w.visit(c, 0, vec![], true);
        }
        w.out
    }
}

/// A row of a fork tree.
#[derive(Debug, Clone)]
pub struct TreeRow<'a> {
    pub clone: &'a CloneInfo,
    pub depth: usize,
    /// The clone it was forked from, when that's listed.
    pub parent: Option<&'a str>,
    /// Per column left of its connector, whether an ancestor's later sibling
    /// keeps the line going.
    pub rails: Vec<bool>,
    /// The last of its parent's forks (└ rather than ├).
    pub last: bool,
    /// Forks under it at any depth.
    pub forks: usize,
    /// Its forks are listed under it.
    pub open: bool,
}

impl TreeRow<'_> {
    /// The connectors left of its name: `│  ├─ `; empty for a root.
    pub fn gutter(&self) -> String {
        if self.depth == 0 {
            return String::new();
        }
        let mut s: String = self
            .rails
            .iter()
            .map(|on| if *on { "│  " } else { "   " })
            .collect();
        s.push_str(if self.last { "└─ " } else { "├─ " });
        s
    }
}

/// The clones to remove for `names`, each after its forks, deepest first.
/// `take(name, forks)` decides whether `name`'s forks that weren't named go
/// too; named forks go before their parent either way.
pub fn removal_order(
    clones: &[CloneInfo],
    names: &[String],
    mut take: impl FnMut(&str, &[String]) -> Result<bool>,
) -> Result<Vec<String>> {
    let forest = Forest::new(clones);
    let mut out: Vec<String> = vec![];
    for n in names {
        let mut forks = forest.forks_of(n);
        forks.retain(|f| !out.contains(f));
        let extra: Vec<String> = forks.iter().filter(|f| !names.contains(f)).cloned().collect();
        let take = extra.is_empty() || take(n, &extra)?;
        for f in forks {
            if (take || names.contains(&f)) && !out.contains(&f) {
                out.push(f);
            }
        }
        if !out.contains(n) {
            out.push(n.clone());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn c(name: &str, from: Option<&str>, at: u64) -> CloneInfo {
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

    fn all(rows: &[TreeRow]) -> Vec<String> {
        rows.iter()
            .map(|r| format!("{}{}", r.gutter(), r.clone.name))
            .collect()
    }

    fn lineage() -> Vec<CloneInfo> {
        vec![
            c("x", None, 1),
            c("x-b", Some("x"), 3),
            c("y", None, 2),
            c("x-a", Some("x"), 2),
            c("x-a-a", Some("x-a"), 4),
            // Its parent is gone: a root.
            c("z-a", Some("z"), 5),
        ]
    }

    #[test]
    fn forks_sit_under_their_parent_oldest_first() {
        let cs = lineage();
        let f = Forest::new(&cs);
        let rows = f.rows(&cs, &|_| true, &|_| true);
        assert_eq!(all(&rows), ["x", "├─ x-a", "│  └─ x-a-a", "└─ x-b", "y", "z-a"]);
        assert_eq!(rows[1].parent, Some("x"));
        assert_eq!(rows[0].forks, 3);
        assert_eq!(f.forks_of("x"), ["x-a-a", "x-a", "x-b"]);
        assert_eq!(f.descendants("x"), 3);
        assert_eq!(f.height("x"), 2);
        assert!(f.has_forks());
    }

    #[test]
    fn without_forks_rows_are_the_list() {
        let cs = vec![c("b", None, 2), c("a", None, 1)];
        let f = Forest::new(&cs);
        assert_eq!(all(&f.rows(&cs, &|_| true, &|_| true)), ["b", "a"]);
        assert!(!f.has_forks());
    }

    #[test]
    fn keep_shows_matches_with_their_ancestors_and_open_hides_forks() {
        let cs = lineage();
        let f = Forest::new(&cs);
        let only = |n: &'static str| move |c: &CloneInfo| c.name == n;
        assert_eq!(
            all(&f.rows(&cs, &only("x-a-a"), &|_| true)),
            ["x", "└─ x-a", "   └─ x-a-a"]
        );
        let closed = f.rows(&cs, &|_| true, &|c| c.name != "x");
        assert_eq!(all(&closed), ["x", "y", "z-a"]);
        assert!(!closed[0].open);
    }

    #[test]
    fn a_loop_of_names_breaks() {
        let cs = vec![c("a", Some("b"), 1), c("b", Some("a"), 2)];
        let f = Forest::new(&cs);
        assert_eq!(all(&f.rows(&cs, &|_| true, &|_| true)), ["a", "└─ b"]);
    }

    #[test]
    fn removal_takes_forks_first_when_asked() {
        let cs = lineage();
        let names = vec!["x".to_string()];
        let mut asked = vec![];
        let order = removal_order(&cs, &names, |n, extra| {
            asked.push((n.to_string(), extra.to_vec()));
            Ok(true)
        })
        .unwrap();
        assert_eq!(order, ["x-a-a", "x-a", "x-b", "x"]);
        assert_eq!(
            asked,
            [("x".to_string(), vec!["x-a-a".into(), "x-a".into(), "x-b".into()])]
        );
        // Kept forks stay, but a named one still goes before its parent.
        let names = vec!["x".to_string(), "x-a-a".to_string()];
        let order = removal_order(&cs, &names, |_, _| Ok(false)).unwrap();
        assert_eq!(order, ["x-a-a", "x"]);
        // Nothing to decide without forks.
        let order = removal_order(&cs, &["y".to_string()], |_, _| anyhow::bail!("asked")).unwrap();
        assert_eq!(order, ["y"]);
    }
}
