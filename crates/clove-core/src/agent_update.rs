//! Keeps the agent setup `clove agents install` wrote current across clove
//! upgrades.
//!
//! `agents.json` in clove's state dir holds the version that last wrote the
//! setup and a fingerprint of clove's part of each file. The first run of a
//! newer clove rewrites only targets that are outdated and still as clove left
//! them: a missing piece (never installed, or removed) and one the user edited
//! (a hook taken out by hand) stay as they are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::agents::{self, Env, State};
use crate::util::FileLock;

const STAMP: &str = "agents.json";
const LOCK: &str = "agents.lock";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stamp {
    version: String,
    #[serde(default)]
    written: BTreeMap<PathBuf, String>,
    /// Refreshed by a run nobody watched (the service, a hook); the next CLI,
    /// TUI or app start says so.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unseen: Vec<String>,
    /// Every target this version knew, installed or not: one missing from
    /// it is new in a later version. Absent from stamps of older versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    known: Option<Vec<PathBuf>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Updated {
    pub version: String,
    /// The targets refreshed, as `clove agents status` names them.
    pub what: Vec<String>,
}

impl Updated {
    pub fn message(&self) -> String {
        format!(
            "updated the agent setup for clove {} ({}); restart running agent sessions to pick it up",
            self.version,
            self.what.join(", ")
        )
    }
}

/// Run at the start of every surface. `seen`: a person sees what it returns
/// (CLI, TUI, app); otherwise the notice waits for one who will. Costs one
/// small file read unless clove's version changed.
pub fn check(seen: bool) -> Option<Updated> {
    if agents::hooks_disabled() || crate::util::env_flag("CLOVE_NO_AGENT_UPDATE") {
        return None;
    }
    check_with(
        &crate::state_home(),
        crate::upgrade::VERSION,
        seen,
        &auto_update,
        &agents::current_env,
    )
}

/// `[agents] auto_update` in the personal config; on unless set to false.
fn auto_update() -> bool {
    crate::config::read(&crate::config::user_config_path())
        .ok()
        .flatten()
        .and_then(|f| f.agents?.auto_update)
        .unwrap_or(true)
}

fn check_with(
    dir: &Path,
    version: &str,
    seen: bool,
    enabled: &dyn Fn() -> bool,
    env: &dyn Fn() -> anyhow::Result<Env>,
) -> Option<Updated> {
    let path = dir.join(STAMP);
    let due = |s: &Option<Stamp>| {
        s.as_ref()
            .is_none_or(|s| s.version != version && !crate::upgrade::newer(&s.version, version))
    };
    let to_show = |s: &Option<Stamp>| seen && s.as_ref().is_some_and(|s| !s.unseen.is_empty());
    let stamp = load(&path);
    if !to_show(&stamp) && !(due(&stamp) && enabled()) {
        return None;
    }
    std::fs::create_dir_all(dir).ok()?;
    // Another clove holding it is doing this same work.
    let _lock = FileLock::try_acquire(&dir.join(LOCK)).ok()?;
    let mut stamp = load(&path);
    if due(&stamp) && enabled() {
        let env = env().ok()?;
        let refreshed = refresh(&env, stamp.as_ref());
        let mut fresh = stamp_of(&env, version);
        fresh.unseen = stamp.map(|s| s.unseen).unwrap_or_default();
        for w in refreshed {
            if !fresh.unseen.contains(&w) {
                fresh.unseen.push(w);
            }
        }
        stamp = Some(fresh);
    }
    let mut stamp = stamp?;
    let shown = if seen {
        std::mem::take(&mut stamp.unseen)
    } else {
        vec![]
    };
    save(&path, &stamp);
    (!shown.is_empty()).then_some(Updated {
        version: stamp.version,
        what: shown,
    })
}

/// Rewrites the outdated targets clove left as they are. Without a stamp (a
/// clove from before stamps wrote them) every outdated one counts as clove's.
/// A skill new since the stamp is added where clove's own skill is.
fn refresh(env: &Env, stamp: Option<&Stamp>) -> Vec<String> {
    let all = agents::fingerprinted(env);
    let state = |p: &Path| all.iter().find(|(t, _)| t.path == p).map(|(t, _)| t.state);
    let known = stamp.and_then(|s| s.known.as_ref());
    let new: Vec<PathBuf> = agents::extra_skills(env)
        .into_iter()
        .filter(|(extra, main)| {
            state(extra) == Some(State::Missing)
                && state(main).is_some_and(|s| s != State::Missing)
                && known.is_none_or(|k| !k.contains(extra))
        })
        .map(|(extra, _)| extra)
        .collect();
    let keep: Vec<PathBuf> = all
        .iter()
        .filter(|(t, print)| {
            t.state == State::Outdated
                && !t
                    .path
                    .symlink_metadata()
                    .is_ok_and(|m| m.file_type().is_symlink())
                && stamp.is_none_or(|s| s.written.get(&t.path) == Some(print))
        })
        .map(|(t, _)| t.path.clone())
        .chain(new)
        .collect();
    if keep.is_empty() {
        return vec![];
    }
    // A failure (settings.json broken by hand) leaves the rest to doctor.
    agents::install_only(env, &|p| keep.iter().any(|k| k == p))
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.what.to_string())
        .collect()
}

