//! Setup steps in a clone, the environment they and the clone's shell get,
//! and files copied from the main checkout.

use crate::config::Step;
use crate::events::{Event, Reporter, Timing, timed};
use crate::git;
use crate::repo::{CloneInfo, Clove, write_json};
use crate::steps::{StepRun, run_step};
use crate::util::{run, write_atomic};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

impl Clove {
    /// Runs setup steps whose watched paths changed since `since` (all of them
    /// when `since` is None). Returns the steps that failed; a failed step leaves
    /// a usable clone.
    pub(super) fn setup(
        &self,
        r: &dyn Reporter,
        timings: &mut Vec<Timing>,
        wt: &Path,
        name: &str,
        since: Option<(&str, &str)>,
    ) -> Vec<String> {
        let env = self.clone_env(wt, name);
        let mut failed = vec![];
        // Before the setup steps: e.g. venvs from the golden image still name its path.
        let with_setup = self.config.steps.iter().filter(|s| s.setup.is_some());
        for t in crate::toolchains::used(with_setup) {
            if let Some(f) = t.before_setup {
                let _ = timed(r, timings, f.label, || {
                    (f.run)(wt, t.files);
                    Ok(())
                });
            }
        }
        // As in `changed_steps`: at the same commit nothing moved, and one
        // diff over all watched paths spares the per-step ones when nothing did.
        let moved = since.map(|(since, _)| {
            let watched: Vec<&str> = self
                .config
                .steps
                .iter()
                .filter(|s| s.setup.is_some())
                .flat_map(|s| s.watch.iter().map(String::as_str))
                .collect();
            let head = git::head_commit(wt).ok();
            head.as_deref() != Some(since) && git::any_changed(wt, since, "HEAD", &watched)
        });
        for step in &self.config.steps {
            let Some(cmd) = &step.setup else { continue };
            let label = format!("setup {}", step.name);
            if let Some((since, since_label)) = since
                && !step.watch.is_empty()
            {
                let mut args = vec!["diff", "--quiet", since, "HEAD", "--"];
                args.extend(step.watch.iter().map(String::as_str));
                if moved == Some(false) || git::ok(wt, &args) {
                    r.event(Event::Skip {
                        step: label,
                        reason: format!("unchanged since {since_label}"),
                    });
                    continue;
                }
            }
            let res = timed(r, timings, &label, || {
                run_step(
                    r,
                    StepRun {
                        label: &label,
                        command: cmd,
                        cwd: wt,
                        exec: self.config.exec,
                        step,
                        env: &env,
                        log: &self.logs_dir().join(format!("{name}-{}.log", step.name)),
                        cancel: None,
                    },
                )
            });
            if let Err(e) = res {
                r.event(Event::Warn {
                    message: format!("{e:#}"),
                });
                failed.push(step.name.clone());
            }
        }
        failed
    }

    /// Environment for warm steps; clones add their identity (see [`Clove::clone_env`]).
    pub fn step_env(&self, wt: &Path, name: &str) -> BTreeMap<String, String> {
        let mut env = self.config.env.clone();
        env.insert("CLOVE".into(), "1".into());
        env.insert("CLOVE_NAME".into(), name.into());
        env.insert("CLOVE_PATH".into(), wt.to_string_lossy().into());
        env.insert("CLOVE_ROOT".into(), self.root.to_string_lossy().into());
        env.insert("CLOVE_REPO".into(), self.name.clone());
        for t in crate::toolchains::used(&self.config.steps) {
            for (k, v) in t.env {
                env.entry(k.to_string()).or_insert_with(|| v.to_string());
            }
            if let Some(f) = t.env_hook {
                f(self, &mut env);
            }
        }
        env
    }

    /// pnpm's store on the home volume, as pnpm resolves it in the main checkout.
    pub fn pnpm_store(&self) -> Option<String> {
        let cache = self.state.join("pnpm-store");
        if let Ok(s) = std::fs::read_to_string(&cache) {
            return Some(s.trim().to_string());
        }
        let argv = crate::detect::wrap(self.config.exec, "pnpm store path");
        let store = run(Command::new(&argv[0]).args(&argv[1..]).current_dir(&self.root))
            .ok()
            .and_then(|s| s.lines().last().map(str::to_string))
            .filter(|s| s.starts_with('/'))?;
        let _ = std::fs::create_dir_all(&self.state);
        let _ = std::fs::write(&cache, &store);
        Some(store)
    }

