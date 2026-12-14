//! `clove doctor`: checks the machine and repo, with a fix for each problem.

use crate::backend::{self, Backend};
use crate::detect::required_tool;
use crate::repo::Clove;
use crate::util::{run, which};
use serde::Serialize;
use std::process::Command;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub name: String,
    pub level: Level,
    pub detail: String,
    pub fix: Option<String>,
}

fn check(name: &str, level: Level, detail: impl Into<String>, fix: Option<String>) -> Check {
    Check {
        name: name.into(),
        level,
        detail: detail.into(),
        fix,
    }
}

fn trash(c: &Clove) -> Check {
    let t = c.trash_summary();
    let keep = match t.keep_secs {
        0 => "off: removals delete at once".to_string(),
        s => format!("kept {}", crate::util::human_age(s)),
    };
    let held = format!(
        "{} removed clone{}, {} ({keep})",
        t.entries,
        if t.entries == 1 { "" } else { "s" },
        crate::util::human_bytes(t.bytes)
    );
    if t.disk_low && t.entries > 0 {
        return check(
            "trash",
            Level::Warn,
            format!("{held}; the disk is low, so the oldest go first"),
            Some("clove trash empty".into()),
        );
    }
    check("trash", Level::Ok, held, None)
}

/// Disk images and the volume they live on.
#[cfg(target_os = "macos")]
fn storage() -> Vec<Check> {
    let mut out = vec![];
    match Backend::detect() {
        Ok(Backend::Asif) => out.push(check(
            "disk images",
            Level::Ok,
            "ASIF via diskutil (macOS 26+)",
            None,
        )),
        Ok(Backend::Sparse) => out.push(check(
            "disk images",
            Level::Warn,
            "falling back to hdiutil sparse images; macOS 26+ is faster",
            None,
        )),
        Ok(other) => out.push(check(
            "disk images",
            Level::Fail,
            format!("{other:?} on macOS"),
            None,
        )),
        Err(e) => out.push(check("disk images", Level::Fail, format!("{e:#}"), None)),
    }
    let home = crate::repo::state_home();
    let _ = std::fs::create_dir_all(&home);
    match backend::fs_type(&home).as_deref() {
        Some("apfs") => out.push(check(
            "state volume",
            Level::Ok,
            format!("{} is on APFS", home.display()),
            None,
        )),
        Some(t) => out.push(check(
            "state volume",
            Level::Fail,
            format!("{} is on {t}; images need APFS clonefile", home.display()),
            Some("export CLOVE_HOME=<a directory on an APFS volume>".into()),
        )),
        None => {}
    }
    out
}

/// btrfs-progs, kernel support, loop devices and udisks.
#[cfg(target_os = "linux")]
fn storage() -> Vec<Check> {
    let mut out = vec![];
    match Backend::detect() {
        Ok(_) => out.push(check(
            "btrfs-progs",
            Level::Ok,
            run(Command::new("btrfs").arg("--version"))
                .ok()
                .and_then(|v| v.lines().next().map(str::to_string))
                .unwrap_or_else(|| "installed".into()),
            None,
        )),
        Err(_) => out.push(check(
            "btrfs-progs",
            Level::Fail,
            "mkfs.btrfs and btrfs not found; clove keeps each repo in a btrfs image",
            Some(backend::btrfs::install("btrfs-progs")),
        )),
    }
    out.push(match backend::btrfs::kernel_btrfs() {
        backend::btrfs::KernelBtrfs::Ready => check("kernel btrfs", Level::Ok, "btrfs is available", None),
        backend::btrfs::KernelBtrfs::Loadable => check(
            "kernel btrfs",
            Level::Warn,
            "btrfs isn't loaded; mounting will try to load it",
            Some("sudo modprobe btrfs".into()),
        ),
        backend::btrfs::KernelBtrfs::Missing => check(
            "kernel btrfs",
            Level::Fail,
            "the running kernel has no btrfs, built in or as a module; images can't be mounted",
            Some("boot a kernel built with CONFIG_BTRFS_FS".into()),
        ),
    });
    if std::path::Path::new("/dev/loop-control").exists() {
        out.push(check(
            "loop devices",
            Level::Ok,
            "/dev/loop-control present",
            None,
        ));
    } else {
        out.push(check(
            "loop devices",
            Level::Fail,
            "no /dev/loop-control; images can't be attached",
            Some("sudo modprobe loop".into()),
        ));
    }
    if which("udisksctl").is_some() {
        out.push(check(
            "udisks2",
            Level::Ok,
            "udisksctl attaches images without sudo",
            None,
        ));
    } else {
        out.push(check(
            "udisks2",
            Level::Warn,
            "udisksctl not found; attaching images falls back to `sudo -n`",
            Some(backend::btrfs::install("udisks2")),
        ));
    }
    out
}

