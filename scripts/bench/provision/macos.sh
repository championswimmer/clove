#!/usr/bin/env bash
# Installs what the suite needs on macOS (a tart VM or a CI runner): Homebrew
# packages, the language toolchains (mise), and the contenders. Idempotent.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=versions.env
. "$here/versions.env"
export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1 HOMEBREW_NO_ENV_HINTS=1

command -v brew >/dev/null || { echo "needs Homebrew" >&2; exit 1; }
# System libraries the repos' guides list: airflow (unixODBC, MySQL client,
# graphviz, librdkafka), mastodon (libpq, icu4c, libidn), PHP for monica.
brew install -q git rsync pkgconf unixodbc mysql-client graphviz librdkafka libpq icu4c libidn libyaml gmp \
  "php@$PHP_VERSION" >/dev/null
brew link -q --force --overwrite "php@$PHP_VERSION" >/dev/null 2>&1 || true
# gtr refuses to run while a git config directory is group- or world-writable,
# as Homebrew's etc is on CI runners and tart images.
etc="$(brew --prefix)/etc"
chmod go-w "$etc" 2>/dev/null || sudo chmod go-w "$etc"

mkdir -p "$HOME/.local/bin"
export PATH="$HOME/.local/bin:$PATH"
if [ "$(composer --version 2>/dev/null | awk '{print $3}')" != "$COMPOSER_VERSION" ]; then
  curl -fsSL -o "$HOME/.local/bin/composer" "https://getcomposer.org/download/$COMPOSER_VERSION/composer.phar"
  chmod +x "$HOME/.local/bin/composer"
fi

command -v mise >/dev/null || curl -fsSL https://mise.run | MISE_INSTALL_PATH="$HOME/.local/bin/mise" sh
cd "$HOME"
mise use -g -y "node@$NODE_VERSION" "ruby@$RUBY_VERSION" "erlang@$ERLANG_VERSION" "elixir@$ELIXIR_VERSION" \
  "go@$GO_VERSION" "java@$JAVA_VERSION" "dotnet@$DOTNET_VERSION" "bun@$BUN_VERSION" "uv@$UV_VERSION" "python@$PYTHON_VERSION"
eval "$(mise env -s bash)"
corepack enable --install-directory "$HOME/.local/bin"
uv tool install -q "poetry==$POETRY_VERSION"

mix local.hex --force --if-missing >/dev/null
mix local.rebar --force --if-missing >/dev/null

command -v rustup >/dev/null || curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"

"$here/contenders.sh"
