#!/usr/bin/env bash
# Installs what the suite needs on Ubuntu 24.04 (an OrbStack machine or a CI
# runner): system packages, the language toolchains (mise), and the contenders.
# Idempotent. Run as a user with sudo.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=versions.env
. "$here/versions.env"
export DEBIAN_FRONTEND=noninteractive

sudo -E apt-get update -qq
sudo -E apt-get install -y -qq software-properties-common >/dev/null
if ! grep -rqs ondrej/php /etc/apt/sources.list.d; then
  sudo -E add-apt-repository -y ppa:ondrej/php >/dev/null
  sudo -E apt-get update -qq
fi
# Build tools, btrfs for clove, and the system libraries the repos' guides list:
# airflow (unixODBC, MySQL, graphviz, Kerberos, LDAP, xmlsec), mastodon (pq,
# icu, idn), Ruby and Erlang builds, PHP for monica.
sudo -E apt-get install -y -qq \
  build-essential git curl ca-certificates btrfs-progs pkg-config unzip xz-utils jq rsync python3-dev \
  autoconf m4 libssl-dev zlib1g-dev libyaml-dev libffi-dev libreadline-dev libncurses-dev \
  libgmp-dev libssh-dev unixodbc-dev default-libmysqlclient-dev graphviz libgraphviz-dev \
  libkrb5-dev libsasl2-dev libldap2-dev libxmlsec1-dev libpq-dev libicu-dev libidn-dev \
  "php$PHP_VERSION-cli" "php$PHP_VERSION-intl" "php$PHP_VERSION-mbstring" "php$PHP_VERSION-xml" \
  "php$PHP_VERSION-curl" "php$PHP_VERSION-zip" "php$PHP_VERSION-sqlite3" "php$PHP_VERSION-gd" \
  "php$PHP_VERSION-bcmath" "php$PHP_VERSION-gmp" >/dev/null
sudo modprobe btrfs 2>/dev/null || true

if [ "$(composer --version 2>/dev/null | awk '{print $3}')" != "$COMPOSER_VERSION" ]; then
  sudo curl -fsSL -o /usr/local/bin/composer "https://getcomposer.org/download/$COMPOSER_VERSION/composer.phar"
  sudo chmod +x /usr/local/bin/composer
fi

mkdir -p "$HOME/.local/bin"
export PATH="$HOME/.local/bin:$PATH"
command -v mise >/dev/null || curl -fsSL https://mise.run | MISE_INSTALL_PATH="$HOME/.local/bin/mise" sh
cd "$HOME"
# Erlang and Ruby compile from source here, once.
mise use -g -y "node@$NODE_VERSION" "ruby@$RUBY_VERSION" "erlang@$ERLANG_VERSION" "elixir@$ELIXIR_VERSION" \
  "go@$GO_VERSION" "java@$JAVA_VERSION" "dotnet@$DOTNET_VERSION" "bun@$BUN_VERSION" "uv@$UV_VERSION"
eval "$(mise env -s bash)"
corepack enable --install-directory "$HOME/.local/bin"
uv tool install -q "poetry==$POETRY_VERSION"

mix local.hex --force --if-missing >/dev/null
mix local.rebar --force --if-missing >/dev/null

command -v rustup >/dev/null || curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"

"$here/contenders.sh"