pub fn machine() -> Vec<Check> {
    let mut out = storage();
    match run(Command::new(crate::git::bin()).arg("--version")) {
        Ok(v) => {
            let ver = v.trim_start_matches("git version ").to_string();
            let ok = ver
                .split('.')
                .take(2)
                .map(|p| p.parse::<u32>().unwrap_or(0))
                .collect::<Vec<_>>();
            let new_enough = ok.first().copied().unwrap_or(0) > 2
                || (ok.first() == Some(&2) && ok.get(1).copied().unwrap_or(0) >= 38);
            out.push(check(
                "git",
                if new_enough { Level::Ok } else { Level::Warn },
                if new_enough {
                    ver
                } else {
                    format!("{ver}; 2.38+ recommended")
                },
                None,
            ));
        }
        Err(_) => out.push(check("git", Level::Fail, "git not found", None)),
    }
    out.extend(agents());
    out
}

/// Whether the coding agents on this machine know about clove.
fn agents() -> Option<Check> {
    let ts = crate::agents::status().ok()?;
    if ts.is_empty() {
        return None;
    }
    let fix = Some("clove agents install".to_string());
    Some(match crate::agents::summary(&ts) {
        crate::agents::State::Installed => check(
            "agents",
            Level::Ok,
            "coding agents know clove (clove guide)",
            None,
        ),
        crate::agents::State::Missing => check(
            "agents",
            Level::Warn,
            "coding agents don't know clove and will use git worktree add",
            fix,
        ),
        crate::agents::State::Outdated => check(
            "agents",
            Level::Warn,
            "agent instructions are partly missing or out of date; upgrades refresh only what clove left unedited",
            fix,
        ),
    })
}

/// The clone `new` claims, mounted ahead of time.
fn spare(c: &Clove) -> Option<Check> {
    use crate::spare::SpareState::*;
    let (level, detail, fix) = match c.spare_state() {
        Off => return None,
        Ready(g) => (Level::Ok, format!("mounted, gen {g}"), None),
        Filling => (Level::Ok, "being made".to_string(), None),
        Missing => (
            Level::Ok,
            "none yet; the next new mounts its own and makes one".to_string(),
            Some("clove spare".into()),
        ),
        Stale(why) => (
            Level::Warn,
            format!("unusable: {why}"),
            Some("clove spare".into()),
        ),
        Unsupported(why) => (
            Level::Warn,
            format!("off on this machine: {why}"),
            Some("clove spare (tries again), or clove config set spare false".into()),
        ),
    };
    Some(check("spare clone", level, detail, fix))
}

