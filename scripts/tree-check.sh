#!/usr/bin/env bash
# What pull requests that each pass alone can break together, checked on the checked out tree with
# git and awk only, in seconds.
#   tree-check.sh <base>            a merged tree: every Rust file under its limit plus the slack,
#                                   and no FORMAT number that two merges since <base> raised alike
#   tree-check.sh --changed <base>  a pull request: the Rust files changed since <base> under
#                                   their limits, without the slack
# Run by ci.yml (`queue-plan`, `pr-plan`) and by .claude/scripts/train.sh before it pushes a train.
# The limits are those of crates/xtask/src/file_size.rs.
set -eu
export LC_ALL=C
cd "$(git rev-parse --show-toplevel)"
changed=false
if [ "${1:-}" = --changed ]; then changed=true; shift; fi
base=${1:?usage: tree-check.sh [--changed] <base>}
git rev-parse -q --verify "$base^{commit}" > /dev/null || { echo "tree-check: no commit $base"; exit 2; }

rule=crates/xtask/src/file_size.rs
limit() { sed -n "s/^pub const $1: usize = \([0-9]*\);.*/\1/p" "$rule"; }
src=$(limit SRC_LIMIT) test=$(limit TEST_LIMIT) slack=$(limit TREE_SLACK)
[ -n "$src" ] && [ -n "$test" ] && [ -n "$slack" ] || { echo "tree-check: no limits in $rule"; exit 2; }
if $changed; then slack=0; fi

mark= note=
if [ -n "${GITHUB_ACTIONS:-}" ]; then mark='::error::' note='::notice::'; fi
failed=false

# After the initial inventory of body-order differences, only removals are
# allowed. Compare whole entries so a new failure cannot replace an old one.
orders=crates/veltc/tests/eager_std_identity/body_order_known.txt
if git cat-file -e "$base:$orders" 2>/dev/null && [ -f "$orders" ]; then
  added=$(comm -13 <(git show "$base:$orders" | sort) <(git show "HEAD:$orders" | sort) |
    awk 'NF && !/^#/')
  if [ -n "$added" ]; then
    printf '%s%s may only shrink. New differences:\n%s\n' "$mark" "$orders" "$added"
    failed=true
  fi
fi

files() {
  if $changed; then git diff --name-only -z --diff-filter=d "$base" HEAD -- 'crates/*.rs'
  else git ls-files -z -- 'crates/*.rs'; fi
}
# `FNR` counts a last line without a newline too, as `str::lines` does.
sizes=$(files | xargs -0 awk -v src="$src" -v test="$test" -v slack="$slack" -v mark="$mark" -v note="$note" '
  function done(  max) {
    max = file ~ /\/tests\// ? test : src
    if (n > max + slack)
      printf "%s%s: %d lines (limit %d) — split it by concern\n", mark, file, n, max
    else if (n > max)
      printf "%snote: %s: %d lines, over %d: the next change of it has to split it\n", note, file, n, max
  }
  FNR == 1 && file != "" { done() }
  { file = FILENAME; n = FNR }
  END { if (file != "") done() }' 2>&1) || { echo "$sizes"; exit 2; }
if [ -n "$sizes" ]; then
  printf '%s\n' "$sizes"
  if printf '%s\n' "$sizes" | grep -q '— split it by concern$'; then failed=true; fi
fi

# FORMAT numbers are the versions of what is kept in caches. Two pull requests that raise one to
# the same number merge without a conflict, and two encodings share it: a compiler built between
# them leaves entries a later one takes for its own. A merge is told when its own side changed the
# number, to what the tree had before it, and no later commit raised it once more. Two sides have
# several merge bases when the merged one holds main and another pull request's head, which the tree
# has too: a number that is the one at any of them is no change of the side's own.
format_at() { git show "$1:$2" 2> /dev/null | awk '/const FORMAT:/ && !n++ { sub(/.* = /, ""); sub(/;$/, ""); print }'; }
changed_since_all() { # <number> <file> <commit>...
  local own=$1 file=$2 fork; shift 2
  for fork; do [ "$own" != "$(format_at "$fork" "$file")" ] || return 1; done
}
if ! $changed; then
  formats=$(git grep -l 'const FORMAT:' HEAD -- 'crates/*.rs' | sed 's/^HEAD://' || true)
  for merge in $(git log --first-parent --merges --format=%H "$base..HEAD"); do
    [ -n "$formats" ] || break
    forks=$(git merge-base --all "$merge^1" "$merge^2") ||
      { echo "tree-check: no common commit of the two sides of $merge (a shallow clone?)"; exit 2; }
    for file in $(git diff --name-only "${forks%%[!0-9a-f]*}" "$merge^2" -- $formats); do
      own=$(format_at "$merge^2" "$file")
      if [ -n "$own" ] && changed_since_all "$own" "$file" $forks &&
        [ "$own" = "$(format_at "$merge^1" "$file")" ] && [ "$own" = "$(format_at HEAD "$file")" ]; then
        printf '%s%s: "%s" raises FORMAT to %s, which it was already: raise it once more\n' \
          "$mark" "$file" "$(git log -1 --format=%s "$merge")" "$own"
        failed=true
      fi
    done
  done
fi

if $failed; then exit 1; fi
if $changed; then echo "file sizes of the changed files: ok"
else echo "file sizes and FORMAT numbers of the merged tree: ok"; fi
