#!/usr/bin/env bash
# The optimizer's time and the `dropped_zeros` pass's on one function with N short-lived strings
# (#4235): `{ const sK = `${v + K}`; t += sK.length; }` for K < N (the shape `scoped`, each
# string dropped at the end of its block), the same without the braces (`flat`, all dropped at
# the function's end), or all made in a loop's body and read after the last (`loop`, every
# string live across the body). Prints one row per N and shape from `velt build --release --timings
# --emit vir` (wall clock: run it on a quiet machine, best of a few).
#
#   bench/compile/many_strings_timings.sh VELT WORK [N...]   (default N: 1000 4000 10000;
#   SHAPES="loop" picks shapes)
set -euo pipefail
VELT=$1 WORK=$2
shift 2
NS=("$@")
[ ${#NS[@]} -gt 0 ] || NS=(1000 4000 10000)
mkdir -p "$WORK"
for shape in ${SHAPES:-scoped flat loop}; do
  for n in "${NS[@]}"; do
    f="$WORK/${shape}_$n.velt"
    {
      echo "function work(v: number): number {"
      echo "  let t = 0;"
      [ "$shape" = loop ] && echo "  for (let i = 0; i < 2; i++) {"
      for ((k = 0; k < n; k++)); do
        case $shape in
        scoped) echo "  { const s$k = \`\${v + $k}\`; t += s$k.length; }" ;;
        flat) echo "  const s$k = \`\${v + $k}\`; t += s$k.length;" ;;
        loop) echo "    const s$k = \`\${v + i + $k}\`;" ;;
        esac
      done
      if [ "$shape" = loop ]; then
        for ((k = 0; k < n; k++)); do
          echo "    t += s$k.length;"
        done
        echo "  }"
      fi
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
