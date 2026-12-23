#!/bin/bash
# train.sh [--no-pr-ci] <pr> <pr> ...: build a merge train (approved PRs merged together onto main), push it as a
# `train-<mmdd-hhmm>` branch and start the gate on it (workflow_dispatch of ci: everything on
# Linux; on Windows and macOS everything when the train touches an OS layer, else the OS-sensitive
# subset and the tests the train changes, crates/xtask/src/os_subset.rs).
# Land it with train-land.sh once green; trains.sh watches several and does that for you.
#
# Each PR's head must have a passing `ci` check of its own (the pull request's checks, started by
# the label `ci:approved` at approval): a train is the whole gate on Linux, and a change whose
# own checks never ran (on 2026-12-07 five trains failed on breaks the PRs' checks select) costs
# every other PR in it a rerun. `--no-pr-ci` skips this, for emergencies only, and says so.
#
# The merged tree must pass scripts/tree-check.sh (file sizes, FORMAT numbers), or nothing is pushed.
#
# State: $VELT_TRAINS_DIR (default ~/.velt-trains) gets <name>.txt with `branch`, `base`, one
# "<pr> <head sha>" line per PR, and `run <id>`.
# Where the merge is built: in a temporary worktree of this repository, or, with
# VELT_TRAIN_SSH="<ssh args> user@host" (and VELT_TRAIN_REMOTE_REPO, default ~/velt/main), on that
# machine (useful where checking out the tree is slow, e.g. Windows).
set -euo pipefail
repo=velt-lang/velt
dir=${VELT_TRAINS_DIR:-$HOME/.velt-trains}; mkdir -p "$dir"
name="train-$(date -u +%m%d-%H%M)"
no_pr_ci=false
prs=()
for a in "$@"; do
  case "$a" in --no-pr-ci) no_pr_ci=true ;; *) prs+=("$a") ;; esac
done
if $no_pr_ci; then
  echo "!!! --no-pr-ci: the PRs' own 'ci' checks are NOT required; this train is their first CI !!!"
fi
heads=""
for pr in "${prs[@]}"; do
  h=$(gh pr view "$pr" --repo $repo --json headRefOid,mergeable,isDraft --jq 'select(.isDraft==false)|"\(.headRefOid) \(.mergeable)"')
  [ -n "$h" ] || { echo "#$pr is a draft or missing"; exit 1; }
  set -- $h
  [ "${2:-}" = CONFLICTING ] && { echo "#$pr conflicts with main: rebase it first"; exit 1; }
  if ! $no_pr_ci; then
    # The `ci` check runs on the head commit of the pull request's own run (not a train's).
    passed=$(gh api "repos/$repo/commits/$1/check-runs?check_name=ci&per_page=100" \
      --jq '[.check_runs[] | select(.conclusion == "success")] | length')
    [ "${passed:-0}" -gt 0 ] || {
      echo "#$pr: no passing 'ci' check on its head ${1:0:10}: add the label ci:approved"
      echo "  (gh pr edit $pr --add-label ci:approved) and wait for it, or pass --no-pr-ci"
      exit 1
    }
  fi
  heads="$heads $pr:$1"
done
# The merge script: run in a checkout of velt-lang/velt (local or remote), prints BASE <sha> on success.
build=$(cat <<EOF
set -e
git fetch -q origin main
W=\$(mktemp -d)/$name; git worktree add -q --detach "\$W" origin/main; cd "\$W"
base=\$(git rev-parse HEAD)
for ph in $heads; do
  pr=\${ph%%:*}; sha=\${ph#*:}
  git fetch -q origin pull/\$pr/head
  [ "\$(git rev-parse FETCH_HEAD)" = "\$sha" ] || { echo "MOVED #\$pr"; cd - >/dev/null; git worktree remove --force "\$W"; exit 1; }
  git -c core.hooksPath=/dev/null merge -q --no-ff --no-edit -m "train: #\$pr" \$sha >/dev/null 2>&1 || { echo "CONFLICT #\$pr"; git merge --abort; cd - >/dev/null; git worktree remove --force "\$W"; exit 1; }
done
if ! checked=\$(bash scripts/tree-check.sh "\$base"); then
  echo "\$checked" | sed 's/^/TREE /'; cd - >/dev/null; git worktree remove --force "\$W"; exit 1
fi
echo "\$checked"
git push -q origin HEAD:refs/heads/$name
echo "BASE \$base"
cd - >/dev/null; git worktree remove --force "\$W"
EOF
)
if [ -n "${VELT_TRAIN_SSH:-}" ]; then
  # shellcheck disable=SC2086
  out=$(echo "cd ${VELT_TRAIN_REMOTE_REPO:-~/velt/main} && $build" | ssh $VELT_TRAIN_SSH "bash -s" || true)
else
  out=$(cd "$(git -C "$(dirname "$0")" rev-parse --show-toplevel)" && bash -c "$build" || true)
fi
echo "$out"
base=$(echo "$out" | awk '/^BASE /{print $2}')
[ -n "$base" ] || { echo "train not built: $(echo "$out" | grep -E "CONFLICT|MOVED|TREE" | tail -1)"; exit 1; }
{ echo "branch $name"; echo "base $base"; for ph in $heads; do echo "${ph%%:*} ${ph#*:}"; done; } > "$dir/$name.txt"
gh workflow run ci --repo $repo --ref "$name" >/dev/null
# The run takes a moment to appear; wait for it rather than guessing.
rid=""
for _ in 1 2 3 4 5 6 7 8 9 10; do
  rid=$(gh run list --repo $repo --workflow ci --branch "$name" --limit 1 --json databaseId --jq '.[0].databaseId // empty')
  [ -n "$rid" ] && break
  sleep 3
done
[ -n "$rid" ] || { echo "$name: pushed, but its ci run didn't appear; add 'run <id>' to $dir/$name.txt by hand"; exit 1; }
echo "run $rid" >> "$dir/$name.txt"
echo "$name: run $rid for$heads"
