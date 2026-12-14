//! The installed apps' own icons, for the title bar's editor and terminal
//! pickers: a small image as a data URL, or None (the UI then keeps its
//! glyph). macOS converts the bundle's .icns with `sips`, cached by the
//! icon's mtime; Linux takes the .desktop file's icon from the icon theme.

use clove_core::open_with::{APPS, locate};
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
        let ok = std::process::Command::new("sips")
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
    let out = std::process::Command::new("plutil")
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
    let data_dirs = [home.join(".local/share"), PathBuf::from("/usr/share")];
    let entry = data_dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d.join("applications")).ok())
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "desktop"))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .find_map(|text| desktop_icon(&text, bins))?;
    let file = if Path::new(&entry).is_absolute() {
        Some(PathBuf::from(&entry)).filter(|p| p.exists())
    } else {
        theme_icon(&data_dirs, &entry)
    }?;
    let mime = if file.extension().is_some_and(|x| x == "svg") {
        "image/svg+xml"
    } else {
        "image/png"
    };
    Some(data_url(mime, &std::fs::read(file).ok()?))
}

/// The `Icon=` of a .desktop entry whose `Exec=` runs one of `bins`.
fn desktop_icon(text: &str, bins: &[&str]) -> Option<String> {
    let main = text.split("\n[").next().unwrap_or(text);
    let field = |key: &str| {
        main.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .map(str::trim)
    };
    let exec = field("Exec")?.split_whitespace().next()?;
    let name = Path::new(exec).file_name()?.to_str()?;
    bins.contains(&name)
        .then(|| field("Icon"))
        .flatten()
        .map(str::to_string)
}

/// `name` in the hicolor theme, nearest to 64px first, then pixmaps.
fn theme_icon(data_dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    const SIZES: [&str; 6] = ["64x64", "128x128", "48x48", "256x256", "scalable", "512x512"];
    data_dirs
        .iter()
        .flat_map(|d| {
            SIZES
                .iter()
                .flat_map(move |s| {
                    ["png", "svg"].map(|x| d.join(format!("icons/hicolor/{s}/apps/{name}.{x}")))
                })
                .chain(["png", "svg"].map(|x| d.join(format!("pixmaps/{name}.{x}"))))
        })
        .find(|p| p.exists())
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64(bytes))
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() {
                T[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_pads() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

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
        assert_eq!(desktop_icon(text, &["code"]).as_deref(), Some("vscode"));
        assert_eq!(desktop_icon(text, &["zed"]), None);
    }

    #[test]
    fn theme_icon_prefers_64px() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().to_path_buf();
        for s in ["48x48", "64x64"] {
            let p = d.join(format!("icons/hicolor/{s}/apps"));
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("zed.png"), b"").unwrap();
        }
        assert_eq!(
            theme_icon(std::slice::from_ref(&d), "zed"),
            Some(d.join("icons/hicolor/64x64/apps/zed.png"))
        );
        assert_eq!(theme_icon(&[d], "nope"), None);
    }
}
