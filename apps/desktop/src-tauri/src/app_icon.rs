//! The installed apps' own icons, for the title bar's editor and terminal
//! pickers: a small image as a data URL, or None (the UI then keeps its
//! glyph). macOS converts the bundle's .icns with `sips`, cached by the
//! icon's mtime; Linux takes the .desktop file's icon from the icon theme.

use clove_core::open_with::{APPS, locate};
use clove_core::util::data_url;
use std::path::{Path, PathBuf};

/// The icon of app `id` (an [`APPS`] id), or None when it can't be found.
pub fn icon(id: &str, cache: &Path) -> Option<String> {
    let app = APPS.iter().find(|a| a.id == id)?;
    if cfg!(target_os = "macos") {
        mac_icon(&locate(app)?, cache)
    } else {
        linux_icon(app.linux)
    }
}

fn mac_icon(app: &Path, cache: &Path) -> Option<String> {
    let bundle = app.file_stem()?.to_string_lossy();
    let icns = bundle_icns(app)?;
    let mtime = std::fs::metadata(&icns)
        .and_then(|m| m.modified())
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let png = cache.join(format!("{bundle}-{mtime}.png"));
    if !png.exists() {
        std::fs::create_dir_all(cache).ok()?;
        let ok = clove_core::util::command("sips")
            .args(["-s", "format", "png", "-Z", "64"])
            .arg(&icns)
            .arg("--out")
            .arg(&png)
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok {
            return None;
        }
    }
    Some(data_url("image/png", &std::fs::read(png).ok()?))
}

/// The bundle's .icns, from its Info.plist. Apps that only ship an
/// Assets.car have none.
fn bundle_icns(app: &Path) -> Option<PathBuf> {
    let plist = app.join("Contents/Info.plist");
    let resources = app.join("Contents/Resources");
    ["CFBundleIconFile", "CFBundleIconName"]
        .iter()
        .filter_map(|key| plist_string(&plist, key))
        .map(|name| resources.join(icns_name(&name)))
        .find(|p| p.exists())
}

fn plist_string(plist: &Path, key: &str) -> Option<String> {
    let out = clove_core::util::command("plutil")
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(plist)
        .output()
        .ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !s.is_empty()).then_some(s)
}

/// Info.plist may name the icon with or without its extension.
fn icns_name(name: &str) -> String {
    if name.ends_with(".icns") {
        name.to_string()
    } else {
        format!("{name}.icns")
    }
}

fn linux_icon(bins: &[&str]) -> Option<String> {
    let home = clove_core::util::home();
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let dirs = data_dirs(
        &home,
        var("XDG_DATA_HOME"),
        std::env::var("XDG_DATA_DIRS").ok(),
        var("APPDIR"),
    );
    let file = find_icon(&dirs, &home.join(".icons"), bins)?;
    let mime = if file.extension().is_some_and(|x| x == "svg") {
        "image/svg+xml"
    } else {
        "image/png"
    };
    Some(data_url(mime, &std::fs::read(file).ok()?))
}