pub fn repo(c: &Clove) -> Vec<Check> {
    let mut out = vec![];
    let src = if c.config.steps_detected {
        "detected"
    } else {
        "from config"
    };
    let names: Vec<_> = c.config.steps.iter().map(|s| s.name.as_str()).collect();
    out.push(check(
        "steps",
        Level::Ok,
        if names.is_empty() {
            "none (clones get only the checkout; add [[step]] to .clove.toml)".to_string()
        } else {
            format!("{} ({src})", names.join(", "))
        },
        None,
    ));
    if c.config.steps_detected {
        let plan = crate::detect::plan(&c.root, c.config.nested_installs);
        // Ones the config already warms (an [[add_step]] watching their files) are fine.
        let covered = |d: &String| {
            let prefix = format!("{d}/");
            c.config
                .steps
                .iter()
                .any(|s| s.watch.iter().any(|w| w.starts_with(&prefix)))
        };
        let list = |v: &[String]| {
            let shown: Vec<&str> = v.iter().take(6).map(String::as_str).collect();
            let more = v.len().saturating_sub(shown.len());
            let more = if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            };
            format!("{}{more}", shown.join(", "))
        };
        let installs: Vec<String> = plan
            .skipped_installs
            .iter()
            .filter(|d| !covered(d))
            .cloned()
            .collect();
        if !installs.is_empty() {
            out.push(check(
                "nested installs",
                Level::Warn,
                format!(
                    "more nested projects than nested_installs ({}) for {}, so clones get none of their dependencies: {}",
                    c.config.nested_installs,
                    plan.skipped_groups
                        .iter()
                        .map(|(g, n)| format!("{g} ({n})"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    list(&installs)
                ),
                Some(format!(
                    "clove config set nested_installs {} (or add [[add_step]] entries for the ones you work on)",
                    plan.skipped_groups.iter().map(|(_, n)| *n).max().unwrap_or_default()
                )),
            ));
        }
        let locks: Vec<String> = plan
            .unreadable_locks
            .iter()
            .filter(|d| !covered(d))
            .cloned()
            .collect();
        if !locks.is_empty() {
            out.push(check(
                "nested lockfiles",
                Level::Warn,
                format!(
                    "pnpm can't read these projects' old lockfiles, so clones get none of their dependencies: {}",
                    list(&locks)
                ),
                Some("run `pnpm install` in each to rewrite its lockfile, or delete the project if it's dead".into()),
            ));
        }
        let builds: Vec<String> = plan
            .skipped_builds
            .iter()
            .filter(|d| !covered(d))
            .cloned()
            .collect();
        if !builds.is_empty() {
            out.push(check(
                "nested builds",
                Level::Ok,
                format!(
                    "{} Rust workspaces aren't prebuilt (more than {}): {}",
                    plan.skipped_builds.len(),
                    crate::detect::MAX_NESTED_BUILDS,
                    list(&builds)
                ),
                Some("add [[add_step]] entries for the ones you work on".into()),
            ));
        }
    }
    for s in &c.config.steps {
        if let Some(id) = s.tool.as_deref()
            && crate::toolchains::get(id).is_none()
        {
            let known: Vec<&str> = crate::toolchains::TOOLCHAINS.iter().map(|t| t.id).collect();
            out.push(check(
                &format!("step {}", s.name),
                Level::Warn,
                format!("unknown tool {id:?}: no tool check or hooks for it"),
                Some(format!("use one of {}, or remove `tool`", known.join(", "))),
            ));
        }
        if let Some(tool) = required_tool(s)
            && which(tool).is_none()
            && c.config.exec == crate::config::Exec::None
        {
            out.push(check(
                &format!("tool {tool}"),
                Level::Warn,
                format!("step {} needs {tool} on PATH", s.name),
                None,
            ));
        }
    }
    #[cfg(target_os = "linux")]
    out.extend(fstab(c));
    #[cfg(target_os = "linux")]
    out.extend(wsl(c));
    #[cfg(target_os = "linux")]
    out.extend(quota(c));
    match c.golden_meta() {
        Ok(Some(m)) => {
            let f = c.freshness().ok().flatten();
            let (level, detail, fix) = match f.as_ref().and_then(|f| f.reason.clone()) {
                _ if f.as_ref().is_some_and(|f| f.refreshing.is_some()) => {
                    (Level::Ok, "refreshing now".to_string(), None)
                }
                Some(why) => (
                    Level::Warn,
                    format!("stale: {why}"),
                    Some(if c.config.refresh.auto {
                        "clove refresh (or let the next `clove new` start one; `clove service install` checks hourly)"
                            .to_string()
                    } else {
                        "clove refresh".to_string()
                    }),
                ),
                None => (Level::Ok, "fresh".to_string(), None),
            };
            out.push(check(
                "golden",
                level,
                format!(
                    "gen {} at {}, {detail}",
                    m.generation,
                    &m.commit[..m.commit.len().min(10)]
                ),
                fix,
            ));
            if !m.copied.is_empty() {
                let how = if c.config.copy.is_some() {
                    "listed in `copy`"
                } else {
                    "gitignored env files, detected"
                };
                out.push(check(
                    "local files",
                    Level::Ok,
                    format!(
                        "copied into each clone, since git won't bring them ({how}): {}",
                        m.copied.join(", ")
                    ),
                    None,
                ));
            }
            if m.dirty {
                out.push(check(
                    "golden clean",
                    Level::Warn,
                    "warm steps modify tracked files; every clone starts dirty",
                    None,
                ));
            }
            if !m.failed_steps.is_empty() {
                out.push(check(
                    "golden warm",
                    Level::Warn,
                    format!(
                        "detected nested projects failed to warm, so clones lack their dependencies: {} (logs in {})",
                        m.failed_steps.join(", "),
                        c.logs_dir().display()
                    ),
                    Some(format!(
                        "fix the project, or leave it out with an [[add_step]] named {} and no commands",
                        m.failed_steps[0]
                    )),
                ));
            }
            out.extend(spare(c));
        }
        Ok(None) => out.push(check(
            "golden",
            Level::Warn,
            "not built yet",
            Some("clove init".into()),
        )),
        Err(e) => out.push(check("golden", Level::Fail, format!("{e:#}"), None)),
    }
    if let Ok(actions) = c.gc(false)
        && !actions.is_empty()
    {
        out.push(check(
            "leftovers",
            Level::Warn,
            actions.join("; "),
            Some("clove gc --apply".into()),
        ));
    }
    out.push(trash(c));
    out
}

/// Mounting without sudo: an /etc/fstab line, else udisks under /run/media.
#[cfg(target_os = "linux")]
fn fstab(c: &Clove) -> Option<Check> {
    if !c.shared_volume() {
        return None;
    }
    let image = backend::btrfs::image_path(&c.layout());
    let fix = Some(format!(
        "echo '{}' | sudo tee -a /etc/fstab",
        backend::btrfs::fstab_line(&image, &c.config.clone_root)
    ));
    let recorded = c.recorded_mount();
    Some(match backend::btrfs::fstab_target(&image) {
        Some(at) if recorded.as_ref().is_none_or(|r| *r == at) => check(
            "mounting",
            Level::Ok,
            format!("/etc/fstab mounts the image at {} without sudo", at.display()),
            None,
        ),
        Some(at) => check(
            "mounting",
            Level::Warn,
            format!(
                "/etc/fstab mounts the image at {}, but its clones were made at {}; recreate them (clove rm --all, deinit, init)",
                at.display(),
                recorded.unwrap_or_default().display()
            ),
            None,
        ),
        None => match recorded {
            Some(r) if r != c.config.clone_root => check(
                "mounting",
                Level::Warn,
                format!(
                    "clones live under {} (udisks), which needs a desktop session to mount; an /etc/fstab line works over SSH too, after recreating the clones",
                    r.display()
                ),
                fix,
            ),
            _ => check(
                "mounting",
                Level::Warn,
                "no /etc/fstab line; mounting goes through udisks (desktop sessions) or sudo",
                fix,
            ),
        },
    })
}

/// On WSL, Docker Desktop sees only the mounts made under /mnt/wsl; elsewhere
/// a clone shows up in a container as an empty folder.
#[cfg(target_os = "linux")]
fn wsl(c: &Clove) -> Option<Check> {
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let docker_desktop = std::path::Path::new("/mnt/wsl/docker-desktop").exists();
    wsl_check(&kernel, docker_desktop, &c.config.clone_root)
}

#[cfg(target_os = "linux")]
fn wsl_check(kernel: &str, docker_desktop: bool, clone_root: &std::path::Path) -> Option<Check> {
    if !kernel.to_lowercase().contains("microsoft") || !docker_desktop || clone_root.starts_with("/mnt/wsl") {
        return None;
    }
    Some(check(
        "wsl",
        Level::Warn,
        format!(
            "clones under {} look empty to Docker Desktop containers, which see only mounts under /mnt/wsl",
            clone_root.display()
        ),
        Some("clove config set clone_root '/mnt/wsl/clove/{repo}', then recreate any clones (clove rm --all, deinit, init)".into()),
    ))
}

/// Clone sizes come from squota/qgroups, set up when the image is made.
#[cfg(target_os = "linux")]
fn quota(c: &Clove) -> Option<Check> {
    let rec = c.record().ok().flatten()?;
    if rec.backend != Backend::Btrfs {
        return None;
    }
    let pool = c.clone_root();
    if !backend::is_mounted(&pool) {
        return Some(check(
            "quota",
            Level::Warn,
            format!("{} isn't mounted", pool.display()),
            Some("clove mount".into()),
        ));
    }
    Some(match backend::btrfs::quota_enabled(&pool) {
        Some(true) => check("quota", Level::Ok, "btrfs quotas on; clone sizes are exact", None),
        _ => check(
            "quota",
            Level::Warn,
            "the image has no quotas (made on a kernel older than 6.7?), so clone sizes are unknown",
            None,
        ),
    })
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::path::Path;

    const WSL: &str = "6.6.87.2-microsoft-standard-WSL2\n";

    #[test]
    fn warns_on_wsl_with_docker_desktop_outside_mnt_wsl() {
        let c = wsl_check(WSL, true, Path::new("/home/me/src/app.clove")).unwrap();
        assert_eq!(c.level, Level::Warn);
        assert!(c.fix.unwrap().contains("/mnt/wsl/clove/{repo}"));
        assert!(wsl_check(WSL, true, Path::new("/mnt/wslg/app")).is_some());
    }

    #[test]
    fn quiet_under_mnt_wsl_without_docker_desktop_or_off_wsl() {
        assert!(wsl_check(WSL, true, Path::new("/mnt/wsl/clove/app")).is_none());
        assert!(wsl_check(WSL, false, Path::new("/home/me/src/app.clove")).is_none());
        assert!(wsl_check("6.8.0-49-generic\n", true, Path::new("/home/me/src/app.clove")).is_none());
    }
}
