//! Clone groups: a personal label on a clone, kept in its metadata under
//! `~/.clove`. A clone is in one group at most; a group exists while one of
//! its clones does, and its colour lives in `groups.json` next to the clones.

use crate::repo::{CloneMeta, Clove, read_json, write_json};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Colour names, the same palette the app uses for machines.
pub const COLORS: &[&str] = &["bottle", "sage", "teal", "blue", "plum", "red", "amber", "slate"];

/// The order new groups take colours in: neighbours in it look apart.
const ASSIGN_ORDER: &[&str] = &["blue", "amber", "plum", "teal", "red", "sage", "bottle", "slate"];

/// The palette as RGB, for terminals.
pub fn rgb(color: &str) -> (u8, u8, u8) {
    match color {
        "sage" => (0x7a, 0x9a, 0x6a),
        "teal" => (0x2f, 0x8a, 0x87),
        "blue" => (0x4f, 0x7f, 0xb8),
        "plum" => (0x8a, 0x5a, 0x96),
        "red" => (0xc0, 0x56, 0x4a),
        "amber" => (0xc0, 0x8a, 0x2c),
        "slate" => (0x6b, 0x74, 0x80),
        _ => (0x3f, 0x8f, 0x63),
    }
}

/// Branch prefixes that say what kind of change it is, not what it is about.
const TYPE_PREFIXES: &[&str] = &[
    "feat", "feature", "fix", "bugfix", "chore", "docs", "doc", "refactor", "ci", "test", "tests", "perf",
    "build", "release", "hotfix", "style", "wip",
];

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub name: String,
    pub color: String,
    pub clones: Vec<String>,
}

/// Ungrouped clones whose branches share a word: offered, never applied.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GroupSuggestion {
    pub name: String,
    pub clones: Vec<String>,
    /// A group by this name already exists.
    pub existing: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Groups {
    pub groups: Vec<Group>,
    pub suggestions: Vec<GroupSuggestion>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct GroupsFile {
    #[serde(default)]
    colors: BTreeMap<String, String>,
}

/// A group name: trimmed, 1 to 40 characters, no slashes or control characters.
pub fn check_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        bail!("a group needs a name");
    }
    if n.chars().count() > 40 {
        bail!("group names are 40 characters at most");
    }
    if n.chars().any(|c| c.is_control() || c == '/') {
        bail!("group names can't hold `/` or control characters");
    }
    Ok(n.to_string())
}

/// Each group's colour: the one picked (or given when it was made), else the
/// first palette colour no other group has, in name order. Only when all 8
/// are taken do two groups share one.
pub fn assign_colors(stored: &BTreeMap<String, String>, names: &[String]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut used: Vec<String> = names.iter().filter_map(|n| stored.get(n).cloned()).collect();
    let mut sorted: Vec<&String> = names.iter().collect();
    sorted.sort();
    sorted.dedup();
    for n in sorted {
        let c = match stored.get(n) {
            Some(c) => c.clone(),
            None => {
                let free = ASSIGN_ORDER.iter().find(|c| !used.iter().any(|u| u == *c));
                let c = free.copied().unwrap_or_else(|| default_color(n)).to_string();
                used.push(c.clone());
                c
            }
        };
        out.insert(n.clone(), c);
    }
    out
}

/// A stable colour for a group without one picked.
pub fn default_color(name: &str) -> &'static str {
    let h = name
        .bytes()
        .fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x01000193));
    COLORS[h as usize % COLORS.len()]
}

/// The word a branch is about: the first after its type prefix, e.g.
/// `billing` for `feat/billing-retry`. A leading `<owner>/` segment is
/// skipped when it is the user's name.
pub fn branch_topic(branch: &str, owner: Option<&str>) -> Option<String> {
    let mut b = branch;
    if let (Some(o), Some((first, rest))) = (owner, branch.split_once('/'))
        && first.eq_ignore_ascii_case(o)
    {
        b = rest;
    }
    b.split(['/', '-', '_', '.'])
        .map(str::to_ascii_lowercase)
        .find(|w| !TYPE_PREFIXES.contains(&w.as_str()) && !w.is_empty())
        .filter(|w| w.len() >= 3 && w.chars().any(|c| c.is_ascii_alphabetic()))
}

