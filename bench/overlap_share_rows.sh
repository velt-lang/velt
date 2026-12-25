#!/usr/bin/env bash
# The rows of #4579 (a part given beside its holder is shared where hidden code may replace it),
# base against head, on Linux with valgrind:
#
#   bench/overlap_share_rows.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT WORK
#
# TREE is a checkout (its std, examples and bench), VELT a release `velt` built from it.
#   build  instructions of `velt check` (hello, todo-api, actors, the web bench's server) and of a
#          debug and a release build of hello, cold caches; velt only, as cachegrind does not
#          follow clang and the linker. todo-api's check runs three times per side, interleaved.
#   run    the programs this change shares in among the benchmarks and examples: the web
#          server's instructions per request (bench/web/instructions.sh, /json and /plaintext,
#          twice per side, interleaved) and the actors example's fixed calls.
set -u
BT=$1 BV=$2 HT=$3 HV=$4 W=$5
mkdir -p "$W"
export VELT_THREADS=1 VELT_SEMA_THREADS=1 VELT_BUILD_STAMP=off VELT_PREBUILT_HOOKS=0
cg() { # out command...
  local out=$1; shift
  rm -rf "$W/cg"; mkdir "$W/cg"
  valgrind --tool=cachegrind --cache-sim=no --trace-children=yes \
    '--trace-children-skip=*clang*,*/ld*,*/cc,*/gcc,*collect2,*lld*' \
    --cachegrind-out-file=/dev/null --log-file="$W/cg/%p" "$@" > "$out.log" 2>&1
  cat "$W"/cg/* | sed -n 's/.*I *refs: *\([0-9,]*\).*/\1/p' | tr -d , | awk '{s+=$1} END {print s}'
}
tree() { [ "$1" = base ] && echo "$BT" || echo "$HT"; }
velt() { [ "$1" = base ] && echo "$BV" || echo "$HV"; }
for side in base head; do
  R=$(tree $side) V=$(velt $side)
  export VELT_STD=$R/std
  # The web server's postgres package is fetched.
  . "$(dirname "$0")/velt_cli.sh" "$V"
  for p in hello todo actors web; do
    case $p in
      hello) dir=$R/bench/build/programs f=hello.velt ;;
      todo) dir=$R/examples/apps/todo-api f=src/main.velt ;;
      actors) dir=$R/examples/apps/actors f=src/main.velt ;;
      web) dir=$R/bench/web/velt f=server.velt ;;
    esac
    modes=check
    [ $p = hello ] && modes="check debug release"
    for m in $modes; do
      export VELT_BUILD_CACHE=$W/cache-$side-$p-$m
      rm -rf "$VELT_BUILD_CACHE" "$dir/target"
      case $m in
        check) c=(check "$f") ;;
        debug) c=(build "$f" -o "$W/$side-$p-debug") ;;
        release) c=(build --release "$f" -o "$W/$side-$p-release") ;;
      esac
      echo "build $p $m $side ins=$(cd "$dir" && cg "$W/$side-$p-$m" "$V" "${c[@]}")"
    done
    if [ $p = web ] || [ $p = actors ]; then
      export VELT_BUILD_CACHE=$W/cache-$side-$p-rel
      rm -rf "$VELT_BUILD_CACHE"
      (cd "$dir" && "$V" build --release "$f" -o "$W/$side-$p-release" > "$W/$side-$p-rel.log" 2>&1)
      echo "build $p release $side size=$(stat -c %s "$W/$side-$p-release")"
    fi
    rm -rf "$dir/target"
  done
done
for i in 1 2 3; do
  for side in base head; do
    R=$(tree $side)
    export VELT_STD=$R/std VELT_BUILD_CACHE=$W/cache-$side-todo-$i
    rm -rf "$VELT_BUILD_CACHE"
    echo "todo check $side run$i ins=$(cd "$R/examples/apps/todo-api" && cg "$W/todo-$side-$i" "$(velt $side)" check src/main.velt)"
  done
done
for i in 1 2; do
  for side in base head; do
    echo "web $side run$i $(cd "$(tree $side)" && N=2000 WARM=200 PORT=8189 \
      bash bench/web/instructions.sh "$W/$side-web-release" /json /plaintext 2>&1 | grep 'per request' | tr '\n' ' ')"
  done
done
for side in base head; do
  echo "run actors $side ins=$(cg "$W/$side-actors-run" "$W/$side-actors-release" calls --scenario warm --c 8 --n 20000 --shards 1)"
done
