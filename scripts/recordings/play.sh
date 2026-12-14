#!/usr/bin/env bash
# Plays one demo clip: builds a throwaway repo off camera, then types and runs
# the clip's commands. Usage: play.sh new|checkpoint|trash|ls
# It mounts btrfs images, so it runs in CI (recordings.yml), not on a laptop.
set -euo pipefail

clip=${1:?usage: play.sh new|checkpoint|trash|ls}
here=$(cd "$(dirname "$0")" && pwd)
clove_bin=${CLOVE_BIN:-$here/../../target/release/clove}
root=${DEMO_ROOT:-/tmp/clove-demo}

if [ "$(uname)" != Linux ]; then
  echo "play.sh records on Linux (btrfs); run the recordings workflow instead" >&2
  exit 1
fi

rm -rf "$root"
mkdir -p "$root/home/bin" "$root/home/code"
ln -s "$(realpath "$clove_bin")" "$root/home/bin/clove"
export HOME=$root/home TERM=${TERM:-xterm-256color}
export CLOVE_HOME=$HOME/.clove
export XDG_CONFIG_HOME=$HOME/.config XDG_DATA_HOME=$HOME/.local/share
export XDG_STATE_HOME=$HOME/.local/state XDG_CACHE_HOME=$HOME/.cache
export PATH=$HOME/bin:$PATH SHELL=/bin/bash GIT_CONFIG_NOSYSTEM=1
export CLOVE_NO_SERVICE=1 CLOVE_NO_UPDATE_CHECK=1 CLOVE_NO_AUTO_REFRESH=1
export npm_config_fund=false npm_config_audit=false npm_config_update_notifier=false
printf '[user]\n\tname = Demo\n\temail = demo@example.com\n[init]\n\tdefaultBranch = main\n' >"$HOME/.gitconfig"

log=$root/prep.log
repo=$HOME/code/acme-web

seed_repo() {
  git init -q --bare "$root/origin/acme-web.git"
  git clone -q "$root/origin/acme-web.git" "$root/seed"
  cd "$root/seed"
  mkdir -p src
  cat >package.json <<'EOF'
{
  "name": "acme-web",
  "private": true,
  "scripts": { "test": "node test.js", "dev": "node src/server.js" },
  "dependencies": { "express": "4.21.2", "picocolors": "1.1.1", "zod": "3.24.1" }
}
EOF
  cat >src/server.js <<'EOF'
const express = require("express");
const app = express();
app.get("/", (_req, res) => res.send("acme"));
app.listen(3000 + Number(process.env.CLOVE_PORT_OFFSET || 0));
EOF
  cat >src/login.js <<'EOF'
const { z } = require("zod");
exports.Login = z.object({ email: z.string().email(), password: z.string().min(8) });
EOF
  cat >test.js <<'EOF'
const pc = require("picocolors");
const { Login } = require("./src/login");
const ok = Login.safeParse({ email: "a@b.co", password: "hunter22" }).success;
console.log(ok ? pc.green("✓ 4 tests passed") : pc.red("✗ login"));
EOF
  printf 'node_modules/\n' >.gitignore
  npm install --package-lock-only --silent
  git add -A && git commit -qm "Initial commit" && git push -q origin main
  git clone -q "$root/origin/acme-web.git" "$repo"
  cd "$repo"
  clove init --yes
}

# Commits a change in a clone, so it has work of its own.
work() {
  local clone=$1 file=$2 msg=$3
  local dir=$HOME/code/acme-web.clove/$clone/acme-web
  echo "// $msg" >>"$dir/$file"
  git -C "$dir" commit -qam "$msg"
}

prep() {
  case $clip in
    new) ;;
    checkpoint)
      clove new feat/login --no-cd
      work feat-login src/login.js "Validate the login form" ;;
    trash)
      clove new feat/login --no-cd
      work feat-login src/login.js "Validate the login form" ;;
    ls)
      clove new feat/login --no-cd
      work feat-login src/login.js "Validate the login form"
      echo "// wip" >>"$HOME/code/acme-web.clove/feat-login/acme-web/src/server.js"
      clove new fix/nav --no-cd
      work fix-nav src/server.js "Fix the nav overflow"
      work fix-nav test.js "Cover the nav"
      clove new try/zod-4 --no-cd
      (clove run feat-login -- node src/server.js >/dev/null 2>&1 &)
      sleep 2 ;;
  esac
}

{ seed_repo && prep; } >"$log" 2>&1 || { cat "$log" >&2; exit 1; }
stty size >>"$log" 2>&1 || true
cd "$repo"
eval "$(clove shell-init bash)"

prompt() { printf '\e[34m%s\e[0m \e[2m$\e[0m ' "${PWD/#$HOME/\~}"; }
type_out() {
  local s=$1 i
  for ((i = 0; i < ${#s}; i++)); do printf '%s' "${s:i:1}"; sleep 0.04; done
}
# run <command> [seconds to hold the output]
# The next prompt prints as soon as the command ends; the hold comes after it.
run() {
  sleep 0.4
  type_out "$1"; sleep 0.4; printf '\n'
  eval "$1" || true
  cd "$PWD" 2>/dev/null || true
  __clove_env
  prompt
  sleep "${2:-2}"
}
finish() {
  # vhs waits for this concealed marker to end the clip.
  if [ -n "${DEMO_MARK:-}" ]; then printf '\e7\e[95G\e[8m#end\e[28m\e8'; sleep 60; fi
  sleep 2
}

printf '\e[H\e[2J\e[3J'
prompt
sleep 1
case $clip in
  new)
    run "clove new feat/login" 3.5
    run "npm test" 1.5 ;;
  checkpoint)
    run "clove checkpoint feat-login" 1.5
    run "clove run feat-login -- rm -rf src" 0.3
    run "clove run feat-login -- ls" 1.5
    run "clove rewind feat-login" 2
    run "clove run feat-login -- ls src" 1 ;;
  trash)
    run "clove rm feat-login" 2
    run "clove trash" 2
    run "clove restore feat-login" 1.5
    run "clove ls" 1 ;;
  ls)
    run "clove ls" 3
    run "clove ps --all" 1.5 ;;
  *) echo "unknown clip: $clip" >&2; exit 1 ;;
esac
finish