    /// The environment a shell inside the clone should have: what clove's own
    /// steps get (config `env`, pnpm's store, CLOVE_*). Written next to the
    /// worktree, outside git, for the shell integration to load on `cd`.
    /// A clone is its own volume, so tools that keep a cache per disk (pnpm's
    /// store) would otherwise start an empty one there.
    /// It goes in the volume's root, `mount`: next to the worktree, or in it
    /// for a clone made with `--path` (where git is told to ignore it).
    pub fn write_clone_env(&self, mount: &Path, wt: &Path, name: &str) -> Result<()> {
        let dir = mount;
        let valid = |k: &str| {
            k.chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        let mut body = format!("#clove-env {}\n", crate::repo::env_token()?);
        // The branch can change under a loaded shell: `clove env` reads it live.
        body += &self
            .clone_env(wt, name)
            .into_iter()
            .filter(|(k, v)| valid(k) && k != "CLOVE_BRANCH" && !v.contains('\n'))
            .map(|(k, v)| format!("{k}={v}\n"))
            .collect::<String>();
        write_atomic(&dir.join(CLONE_ENV_FILE), body.as_bytes())
    }

    /// Untracked files in the main checkout matching `copy` (or the detected
    /// env-file patterns). Ignored directories are not descended into.
    pub fn resolve_copy(&self) -> Vec<String> {
        let patterns: Vec<String> = match &self.config.copy {
            Some(p) => p.clone(),
            None => DETECT_COPY.iter().map(|s| s.to_string()).collect(),
        };
        if patterns.is_empty() {
            return vec![];
        }
        let specs: Vec<String> = patterns
            .iter()
            .map(|p| {
                if p.contains(['*', '?', '[']) {
                    format!(":(glob){p}")
                } else {
                    p.clone()
                }
            })
            .collect();
        let mut files = std::collections::BTreeSet::new();
        for ignored in [false, true] {
            let mut args = vec!["ls-files", "-z", "--others", "--exclude-standard"];
            if ignored {
                args.extend(["--ignored", "--directory", "--no-empty-directory"]);
            }
            args.push("--");
            args.extend(specs.iter().map(String::as_str));
            if let Ok(out) = crate::util::output(git::cmd(&self.root).args(&args)) {
                for f in String::from_utf8_lossy(&out.stdout).split('\0') {
                    let skip = f.is_empty()
                        || f.ends_with('/')
                        || f.split('/').any(|c| c == "node_modules")
                        || f.contains(".example")
                        || f.contains(".sample")
                        || f.contains(".template");
                    if !skip && self.root.join(f).is_file() {
                        files.insert(f.to_string());
                    }
                }
            }
        }
        files.into_iter().collect()
    }

    /// Copies `files` (relative to the main checkout) into `wt`, overwriting.
    /// Returns how many existed and were copied.
    pub(super) fn copy_into(&self, wt: &Path, files: &[String]) -> Result<usize> {
        let mut n = 0;
        for f in files {
            let src = self.root.join(f);
            if !src.is_file() {
                continue;
            }
            let dst = wt.join(f);
            if let Some(p) = dst.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::fs::copy(&src, &dst).with_context(|| format!("copy {f}"))?;
            n += 1;
        }
        Ok(n)
    }

    /// Brings an existing clone's environment up to date after its branch moved
    /// (a pull, a rebase, a checkout): copies local files again and reruns the
    /// setup steps whose inputs changed since setup last ran. `all` reruns every step.
    pub fn setup_clone(&self, name: &str, all: bool, r: &dyn Reporter) -> Result<CloneInfo> {
        let mut meta = self.clone_meta(name)?.ok_or_else(|| self.no_clone(name))?;
        let wt = self.mount(name)?;
        let mut timings = vec![];
        let golden = self.golden_meta()?;
        let files = golden.map(|g| g.copied).unwrap_or_default();
        if !files.is_empty() {
            timed(r, &mut timings, "copy files", || {
                self.copy_into(&wt, &files).map(|_| ())
            })?;
        }
        let since = meta
            .setup_commit
            .clone()
            .unwrap_or_else(|| meta.golden_commit.clone());
        let since = (!all).then_some((since.as_str(), "last setup"));
        meta.failed_steps = self.setup(r, &mut timings, &wt, name, since);
        meta.setup_commit = git::head_commit(&wt).ok();
        // Setup can take minutes: keep a group set meanwhile.
        if let Ok(Some(now)) = self.clone_meta(name) {
            meta.group = now.group;
        }
        write_json(&self.clone_dir(name).join("meta.json"), &meta)?;
        self.info(name, false)
    }
}

/// Next to each clone's worktree: KEY=VALUE lines the shell integration loads.
pub const CLONE_ENV_FILE: &str = ".clove-env";

/// Patterns for files that live only in a developer's checkout.
const DETECT_COPY: &[&str] = &["**/.env", "**/.env.*", "**/.envrc.local", "**/.dev.vars"];

pub(super) fn step_hash(step: &Step) -> String {
    use sha2::{Digest, Sha256};
    // `tool` picks hooks and `teardown` runs only on removal: neither
    // changes what the image holds, so they leave it fresh.
    let step = Step {
        tool: None,
        teardown: None,
        ..step.clone()
    };
    let json = serde_json::to_vec(&step).unwrap_or_default();
    Sha256::digest(&json)
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}