/// The XDG data dirs, plus Snap's and Flatpak's export dirs, which some
/// sessions leave out. An AppImage puts its own dirs in XDG_DATA_DIRS; they
/// hold clove's entry, not the editors'.
fn data_dirs(
    home: &Path,
    data_home: Option<PathBuf>,
    data_dirs: Option<String>,
    appdir: Option<PathBuf>,
) -> Vec<PathBuf> {
    let data_home = data_home
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"));
    let system = data_dirs
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let extra = [
        PathBuf::from("/var/lib/snapd/desktop"),
        PathBuf::from("/var/lib/flatpak/exports/share"),
        home.join(".local/share/flatpak/exports/share"),
        PathBuf::from("/usr/share"),
    ];
    let mut out: Vec<PathBuf> = Vec::new();
    let all = std::iter::once(data_home)
        .chain(system.split(':').map(PathBuf::from).filter(|p| p.is_absolute()))
        .chain(extra);
    for d in all {
        let inside_appimage = appdir.as_ref().is_some_and(|a| d.starts_with(a));
        if !inside_appimage && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// The icon file of the first .desktop entry in `dirs` that runs one of `bins`.
fn find_icon(dirs: &[PathBuf], user_icons: &Path, bins: &[&str]) -> Option<PathBuf> {
    dirs.iter()
        .filter_map(|d| std::fs::read_dir(d.join("applications")).ok())
        .flat_map(|rd| {
            let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            files.sort();
            files
        })
        .filter(|p| p.extension().is_some_and(|x| x == "desktop"))
        .find_map(|p| {
            let stem = p.file_stem()?.to_str()?.to_string();
            let icon = desktop_icon(&std::fs::read_to_string(&p).ok()?, &stem, bins)?;
            resolve_icon(dirs, user_icons, &icon)
        })
}

fn resolve_icon(dirs: &[PathBuf], user_icons: &Path, icon: &str) -> Option<PathBuf> {
    if Path::new(icon).is_absolute() {
        return Some(PathBuf::from(icon)).filter(|p| p.is_file());
    }
    let name = ["png", "svg", "xpm"]
        .iter()
        .find_map(|x| icon.strip_suffix(&format!(".{x}")))
        .unwrap_or(icon);
    let roots: Vec<PathBuf> = std::iter::once(user_icons.to_path_buf())
        .chain(dirs.iter().map(|d| d.join("icons")))
        .collect();
    theme_icon(&roots, name).or_else(|| {
        dirs.iter()
            .flat_map(|d| ["png", "svg"].map(|x| d.join(format!("pixmaps/{name}.{x}"))))
            .find(|p| p.is_file())
    })
}

/// The `Icon=` of a .desktop entry (file stem `stem`) whose `Exec=` or
/// `TryExec=` runs one of `bins`, with Snap's `${SNAP}` expanded.
fn desktop_icon(text: &str, stem: &str, bins: &[&str]) -> Option<String> {
    let main = text.split("\n[").next().unwrap_or(text);
    let field = |key: &str| {
        main.lines()
            .find_map(|l| l.strip_prefix(key)?.trim_start().strip_prefix('='))
            .map(str::trim)
    };
    let exec = exec_words(field("Exec").unwrap_or_default());
    let try_exec = field("TryExec").map(|t| vec![t.to_string()]);
    let programs = exec_programs(&exec)
        .into_iter()
        .chain(try_exec.as_deref().map(exec_programs).unwrap_or_default());
    let mut names = programs.flat_map(|p| {
        let base = p.rsplit('/').next().unwrap_or(&p).to_string();
        let short = base.strip_suffix(".sh").map(str::to_string);
        std::iter::once(base).chain(short)
    });
    if !names.any(|n| bins.contains(&n.as_str())) {
        return None;
    }
    let icon = field("Icon").filter(|i| !i.is_empty())?;
    if !icon.contains("$SNAP") && !icon.contains("${SNAP}") {
        return Some(icon.to_string());
    }
    let snap = match stem.split_once('_') {
        Some((name, _)) => name.to_string(),
        None => exec_program(&exec)?
            .strip_prefix("/snap/bin/")?
            .split('.')
            .next()?
            .to_string(),
    };
    let root = format!("/snap/{snap}/current");
    Some(icon.replace("${SNAP}", &root).replace("$SNAP", &root))
}

/// An `Exec=` line split into words, double quotes and their escapes undone.
fn exec_words(exec: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_with(String::new);
            }
            '\\' if quoted => word.get_or_insert_with(String::new).extend(chars.next()),
            c if c.is_whitespace() && !quoted => words.extend(word.take()),
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    words.extend(word);
    words
}

/// The command an `Exec=` runs, past `env` and its `VAR=value`s.
fn exec_program(words: &[String]) -> Option<&str> {
    let mut rest = words.iter().map(String::as_str);
    let mut first = rest.next()?;
    if first == "env" || first.ends_with("/env") {
        first = rest.find(|w| !w.starts_with('-') && !w.contains('='))?;
    }
    Some(first)
}

/// The programs an `Exec=` may stand for: its command, and for `flatpak
/// run` the `--command=` and the app id's last part (`com.visualstudio.code`
/// runs `code`).
fn exec_programs(words: &[String]) -> Vec<String> {
    let Some(program) = exec_program(words) else {
        return Vec::new();
    };
    let mut out = vec![program.to_string()];
    if program.rsplit('/').next() == Some("flatpak") {
        let args = words.iter().skip_while(|w| *w != "run").skip(1);
        for a in args {
            if let Some(cmd) = a.strip_prefix("--command=") {
                out.push(cmd.to_string());
            } else if !a.starts_with('-') {
                out.extend(a.rsplit('.').next().map(str::to_lowercase));
                break;
            }
        }
    }
    out
}

/// `name` in the hicolor theme under `roots`, the size nearest 64px first.
fn theme_icon(roots: &[PathBuf], name: &str) -> Option<PathBuf> {
    roots
        .iter()
        .enumerate()
        .filter_map(|(i, r)| std::fs::read_dir(r.join("hicolor")).ok().map(|rd| (i, rd)))
        .flat_map(|(i, rd)| {
            rd.flatten().flat_map(move |e| {
                let rank = size_rank(&e.file_name().to_string_lossy());
                let dir = e.path().join("apps");
                ["png", "svg"].map(|x| (rank, i, dir.join(format!("{name}.{x}"))))
            })
        })
        .filter(|(rank, _, p)| rank.is_some() && p.is_file())
        .min_by_key(|(rank, i, p)| (*rank, *i, p.clone()))
        .map(|(_, _, p)| p)
}

/// How far a hicolor size dir (`48x48`, `64x64@2`, `scalable`) is from
/// 64px, larger first on a tie; None for what isn't a size.
fn size_rank(dir: &str) -> Option<(u32, std::cmp::Reverse<u32>)> {
    if dir == "scalable" {
        return Some((64, std::cmp::Reverse(128)));
    }
    let (size, scale) = dir.split_once('@').unwrap_or((dir, "1"));
    let (w, h) = size.split_once('x')?;
    let px = w.parse::<u32>().ok()? * scale.parse::<u32>().ok()?;
    h.parse::<u32>().ok()?;
    Some((px.abs_diff(64), std::cmp::Reverse(px)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icns_name_adds_the_extension_once() {
        assert_eq!(icns_name("Code"), "Code.icns");
        assert_eq!(icns_name("Code.icns"), "Code.icns");
    }

    #[test]
    fn bundle_icns_reads_info_plist() {
        if !cfg!(target_os = "macos") {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Fake.app");
        std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleIconFile</key><string>Fake</string></dict></plist>"#,
        )
        .unwrap();
        assert_eq!(bundle_icns(&app), None, "no .icns yet");
        std::fs::write(app.join("Contents/Resources/Fake.icns"), b"").unwrap();
        assert_eq!(bundle_icns(&app), Some(app.join("Contents/Resources/Fake.icns")));
    }

    #[test]
    fn desktop_icon_matches_exec() {
        let text = "[Desktop Entry]\nName=Code\nExec=/usr/share/code/code --unity-launch %F\nIcon=vscode\n\n[Desktop Action new-window]\nExec=other\nIcon=nope\n";
        assert_eq!(desktop_icon(text, "code", &["code"]).as_deref(), Some("vscode"));
        assert_eq!(desktop_icon(text, "code", &["zed"]), None);
    }

    #[test]
    fn desktop_icon_matches_snap_env_exec_and_expands_snap() {
        let text = "[Desktop Entry]\nExec=env BAMF_DESKTOP_FILE_HINT=/var/lib/snapd/desktop/applications/code_code.desktop /snap/bin/code --force-user-env %F\nIcon=${SNAP}/meta/gui/vscode.png\n";
        assert_eq!(
            desktop_icon(text, "code_code", &["code"]).as_deref(),
            Some("/snap/code/current/meta/gui/vscode.png")
        );
        assert_eq!(
            desktop_icon(text, "vscode", &["code"]).as_deref(),
            Some("/snap/code/current/meta/gui/vscode.png"),
            "snap name from Exec when the file name has none"
        );
    }

    #[test]
    fn desktop_icon_matches_quoted_toolbox_exec() {
        let text = "[Desktop Entry]\nExec=\"/home/u/.local/share/JetBrains/Toolbox/apps/intellij-idea-ultimate/bin/idea\" %u\nIcon=/home/u/.local/share/JetBrains/Toolbox/apps/intellij-idea-ultimate/bin/idea.svg\n";
        let bins = ["idea", "intellij-idea-ultimate"];
        assert!(desktop_icon(text, "jetbrains-idea", &bins).is_some());
        let sh = "[Desktop Entry]\nExec=\"/opt/idea IU/bin/idea.sh\" %f\nIcon=idea\n";
        assert_eq!(desktop_icon(sh, "jetbrains-idea", &bins).as_deref(), Some("idea"));
        assert_eq!(exec_words("\"/opt/a \\\"b\\\"/x\" %u"), ["/opt/a \"b\"/x", "%u"]);
    }

    #[test]
    fn desktop_icon_matches_flatpak_and_try_exec() {
        let text = "[Desktop Entry]\nExec=/usr/bin/flatpak run --branch=stable --arch=x86_64 --file-forwarding com.visualstudio.code @@ %F @@\nIcon=com.visualstudio.code\n";
        assert_eq!(
            desktop_icon(text, "com.visualstudio.code", &["code"]).as_deref(),
            Some("com.visualstudio.code")
        );
        assert_eq!(desktop_icon(text, "com.visualstudio.code", &["zed"]), None);
        let cmd = "[Desktop Entry]\nExec=flatpak run --command=zeditor dev.zed.Zed\nIcon=dev.zed.Zed\n";
        assert!(desktop_icon(cmd, "dev.zed.Zed", &["zeditor"]).is_some());
        let try_exec =
            "[Desktop Entry]\nTryExec=/usr/bin/subl\nExec=/opt/sublime_text/launcher %F\nIcon=sublime-text\n";
        assert!(desktop_icon(try_exec, "sublime_text", &["subl"]).is_some());
    }

    #[test]
    fn theme_icon_prefers_64px() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("icons");
        for s in ["48x48", "64x64"] {
            let p = d.join(format!("hicolor/{s}/apps"));
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("zed.png"), b"").unwrap();
        }
        assert_eq!(
            theme_icon(std::slice::from_ref(&d), "zed"),
            Some(d.join("hicolor/64x64/apps/zed.png"))
        );
        assert_eq!(theme_icon(&[d], "nope"), None);
    }

    #[test]
    fn theme_icon_takes_the_nearest_odd_size() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("icons");
        for s in ["16x16", "72x72", "512x512"] {
            let p = d.join(format!("hicolor/{s}/apps"));
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("cursor.png"), b"").unwrap();
        }
        assert_eq!(
            theme_icon(std::slice::from_ref(&d), "cursor"),
            Some(d.join("hicolor/72x72/apps/cursor.png"))
        );
    }

    #[test]
    fn find_icon_resolves_snap_and_flatpak_entries() {
        let dir = tempfile::tempdir().unwrap();
        let snapd = dir.path().join("snapd");
        let flatpak = dir.path().join("flatpak");
        let apps = snapd.join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        let snap_icon = dir.path().join("snap/zed/current/meta/gui/zed.png");
        std::fs::create_dir_all(snap_icon.parent().unwrap()).unwrap();
        std::fs::write(&snap_icon, b"").unwrap();
        std::fs::write(
            apps.join("zed_zed.desktop"),
            format!(
                "[Desktop Entry]\nExec=env A=1 /snap/bin/zed %U\nIcon={}\n",
                snap_icon.display()
            ),
        )
        .unwrap();
        let apps = flatpak.join("applications");
        let icons = flatpak.join("icons/hicolor/128x128/apps");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(icons.join("com.visualstudio.code.png"), b"").unwrap();
        std::fs::write(
            apps.join("com.visualstudio.code.desktop"),
            "[Desktop Entry]\nExec=/usr/bin/flatpak run com.visualstudio.code %F\nIcon=com.visualstudio.code.png\n",
        )
        .unwrap();
        let dirs = [snapd, flatpak];
        let none = dir.path().join("no-icons");
        assert_eq!(find_icon(&dirs, &none, &["zed"]), Some(snap_icon));
        assert_eq!(
            find_icon(&dirs, &none, &["code"]),
            Some(icons.join("com.visualstudio.code.png"))
        );
        assert_eq!(find_icon(&dirs, &none, &["cursor"]), None);
    }

    #[test]
    fn data_dirs_follow_xdg_and_skip_the_appimage() {
        let home = Path::new("/home/u");
        let dirs = data_dirs(
            home,
            None,
            Some("/tmp/.mount_clove/usr/share:/usr/share:/usr/local/share".into()),
            Some(PathBuf::from("/tmp/.mount_clove")),
        );
        let want: Vec<PathBuf> = [
            "/home/u/.local/share",
            "/usr/share",
            "/usr/local/share",
            "/var/lib/snapd/desktop",
            "/var/lib/flatpak/exports/share",
            "/home/u/.local/share/flatpak/exports/share",
        ]
        .map(PathBuf::from)
        .into();
        assert_eq!(dirs, want);
        let dirs = data_dirs(home, Some("/data".into()), Some(String::new()), None);
        assert_eq!(
            dirs[..3],
            ["/data", "/usr/local/share", "/usr/share"].map(PathBuf::from)
        );
    }
}
