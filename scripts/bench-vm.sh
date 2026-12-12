#!/usr/bin/env bash
# Sets up the Linux VM the release benchmarks run in, on the bench Mac, as the
# bench user: Lima in ~/.local, an Ubuntu 24.04 VM on Apple's hypervisor (vz)
# with git, btrfs-progs, node and uv. Safe to rerun: it installs what's
# missing and leaves the VM running. scripts/bench-mini.sh runs it.
#
#   bench-vm.sh [NAME]        # default clove-bench
#
# Plain mode: no host folder mounted (the VM's disk is its own ext4, the
# bench never touches the Mac's files), no containerd running beside it.
set -euo pipefail

name=${1:-clove-bench}
lima=2.3.1 node=24.12.0 uv=0.13.15
cpus=12 memory=24 disk=100

export PATH="$HOME/.local/bin:$PATH"
if ! limactl --version 2>/dev/null | grep -q " $lima\$"; then
  echo "installing Lima $lima in ~/.local"
  curl -fsSL "https://github.com/lima-vm/lima/releases/download/v$lima/lima-$lima-Darwin-arm64.tar.gz" |
    tar xz -C "$HOME/.local"
fi

status=$(limactl list --format '{{.Status}}' "$name" 2>/dev/null || true)
if [ -z "$status" ]; then
  echo "creating the $name VM: $cpus CPUs, $memory GiB, $disk GiB disk"
  limactl create --log-level warn --tty=false --name "$name" --vm-type vz --plain \
    --cpus "$cpus" --memory "$memory" --disk "$disk" template:ubuntu-24.04
fi
[ "$status" = Running ] || limactl start --log-level warn --tty=false "$name"

limactl shell "$name" bash -s "$node" "$uv" <<'EOF'
set -euo pipefail
node=$1 uv=$2
if ! dpkg -s git btrfs-progs curl >/dev/null 2>&1; then
  sudo apt-get update -q
  sudo DEBIAN_FRONTEND=noninteractive apt-get install -yq git btrfs-progs curl
fi
grep -qw btrfs /proc/filesystems || sudo modprobe btrfs
mkdir -p ~/.local/bin
if [ "$(~/.local/node/bin/node --version 2>/dev/null)" != "v$node" ]; then
  rm -rf ~/.local/node
  mkdir -p ~/.local/node
  curl -fsSL "https://nodejs.org/dist/v$node/node-v$node-linux-arm64.tar.xz" |
    tar xJ -C ~/.local/node --strip-components 1
fi
if ! ~/.local/bin/uv --version 2>/dev/null | grep -q "^uv $uv "; then
  curl -fsSL "https://github.com/astral-sh/uv/releases/download/$uv/uv-aarch64-unknown-linux-gnu.tar.gz" |
    tar xz -C ~/.local/bin --strip-components 1
fi
echo "VM ready: $(. /etc/os-release && echo "$PRETTY_NAME"), kernel $(uname -r), $(nproc) CPUs," \
  "git $(git --version | cut -d' ' -f3), node $(~/.local/node/bin/node --version), $(~/.local/bin/uv --version | cut -d' ' -f1-2)"
EOF
