#!/usr/bin/env bash
# Go reference rows for measure.sh's table: `go vet` and `go build` of a hello and of a generated
# program of about 20,000 lines, in the same four states (a fresh GOCACHE; the same again; one
# `fmt.Println` added at the top of `main`; one package-level `var` added), wall clock best of
# RUNS (default 3) and instructions under cachegrind (every process), CG=1.
#
# usage: bench/build/go_ref.sh   (WORK as measure.sh's; prints its lines and appends them to
# $WORK/results.txt)
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
WORK=${WORK:-$root/target/bench-build}
RUNS=${RUNS:-3}
CG=${CG:-1}
command -v go > /dev/null || { echo "go_ref: no go on this machine" >&2; exit 0; }
mkdir -p "$WORK/go"

make_module() { # <dir> <functions>
  local dir=$1 n=$2
  rm -rf "$dir"
  mkdir -p "$dir"
  printf 'module bench\n\ngo 1.21\n' > "$dir/go.mod"
  python3 - "$dir" "$n" <<'EOF'
import sys
d, n = sys.argv[1], int(sys.argv[2])
out = ["package main", "", 'import "fmt"', ""]
for i in range(n):
    out += [
        f"type T{i} struct {{ a, b int; s string }}",
        f"func (t *T{i}) Step(x int) int {{",
        f"\tif x%{i + 2} == 0 {{",
        f"\t\treturn t.a + x*{i + 1}",
        "\t}",
        f"\tt.s = fmt.Sprintf(\"%d-%s\", x, t.s)",
        "\treturn t.b - x + len(t.s)",
        "}",
        "",
    ]
out += ["func main() {", "\tsum := 0"]
for i in range(n):
    out.append(f"\tsum += (&T{i}{{a: {i}, b: 1}}).Step(sum)")
out += ["\tfmt.Println(sum)", "}", ""]
open(f"{d}/main.go", "w").write("\n".join(out))
EOF
}

make_module "$WORK/go/hello" 0
make_module "$WORK/go/app20k" 2000
for prog in hello app20k; do
  dir=$WORK/go/$prog
  for mode in vet build; do
    case $mode in
      vet) cmd=(go vet ./...) ;;
      build) cmd=(go build -o "$WORK/go/out-$prog" .) ;;
    esac
    declare -A best=() ins=()
    states() { # f
      export GOCACHE=$WORK/go/cache-$prog-$mode
      rm -rf "$GOCACHE"
      cp "$dir/main.go" "$dir/main.go.saved"
      "$1" cold
      "$1" warm
      sed -i 's/^\tsum := 0$/\tsum := 0\n\tfmt.Println("bench edit")/' "$dir/main.go"
      "$1" body
      cp "$dir/main.go.saved" "$dir/main.go"
      printf '\nvar benchEdit = %s\n' "$RANDOM" >> "$dir/main.go"
      "$1" let
      cp "$dir/main.go.saved" "$dir/main.go"
    }
    time_one() {
      local t0 t1 ms
      t0=$(date +%s%N)
      (cd "$dir" && "${cmd[@]}" > /dev/null 2>&1)
      t1=$(date +%s%N)
      ms=$(((t1 - t0) / 1000000))
      [[ -z ${best[$1]:-} || $ms -lt ${best[$1]} ]] && best[$1]=$ms
    }
    count_one() {
      local logs
      logs=$(mktemp -d "$WORK/go/cg.XXXXXX")
      (cd "$dir" && valgrind --tool=cachegrind --cache-sim=no --trace-children=yes \
        --log-file="$logs/%p" --cachegrind-out-file=/dev/null "${cmd[@]}" > /dev/null 2>&1)
      ins[$1]=$(cat "$logs"/* | sed -n 's/.*I *refs: *//p' | tr -d , |
        awk '{ s += $1 } END { print s + 0 }')
      rm -rf "$logs"
    }
    for _ in $(seq "$RUNS"); do states time_one; done
    [[ $CG == 1 ]] && states count_one
    for state in cold warm body let; do
      echo "go-$prog go-$mode $state wall=${best[$state]} ins=${ins[$state]:-}" |
        tee -a "$WORK/results.txt"
    done
    unset best ins
  done
done
