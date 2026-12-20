# Instructions per render (cachegrind I refs): runs with n1 and n2 renders (count mode, no
# warm-up), per render = (Ir(n2) - Ir(n1)) / (n2 - n1), so start-up, data generation and the
# first n1 renders (V8's JIT warm-up) drop out.
# Node runs under --smc-check=all-non-file (its JIT writes code to the heap).
# Usage: cg.sh [runner ...]   (default: every runner); CG_ONLY=<scenario> for one scenario.
. "$(dirname "$0")/env.sh"
ir() { grep -E 'I *refs' "$1" | tr -d ',' | awk '{print $NF}'; }
run() { # name dir n cmd...
  local name=$1 dir=$2 n=$3; shift 3
  (cd $dir && setsid timeout 3000 valgrind --tool=cachegrind --cache-sim=no --smc-check=all-non-file \
     --cachegrind-out-file=/dev/null "$@" > $C/$name-$n.txt 2>&1 < /dev/null)
  ir $C/$name-$n.txt
}
RUNNERS=("$@"); [ ${#RUNNERS[@]} -eq 0 ] && RUNNERS=(velt-tmpl velt-tmpl-std velt-tmpl-sb node-tmpl node-sigx)
SCEN=("small-page 500 1000" "large-table-1k 50 100" "large-table 6 12" "deep-tree 2 4")
for sc in "${SCEN[@]}"; do
  set -- $sc; s=$1; a=$2; b=$3
  [ -n "${CG_ONLY:-}" ] && [ "$CG_ONLY" != "$s" ] && continue
  for r in "${RUNNERS[@]}"; do
    case $r in
      velt-*) dir=$ST; cmd="$D/$r count $s";;
      node-tmpl) dir=$ST; cmd="node --experimental-strip-types --no-warnings main-node.ts count $s";;
      node-sigx) dir=$ST/node-sigx; cmd="node --experimental-strip-types --no-warnings --conditions production main.ts count $s";;
    esac
    mkdir -p $D/out/$r
    i1=$(run $r-$s $dir $a $cmd $a $D/out/$r); i2=$(run $r-$s $dir $b $cmd $b $D/out/$r)
    echo "$r $s n=$a:$i1 n=$b:$i2 per_render=$(( (i2 - i1) / (b - a) ))"
  done
done
