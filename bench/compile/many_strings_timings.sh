#!/usr/bin/env bash
# The optimizer's time and the `dropped_zeros` pass's on one function with N short-lived strings
# (#4235): `{ const sK = `${v + K}`; t += sK.length; }` for K < N (the shape `scoped`, each
# string dropped at the end of its block) or the same without the braces (`flat`, all dropped at
# the function's end). Prints one row per N and shape from `velt build --release --timings
# --emit vir` (wall clock: run it on a quiet machine, best of a few).
#
#   bench/compile/many_strings_timings.sh VELT WORK [N...]   (default N: 1000 4000 10000)
set -euo pipefail
VELT=$1 WORK=$2
shift 2
NS=("$@")
[ ${#NS[@]} -gt 0 ] || NS=(1000 4000 10000)
mkdir -p "$WORK"
for shape in scoped flat; do
  for n in "${NS[@]}"; do
    f="$WORK/${shape}_$n.velt"
    {
      echo "function work(v: number): number {"
      echo "  let t = 0;"
      for ((k = 0; k < n; k++)); do
        if [ "$shape" = scoped ]; then
          echo "  { const s$k = \`\${v + $k}\`; t += s$k.length; }"
        else
          echo "  const s$k = \`\${v + $k}\`; t += s$k.length;"
        fi
      done
      echo "  return t;"
      echo "}"
      echo "console.log(work(7));"
    } >"$f"
    out=$(VELT_BUILD_CACHE=off "$VELT" build --release --timings --emit vir "$f" 2>&1 >/dev/null)
    opt=$(sed -n 's/^ *velt: *optimize *\([0-9.]* ms\).*/\1/p' <<<"$out" | head -1)
    pass=$(sed -n 's/^ *velt: *dropped_zeros *\([0-9.]* ms\).*/\1/p' <<<"$out" | head -1)
    printf '%s\t%s\toptimize %s\tdropped_zeros %s\n' "$shape" "$n" "$opt" "${pass:--}"
  done
done
