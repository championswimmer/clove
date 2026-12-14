//! Installs clove on another machine over ssh: the release binary for its
//! system, checked against the release's checksums, into `~/.local/bin`.
//! Nothing needs root; system packages (btrfs-progs) are `clove doctor`'s
//! to point out.

use anyhow::{Context, Result, bail};
use clove_core::machines::{self, Machine};
use std::io::Write;
use std::process::Stdio;

const SCRIPT: &str = r#"set -eu
repo=pierre-borckmans/clove
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64|Linux-amd64) t=x86_64-unknown-linux-gnu ;;
  Linux-aarch64|Linux-arm64) t=aarch64-unknown-linux-gnu ;;
  Darwin-arm64) t=aarch64-apple-darwin ;;
  Darwin-x86_64) t=x86_64-apple-darwin ;;
  *) echo "clove has no build for $(uname -s) $(uname -m)" >&2; exit 1 ;;
esac
get() {
  if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then wget -qO "$2" "$1"
  else echo "neither curl nor wget is installed" >&2; exit 1; fi
}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
v="${CLOVE_VERSION:-}"
if [ -z "$v" ]; then
  get "https://api.github.com/repos/$repo/releases/latest" "$tmp/latest"
  v=$(sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' "$tmp/latest" | head -n 1)
fi
[ -n "$v" ] || { echo "couldn't find clove's latest release" >&2; exit 1; }
name="clove-$v-$t"
get "https://github.com/$repo/releases/download/$v/$name.tar.gz" "$tmp/clove.tgz"
get "https://github.com/$repo/releases/download/$v/checksums.txt" "$tmp/sums"
want=$(grep " $name.tar.gz\$" "$tmp/sums" | cut -d' ' -f1)
have=$( (sha256sum "$tmp/clove.tgz" 2>/dev/null || shasum -a 256 "$tmp/clove.tgz") | cut -d' ' -f1)
if [ -z "$want" ] || [ "$want" != "$have" ]; then echo "checksum mismatch for $name" >&2; exit 1; fi
tar -xzf "$tmp/clove.tgz" -C "$tmp"
mkdir -p "$HOME/.local/bin"
cp "$tmp/$name/clove" "$HOME/.local/bin/clove.new"
chmod 755 "$HOME/.local/bin/clove.new"
mv -f "$HOME/.local/bin/clove.new" "$HOME/.local/bin/clove"
"$HOME/.local/bin/clove" --version >&2
echo "$HOME/.local/bin/clove"
"#;

/// What [`install`] did.
#[derive(Debug, serde::Serialize)]
pub struct Installed {
    pub machine: Machine,
    /// The binary's path there; saved as the machine's `clove`.
    pub path: String,
    /// `clove --version` there.
    pub version: String,
}

/// Installs `version` (a tag like `v0.1.37`; None: the latest release) on
/// the machine and saves its path, so the login shell's PATH doesn't matter.
pub fn install(name: &str, version: Option<&str>) -> Result<Installed> {
    let mut m = machines::get(name)?;
    let remote = match version {
        Some(v) => format!("CLOVE_VERSION={} sh -s", machines::sh_quote(v)),
        None => "sh -s".to_string(),
    };
    let mut child = m
        .ssh_shell(&remote, false)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("run ssh")?;
    child
        .stdin
        .take()
        .context("ssh stdin")?
        .write_all(SCRIPT.as_bytes())?;
    let out = child.wait_with_output()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        let why = stderr
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("ssh failed");
        bail!("couldn't install clove on {name}: {why}");
    }
    let path = stdout
        .lines()
        .rev()
        .find(|l| l.starts_with('/'))
        .context("the install printed no path")?
        .trim()
        .to_string();
    let version = stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("clove "))
        .unwrap_or("")
        .trim()
        .to_string();
    m.clove = Some(path.clone());
    machines::add(m.clone())?;
    Ok(Installed {
        machine: m,
        path,
        version,
    })
}

/// Whether a failed connection means clove is missing there, which
/// [`install`] fixes.
pub fn missing(error: &str) -> bool {
    ["command not found", "not found: clove", "No such file"]
        .iter()
        .any(|s| error.contains(s))
}