fn stamp_of(env: &Env, version: &str) -> Stamp {
    let all = agents::fingerprinted(env);
    Stamp {
        version: version.to_string(),
        known: Some(all.iter().map(|(t, _)| t.path.clone()).collect()),
        written: all
            .into_iter()
            .filter(|(t, _)| t.state != State::Missing)
            .map(|(t, print)| (t.path, print))
            .collect(),
        unseen: vec![],
    }
}

fn load(path: &Path) -> Option<Stamp> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn save(path: &Path, s: &Stamp) {
    if let Ok(json) = serde_json::to_vec_pretty(s) {
        let _ = crate::util::write_atomic(path, &json);
    }
}

/// Held while `clove agents install` or `remove` writes, so a refresh can't
/// interleave with it.
pub(crate) fn lock() -> Option<FileLock> {
    let dir = crate::state_home();
    std::fs::create_dir_all(&dir).ok()?;
    FileLock::acquire(&dir.join(LOCK)).ok()
}

/// After `clove agents install` or `remove`: what it left is the user's choice.
pub(crate) fn record(env: &Env) {
    record_in(&crate::state_home(), env, crate::upgrade::VERSION);
}

fn record_in(dir: &Path, env: &Env, version: &str) {
    if std::fs::create_dir_all(dir).is_ok() {
        save(&dir.join(STAMP), &stamp_of(env, version));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD_SKILL: &str = "---\nname: clove\n---\nold\n<!-- clove:managed -->\n";

    struct Home {
        _t: tempfile::TempDir,
        home: PathBuf,
        state: PathBuf,
    }

    impl Home {
        fn new() -> Self {
            let t = tempfile::tempdir().unwrap();
            let home = t.path().join("home");
            let state = t.path().join("state");
            std::fs::create_dir_all(home.join(".claude")).unwrap();
            Self { _t: t, home, state }
        }
        fn env(&self) -> Env {
            Env::for_home(&self.home)
        }
        fn claude(&self, rel: &str) -> PathBuf {
            self.home.join(".claude").join(rel)
        }
        fn check(&self, version: &str, seen: bool) -> Option<Updated> {
            self.check_if(version, seen, true)
        }
        fn check_if(&self, version: &str, seen: bool, on: bool) -> Option<Updated> {
            let home = self.home.clone();
            check_with(&self.state, version, seen, &|| on, &move || {
                Ok(Env::for_home(&home))
            })
        }
        fn state(&self, what: &str) -> State {
            agents::status_in(&self.home)
                .into_iter()
                .find(|t| t.what == what)
                .unwrap()
                .state
        }
        fn settings(&self, hooks: &[(&str, &str)]) {
            let mut v = serde_json::json!({ "theme": "dark", "hooks": {} });
            for (event, cmd) in hooks {
                v["hooks"][event] = serde_json::json!([{ "hooks": [{ "type": "command", "command": cmd }] }]);
            }
            std::fs::write(self.claude("settings.json"), v.to_string()).unwrap();
        }
        /// What clove 0.1.32 left: the worktree hooks without the attention ones.
        fn old_install(&self) {
            agents::apply_in(&self.home, true).unwrap();
            std::fs::write(self.claude("skills/clove/SKILL.md"), OLD_SKILL).unwrap();
            self.settings(&[
                ("WorktreeCreate", "clove hook worktree-create"),
                ("WorktreeRemove", "clove hook worktree-remove"),
            ]);
        }
    }

    #[test]
    fn a_new_version_refreshes_outdated_targets_once() {
        let h = Home::new();
        h.old_install();
        assert_eq!(h.state("Claude Code hooks"), State::Outdated);
        let u = h.check("0.2.0", true).expect("refreshed");
        assert_eq!(u.version, "0.2.0");
        assert_eq!(u.what, ["Claude Code skill", "Claude Code hooks"]);
        assert!(
            u.message()
                .starts_with("updated the agent setup for clove 0.2.0 (Claude Code skill")
        );
        assert_eq!(agents::summary(&agents::status_in(&h.home)), State::Installed);
        let settings = std::fs::read_to_string(h.claude("settings.json")).unwrap();
        assert!(settings.contains("\"theme\"") && settings.contains("clove hook attention"));
        assert_eq!(h.check("0.2.0", true), None, "silent once the version is stamped");
    }

    #[test]
    fn a_new_skill_is_added_where_cloves_skill_is() {
        let h = Home::new();
        agents::apply_in(&h.home, true).unwrap();
        let tune = h.claude("skills/clove-tune/SKILL.md");
        std::fs::remove_dir_all(tune.parent().unwrap()).unwrap();
        // A stamp from before the tune skill: it lists no `known` targets.
        let old = Stamp {
            version: "0.1.0".into(),
            ..Default::default()
        };
        save(&h.state.join(STAMP), &old);
        let u = h.check("0.2.0", true).unwrap();
        assert_eq!(u.what, ["Claude Code tune skill"]);
        assert_eq!(h.state("Claude Code tune skill"), State::Installed);

        // Taken out by hand under a version that knew it: it stays out.
        std::fs::remove_dir_all(tune.parent().unwrap()).unwrap();
        assert_eq!(h.check("0.3.0", true), None);
        assert_eq!(h.state("Claude Code tune skill"), State::Missing);
    }

    #[test]
    fn missing_targets_stay_missing() {
        let h = Home::new();
        h.old_install();
        std::fs::remove_dir_all(h.claude("skills")).unwrap();
        let u = h.check("0.2.0", true).unwrap();
        assert_eq!(u.what, ["Claude Code hooks"]);
        assert_eq!(h.state("Claude Code skill"), State::Missing);
    }

    #[test]
    fn a_removed_setup_stays_removed() {
        let h = Home::new();
        agents::apply_in(&h.home, true).unwrap();
        agents::apply_in(&h.home, false).unwrap();
        record_in(&h.state, &h.env(), "0.1.0");
        assert_eq!(h.check("0.2.0", true), None);
        assert_eq!(agents::summary(&agents::status_in(&h.home)), State::Missing);
    }

    #[test]
    fn a_hook_taken_out_by_hand_is_not_put_back() {
        let h = Home::new();
        agents::apply_in(&h.home, true).unwrap();
        record_in(&h.state, &h.env(), "0.1.0");
        h.settings(&[
            ("WorktreeCreate", "clove hook worktree-create"),
            ("WorktreeRemove", "clove hook worktree-remove"),
            ("UserPromptSubmit", "clove hook attention"),
        ]);
        assert_eq!(h.check("0.2.0", true), None);
        assert_eq!(h.state("Claude Code hooks"), State::Outdated);
    }

    #[test]
    fn what_a_recorded_install_left_is_refreshed() {
        let h = Home::new();
        h.old_install();
        record_in(&h.state, &h.env(), "0.1.0");
        let u = h.check("0.2.0", true).unwrap();
        assert_eq!(u.what, ["Claude Code skill", "Claude Code hooks"]);
    }

    #[test]
    fn opting_out_changes_nothing_until_turned_back_on() {
        let h = Home::new();
        h.old_install();
        assert_eq!(h.check_if("0.2.0", true, false), None);
        assert_eq!(h.state("Claude Code hooks"), State::Outdated);
        assert!(!h.state.join(STAMP).exists());
        assert!(h.check_if("0.2.0", true, true).is_some());
    }

    #[test]
    fn an_older_clove_leaves_a_newer_setup_alone() {
        let h = Home::new();
        h.old_install();
        record_in(&h.state, &h.env(), "0.3.0");
        assert_eq!(h.check("0.2.0", true), None);
        assert_eq!(h.state("Claude Code hooks"), State::Outdated);
    }

    #[test]
    fn a_background_refresh_is_announced_by_the_next_seen_run() {
        let h = Home::new();
        h.old_install();
        assert_eq!(h.check("0.2.0", false), None);
        assert_eq!(h.state("Claude Code hooks"), State::Installed);
        assert_eq!(
            h.check("0.2.0", false),
            None,
            "the service doesn't take the notice"
        );
        let u = h.check("0.2.0", true).unwrap();
        assert_eq!(u.what, ["Claude Code skill", "Claude Code hooks"]);
        assert_eq!(h.check("0.2.0", true), None);
    }

    #[test]
    fn an_unchanged_version_reads_only_the_stamp() {
        let h = Home::new();
        record_in(&h.state, &h.env(), "0.2.0");
        let r = check_with(&h.state, "0.2.0", true, &|| panic!("config read"), &|| {
            panic!("agent files read")
        });
        assert_eq!(r, None);
    }

    #[test]
    fn an_older_pi_extension_is_replaced() {
        let h = Home::new();
        std::fs::create_dir_all(h.home.join(".pi/agent")).unwrap();
        agents::apply_in(&h.home, true).unwrap();
        let ext = h.home.join(".pi/agent/extensions/clove.js");
        std::fs::write(&ext, "// Managed by clove 0.1.0\nexport default () => {};\n").unwrap();
        record_in(&h.state, &h.env(), "0.1.0");
        let u = h.check("0.2.0", true).unwrap();
        assert_eq!(u.what, ["Pi extension"]);
        assert_eq!(std::fs::read_to_string(&ext).unwrap(), agents::PI_EXTENSION);
    }

    #[test]
    fn nothing_installed_stamps_the_version_and_writes_nothing() {
        let h = Home::new();
        assert_eq!(h.check("0.2.0", true), None);
        assert!(h.state.join(STAMP).exists());
        assert_eq!(agents::summary(&agents::status_in(&h.home)), State::Missing);
    }
}