/// A clone as suggestions see it.
#[derive(Debug, Clone, Default)]
pub struct Candidate {
    pub name: String,
    pub branch: Option<String>,
    pub group: Option<String>,
    pub forked_from: Option<String>,
}

/// Suggestions for ungrouped clones: a topic shared by two clones or more
/// (forks of one clone count once: their branches share its words anyway),
/// or one naming an existing group.
pub fn suggest(clones: &[Candidate], owner: Option<&str>) -> Vec<GroupSuggestion> {
    let existing: Vec<&str> = clones.iter().filter_map(|c| c.group.as_deref()).collect();
    let mut by_topic: BTreeMap<String, Vec<&Candidate>> = BTreeMap::new();
    for c in clones {
        if c.group.is_some() {
            continue;
        }
        if let Some(t) = c.branch.as_deref().and_then(|b| branch_topic(b, owner)) {
            by_topic.entry(t).or_default().push(c);
        }
    }
    by_topic
        .into_iter()
        .filter_map(|(topic, members)| {
            let hit = existing.iter().find(|g| g.eq_ignore_ascii_case(&topic));
            let roots = members
                .iter()
                .filter(|c| {
                    !c.forked_from
                        .as_ref()
                        .is_some_and(|p| members.iter().any(|m| &m.name == p))
                })
                .count();
            let names: Vec<String> = members.iter().map(|c| c.name.clone()).collect();
            (roots >= 2 || hit.is_some()).then(|| GroupSuggestion {
                name: hit.map_or(topic, |g| g.to_string()),
                clones: names,
                existing: hit.is_some(),
            })
        })
        .collect()
}

/// [`suggest`] for listed clones, on their current branches.
pub fn suggest_clones(clones: &[crate::CloneInfo]) -> Vec<GroupSuggestion> {
    let rows: Vec<_> = clones
        .iter()
        .map(|c| Candidate {
            name: c.name.clone(),
            branch: c.branch.clone(),
            group: c.group.clone(),
            forked_from: c.forked_from.clone(),
        })
        .collect();
    suggest(&rows, owner().as_deref())
}

