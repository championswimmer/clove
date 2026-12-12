#!/usr/bin/env bash
# Benches released clove CLIs on a dedicated Mac over SSH (site/scripts/bench-release.mjs,
# one workload after the other) and adds the results to the site's history through a PR.
#
#   scripts/bench-mini.sh [TAG... | all]   # default: the latest release
#     --host H        SSH host of the bench user (default clove-bench)
#     --runner R      name of this machine in the history (default mac-mini)
#     --workload W    mono, small or both (default both)
#     --cycles N      timed new + rm cycles per mode (default 10)
#     --reset         start the history over (every release on this machine)
#     --no-pr         only fetch the results ($TMPDIR/clove-bench-mini)
#     --collect       fetch the results of a run that outlived this script
#
# The run continues on the bench machine if this script or the connection
# stops; --collect picks it up. It waits for a golden refresh on that machine
# to finish first, so the timings don't share the disk with one.
set -euo pipefail

host=clove-bench runner=mac-mini workload=both cycles=10 reset= pr=1 collect= tags=()
while [ $# -gt 0 ]; do
  case "$1" in
    --host) host=$2; shift ;;
    --runner) runner=$2; shift ;;
    --workload) workload=$2; shift ;;
    --cycles) cycles=$2; shift ;;
    --reset) reset=1 ;;
    --no-pr) pr= ;;
    --collect) collect=1 ;;
    -h | --help) sed -n '2,16p' "$0" | cut -c3-; exit 0 ;;
    *) tags+=("$1") ;;
  esac
  shift
done

root=$(git rev-parse --show-toplevel)
out="${TMPDIR:-/tmp}/clove-bench-mini"
repo=pierre-borckmans/clove
case "$workload" in both) workloads="mono small" ;; mono | small) workloads=$workload ;; *) echo "--workload: mono, small or both" >&2; exit 2 ;; esac

# One machine per history: numbers from two machines on one chart don't compare.
if [ -n "$pr" ] && [ -z "$reset" ]; then
  have=$(node -e 'const h=require(process.argv[1]);console.log([...new Set(Object.values(h.workloads).map(w=>w.method?.runner))].join(" "))' "$root/site/src/data/bench-history.json")
  if [ -n "$have" ] && [ "$have" != "$runner" ]; then
    echo "the history comes from $have, not $runner: rebench every release with 'all --reset', or pass --no-pr" >&2
    exit 2
  fi
fi

if [ -z "$collect" ]; then
  if [ "${tags[*]-}" = all ]; then
    tags=($(gh api "repos/$repo/tags" --paginate -q '.[].name' | grep '^v' | sort -V))
  elif [ ${#tags[@]} -eq 0 ]; then
    tags=($(gh release view -R "$repo" --json tagName -q .tagName))
  fi
  echo "benching ${#tags[@]} release(s) on $host: ${tags[*]}; $workloads; $cycles cycles"
  run=$(mktemp)
  {
    echo 'cd ~/bench && export RUNNER_TEMP=$HOME/bench/tmp'
    echo 'while pgrep -qf "clove refresh"; do echo "waiting for the golden refresh to finish"; sleep 30; done'
    for w in $workloads; do
      echo "node bench-release.mjs --tags \"\$(cat tags)\" --workload $w --cycles $cycles --out $w.json || echo $w >> failed"
    done
    echo 'echo done > status'
  } > "$run"
  printf '%s\n' "${tags[*]}" > "$run.tags"
  ssh "$host" 'rm -rf ~/bench && mkdir -p ~/bench/tmp'
  scp -q "$root/site/scripts/bench-release.mjs" "$host:bench/bench-release.mjs"
  scp -q "$run" "$host:bench/run.sh"
  scp -q "$run.tags" "$host:bench/tags"
  rm -f "$run" "$run.tags"
  ssh "$host" 'cd ~/bench && nohup sh run.sh > log 2>&1 < /dev/null &'
fi

# Follow the log until the run says it's done; Ctrl-C leaves it running.
ssh "$host" 'cd ~/bench && tail -n +1 -f log & while [ ! -f ~/bench/status ]; do sleep 5; done; sleep 1; kill $!' || true
mkdir -p "$out"
rm -f "$out"/*.json
scp -q "$host:bench/*.json" "$out/" || { echo "no results on $host" >&2; exit 1; }
failed=$(ssh "$host" 'cat ~/bench/failed 2>/dev/null' || true)
[ -n "$failed" ] && echo "failed workloads: $failed (see ~/bench/log on $host)" >&2
[ -z "$pr" ] && { echo "results in $out"; exit 0; }

read -r -a tags <<< "$(ssh "$host" 'cat ~/bench/tags')"
if [ ${#tags[@]} -eq 1 ]; then branch="bench/${tags[0]}"; what=${tags[0]}; else branch="bench/releases-$(date +%Y%m%d-%H%M)"; what="${#tags[@]} releases"; fi
title="chore(site): release bench numbers for $what"
wt=$(mktemp -d)
trap 'git -C "$root" worktree remove --force "$wt" >/dev/null 2>&1 || true' EXIT
git -C "$root" fetch -q origin main
git -C "$root" worktree add -q -B "$branch" "$wt" origin/main
cd "$wt"
node site/scripts/bench-history.mjs add "$out"/*.json --runner "$runner" ${reset:+--reset}
(cd site && npx --yes @biomejs/biome@2.6.9 format --write src/data/bench-history.json >/dev/null)
git add site/src/data/bench-history.json
if git diff --cached --quiet; then echo "history unchanged"; exit 0; fi
git commit -qm "$title"
git push -qf origin "$branch"
gh pr view "$branch" -R "$repo" --json url -q .url 2>/dev/null ||
  gh pr create -R "$repo" --base main --head "$branch" --title "$title" \
    --body "Release bench results for $what, from the dedicated bench Mac ($host)." --label no-docs