/// Groups first, by name, then the ungrouped, each keeping its order. The
/// order every surface lists grouped clones in.
pub fn sort_by_group(clones: &mut [crate::CloneInfo]) {
    clones.sort_by(|a, b| match (&a.group, &b.group) {
        (Some(x), Some(y)) => x.cmp(y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
}

/// The user's name as branch prefixes use it (`pierre/feat-x`).
fn owner() -> Option<String> {
    std::env::var("USER").ok().filter(|u| !u.is_empty())
}

impl Clove {
    fn groups_path(&self) -> PathBuf {
        self.state.join("groups.json")
    }

    /// Group changes only write clones' records, so they wait for each other
    /// and not for the repo lock, which a golden refresh or a spare fill can
    /// hold for minutes.
    fn groups_lock(&self) -> Result<crate::util::FileLock> {
        std::fs::create_dir_all(&self.state)?;
        crate::util::FileLock::acquire(&self.state.join("groups.lock"))
    }

    /// Writes a clone's record back, unless it went away meanwhile (a
    /// rename or a removal): its folder must not come back.
    fn save_group(&self, name: &str, m: &CloneMeta) -> Result<()> {
        let path = self.clone_dir(name).join("meta.json");
        if !path.exists() {
            return Err(self.no_clone(name));
        }
        write_json(&path, m)
    }

    fn groups_file(&self) -> GroupsFile {
        read_json(&self.groups_path()).ok().flatten().unwrap_or_default()
    }

    fn colors_of(&self, file: &GroupsFile, metas: &[CloneMeta]) -> BTreeMap<String, String> {
        let names: Vec<String> = metas.iter().filter_map(|m| m.group.clone()).collect();
        assign_colors(&file.colors, &names)
    }

    /// Keeps the colours groups show now, so a new group takes a free one
    /// and the others don't shift.
    fn pin_colors(&self) -> Result<()> {
        let mut file = self.groups_file();
        let colors = self.colors_of(&file, &self.metas()?);
        if colors.iter().all(|(n, c)| file.colors.get(n) == Some(c)) {
            return Ok(());
        }
        file.colors.extend(colors);
        write_json(&self.groups_path(), &file)
    }

    /// Clones with their forks, at any depth, each once.
    pub fn with_forks(&self, names: &[String]) -> Result<Vec<String>> {
        let metas = self.metas()?;
        let mut out: Vec<String> = names.to_vec();
        let mut i = 0;
        while i < out.len() {
            let parent = out[i].clone();
            for m in &metas {
                if m.forked_from.as_deref() == Some(parent.as_str()) && !out.contains(&m.name) {
                    out.push(m.name.clone());
                }
            }
            i += 1;
        }
        Ok(out)
    }

    /// Forks (at any depth) of these clones that `with_forks` would add.
    pub fn forks_of_clones(&self, names: &[String]) -> Result<Vec<String>> {
        Ok(self.with_forks(names)?.split_off(names.len()))
    }

    fn metas(&self) -> Result<Vec<CloneMeta>> {
        Ok(self
            .clone_names()?
            .iter()
            .filter_map(|n| self.clone_meta(n).ok().flatten())
            .collect())
    }

    /// The repo's groups with their clones, by name, and the suggestions.
    pub fn clone_groups(&self) -> Result<Groups> {
        let metas = self.metas()?;
        let file = self.groups_file();
        let mut by: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for m in &metas {
            if let Some(g) = &m.group {
                by.entry(g.clone()).or_default().push(m.name.clone());
            }
        }
        let colors = self.colors_of(&file, &metas);
        let groups = by
            .into_iter()
            .map(|(name, clones)| Group {
                color: colors
                    .get(&name)
                    .cloned()
                    .unwrap_or_else(|| default_color(&name).into()),
                name,
                clones,
            })
            .collect();
        let rows: Vec<_> = metas
            .iter()
            .map(|m| Candidate {
                name: m.name.clone(),
                branch: self.live_branch(m),
                group: m.group.clone(),
                forked_from: m.forked_from.clone(),
            })
            .collect();
        Ok(Groups {
            groups,
            suggestions: suggest(&rows, owner().as_deref()),
        })
    }

    /// The branch checked out now; the recorded one if HEAD can't be read.
    fn live_branch(&self, m: &CloneMeta) -> Option<String> {
        match std::fs::read_to_string(self.clone_admin(&m.name).join("HEAD")) {
            Ok(h) => h.trim().strip_prefix("ref: refs/heads/").map(str::to_string),
            Err(_) => m.branch.clone(),
        }
    }

    /// Puts clones in `group`, or takes them out of theirs with None.
    pub fn set_group(&self, clones: &[String], group: Option<&str>) -> Result<Vec<String>> {
        let group = group.map(check_name).transpose()?;
        let names = clones
            .iter()
            .map(|c| self.resolve(c))
            .collect::<Result<Vec<_>>>()?;
        let _lock = self.groups_lock()?;
        for n in &names {
            let mut m = self.clone_meta(n)?.ok_or_else(|| self.no_clone(n))?;
            m.group = group.clone();
            self.save_group(n, &m)?;
        }
        if group.is_some() {
            self.pin_colors()?;
        }
        Ok(names)
    }

    /// Moves every clone of `old` to `new` (merging when `new` exists) and
    /// keeps the colour `old` had, unless `new` has one.
    pub fn rename_group(&self, old: &str, new: &str) -> Result<Group> {
        let new = check_name(new)?;
        let _lock = self.groups_lock()?;
        let mut moved = vec![];
        for mut m in self.metas()? {
            if m.group.as_deref() == Some(old) {
                m.group = Some(new.clone());
                self.save_group(&m.name, &m)?;
                moved.push(m.name);
            }
        }
        if moved.is_empty() {
            bail!("no group named `{old}`");
        }
        let mut file = self.groups_file();
        if let Some(c) = file.colors.remove(old) {
            file.colors.entry(new.clone()).or_insert(c);
            write_json(&self.groups_path(), &file)?;
        }
        drop(_lock);
        self.group(&new)
    }

    /// Takes every clone out of `name`; the clones stay.
    pub fn ungroup(&self, name: &str) -> Result<Vec<String>> {
        let _lock = self.groups_lock()?;
        let mut out = vec![];
        for mut m in self.metas()? {
            if m.group.as_deref() == Some(name) {
                m.group = None;
                self.save_group(&m.name, &m)?;
                out.push(m.name);
            }
        }
        if out.is_empty() {
            bail!("no group named `{name}`");
        }
        let mut file = self.groups_file();
        if file.colors.remove(name).is_some() {
            write_json(&self.groups_path(), &file)?;
        }
        Ok(out)
    }

    /// Picks a group's colour, one of [`COLORS`].
    pub fn set_group_color(&self, name: &str, color: &str) -> Result<Group> {
        if !COLORS.contains(&color) {
            bail!("unknown colour `{color}`; one of {}", COLORS.join(", "));
        }
        let _lock = self.groups_lock()?;
        let mut file = self.groups_file();
        file.colors.insert(name.to_string(), color.to_string());
        write_json(&self.groups_path(), &file)?;
        drop(_lock);
        self.group(name)
    }

    /// Each group's colour, picked or derived.
    pub fn group_colors(&self) -> BTreeMap<String, String> {
        let metas = self.metas().unwrap_or_default();
        self.colors_of(&self.groups_file(), &metas)
    }

    pub fn group(&self, name: &str) -> Result<Group> {
        self.clone_groups()?
            .groups
            .into_iter()
            .find(|g| g.name == name)
            .ok_or_else(|| anyhow::anyhow!("no group named `{name}`"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, branch: &str, group: Option<&str>) -> Candidate {
        Candidate {
            name: name.into(),
            branch: Some(branch.into()),
            group: group.map(String::from),
            forked_from: None,
        }
    }

    #[test]
    fn topics_skip_type_prefixes_and_the_owner() {
        assert_eq!(
            branch_topic("feat/billing-retry", None).as_deref(),
            Some("billing")
        );
        assert_eq!(
            branch_topic("fix/billing_rounding", None).as_deref(),
            Some("billing")
        );
        assert_eq!(branch_topic("hotfix-billing", None).as_deref(), Some("billing"));
        assert_eq!(
            branch_topic("pierre/feat-billing", Some("pierre")).as_deref(),
            Some("billing")
        );
        assert_eq!(
            branch_topic("pierre/feat-billing", None).as_deref(),
            Some("pierre")
        );
        assert_eq!(branch_topic("feat/12-x", None), None);
        assert_eq!(branch_topic("feat", None), None);
    }

    #[test]
    fn suggests_shared_topics_and_existing_groups_only() {
        let rows = vec![
            row("a", "feat/billing-retry", None),
            row("b", "fix/billing-rounding", None),
            row("c", "feat/search-ui", None),
            row("d", "chore/auth-bump", None),
            row("e", "feat/auth-login", Some("Auth")),
            row("f", "feat/billing-done", Some("money")),
            row("g", "chore/vite", None),
            Candidate {
                forked_from: Some("g".into()),
                ..row("g-a", "chore/vite-a", None)
            },
        ];
        let s = suggest(&rows, None);
        assert_eq!(
            s,
            vec![
                GroupSuggestion {
                    name: "Auth".into(),
                    clones: vec!["d".into()],
                    existing: true
                },
                GroupSuggestion {
                    name: "billing".into(),
                    clones: vec!["a".into(), "b".into()],
                    existing: false
                },
            ]
        );
    }

    #[test]
    fn colours_go_to_free_slots_and_picked_ones_stay() {
        let stored: BTreeMap<String, String> = [("b".to_string(), "bottle".to_string())].into();
        let names: Vec<String> = ["c", "a", "b"].iter().map(|s| s.to_string()).collect();
        let got = assign_colors(&stored, &names);
        assert_eq!(got["b"], "bottle");
        assert_eq!(got["a"], "blue");
        assert_eq!(got["c"], "amber");
        let many: Vec<String> = (0..10).map(|i| format!("g{i}")).collect();
        assert_eq!(assign_colors(&BTreeMap::new(), &many).len(), 10);
    }

    #[test]
    fn with_forks_follows_lineages() {
        let (_t, c) = repo(&[("a", "feat/a"), ("b", "feat/b"), ("x", "feat/x")]);
        for (kid, parent) in [("a1", "a"), ("a1x", "a1")] {
            let mut m = c.clone_meta("a").unwrap().unwrap();
            m.name = kid.into();
            m.forked_from = Some(parent.into());
            write_json(&c.clone_dir(kid).join("meta.json"), &m).unwrap();
        }
        assert_eq!(
            c.with_forks(&["a".into(), "b".into()]).unwrap(),
            ["a", "b", "a1", "a1x"]
        );
        assert_eq!(c.forks_of_clones(&["a1".into()]).unwrap(), ["a1x"]);
    }

    #[test]
    fn names_and_colours() {
        assert_eq!(check_name("  billing ").unwrap(), "billing");
        assert!(check_name(" ").is_err());
        assert!(check_name("a/b").is_err());
        assert!(check_name(&"x".repeat(41)).is_err());
        assert_eq!(default_color("billing"), default_color("billing"));
        assert!(COLORS.contains(&default_color("anything")));
    }

    fn repo(clones: &[(&str, &str)]) -> (tempfile::TempDir, Clove) {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("app");
        std::fs::create_dir_all(&root).unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(&root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let mut c = Clove::open(&root).unwrap();
        c.state = t.path().join("state");
        c.config.clone_root = t.path().join("app.clove");
        for (name, branch) in clones {
            let meta = CloneMeta {
                name: name.to_string(),
                branch: Some(branch.to_string()),
                path: c.clone_worktree(name),
                mount: c.clone_mount(name),
                base: "origin/main".into(),
                golden_commit: String::new(),
                golden_generation: 1,
                created_at: 1,
                timings: vec![],
                total_ms: 0.0,
                failed_steps: vec![],
                setup_commit: None,
                forked_from: None,
                past: vec![],
                made_by: vec![],
                group: None,
            };
            write_json(&c.clone_dir(name).join("meta.json"), &meta).unwrap();
        }
        (t, c)
    }

    #[test]
    fn set_rename_recolour_and_ungroup() {
        let (_t, c) = repo(&[
            ("a", "feat/billing-retry"),
            ("b", "fix/billing-rounding"),
            ("c", "feat/search"),
        ]);
        let g = c.clone_groups().unwrap();
        assert!(g.groups.is_empty());
        assert_eq!(g.suggestions[0].name, "billing");
        assert_eq!(g.suggestions[0].clones, ["a", "b"]);

        c.set_group(&["a".into(), "b".into()], Some(" billing ")).unwrap();
        assert_eq!(
            c.clone_meta("a").unwrap().unwrap().group.as_deref(),
            Some("billing")
        );
        let g = c.clone_groups().unwrap();
        assert_eq!(g.groups[0].clones, ["a", "b"]);
        assert_eq!(g.groups[0].color, "blue", "the first free colour");
        c.set_group(&["c".into()], Some("search")).unwrap();
        assert_eq!(c.group("search").unwrap().color, "amber", "the next free one");
        assert!(g.suggestions.is_empty());

        c.set_group_color("billing", "plum").unwrap();
        assert!(c.set_group_color("billing", "pink").is_err());
        let g = c.rename_group("billing", "money").unwrap();
        assert_eq!((g.name.as_str(), g.color.as_str()), ("money", "plum"));
        assert_eq!(g.clones, ["a", "b"]);
        assert!(c.rename_group("nope", "x").is_err());

        c.set_group(&["a".into()], None).unwrap();
        assert_eq!(c.group("money").unwrap().clones, ["b"]);
        c.set_group(&["c".into()], None).unwrap();
        assert_eq!(c.ungroup("money").unwrap(), ["b"]);
        assert!(c.clone_groups().unwrap().groups.is_empty());
        assert_eq!(c.clone_names().unwrap().len(), 3);
        assert!(c.set_group(&["zzz".into()], Some("x")).is_err());
    }
}
