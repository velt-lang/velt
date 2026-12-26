#!/usr/bin/env bash
# round_profile.sh <velt> <program> <out.txt> [first round=6] [last round=7]
#
# Profiles single rounds of `velt check <program>` (Linux, valgrind) and writes ONE text file: per round the
# functions by own and by inclusive cost and the callers of the top ones, then the time of each step.
# The file has names of the compiler's functions and steps only: none of the program, no path.
# It counts instructions, so other work on the machine doesn't change the numbers. A check runs about
# 50 times slower under it; it is stopped after the last round asked for. TIMEOUT=<seconds> (default 7200).
# Memory: about twice what the check itself takes; MEM_KB=<kB> sets a limit.
# The compiler: cargo build --release -p veltc --bin velt -p velt_support, with
#   CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_STRIP=none
set -u
[ $# -ge 3 ] || { sed -n '2,12p' "$0" | sed 's/^# \?//'; exit 2; }
V=$(realpath "$1"); P=$2; OUT=$3; A=${4:-6}; B=${5:-7}
[ -x "$V" ] || { echo "no compiler at $1"; exit 2; }
[ -e "$P" ] || { echo "no program at $P"; exit 2; }
[ "$A" -ge 1 ] && [ "$B" -ge "$A" ] || { echo "the first round is not after the last"; exit 2; }
for t in valgrind awk; do command -v $t > /dev/null || { echo "needs valgrind ($t is missing)"; exit 3; }; done
D=$(mktemp -d); CHILD=
finish() { [ -n "$CHILD" ] && kill "$CHILD" 2>/dev/null; rm -rf "$D"; }
trap finish EXIT; trap 'exit 1' INT TERM
export VELT_BUILD_CACHE=off VELT_THREADS=1
[ -n "${MEM_KB:-}" ] && ulimit -v "$MEM_KB"
echo "steps: one check without valgrind" >&2
VELT_SEMA_TIMINGS=1 timeout "${TIMEOUT:-7200}" "$V" check "$P" 2>&1 > /dev/null | grep -E '^velt-sema:   [a-zA-Z_:0-9 ]+ +[0-9.]+ ms$' > "$D/steps"
rounds=$(grep -c 'velt-sema:   round: ' "$D/steps"); echo "$rounds rounds" >&2
[ "$rounds" -ge "$B" ] || { echo "the check has $rounds rounds; $B were asked for"; exit 4; }
# A round calls check_definitions once, near its start: the profile so far is written out before each, so file n is round n-1.
timeout "${TIMEOUT:-7200}" valgrind --tool=callgrind --dump-before='velt_sema::analysis::check_definitions' --callgrind-out-file="$D/cg" \
  --log-file="$D/log" "$V" check "$P" > /dev/null 2>&1 &
CHILD=$!; last=0
while kill -0 "$CHILD" 2>/dev/null; do
  n=$(ls "$D" | grep -cE '^cg\.[0-9]+$'); [ "$n" -gt "$last" ] && { last=$n; echo "round $n begins" >&2; }
  # Round B is whole once the one after it begins.
  [ "$n" -gt "$B" ] && { sleep 3; kill "$(cut -d' ' -f1 "/proc/$CHILD/task/$CHILD/children")" 2>/dev/null; break; }
  sleep 2
done
wait "$CHILD" 2>/dev/null; CHILD=
cat > "$D/sum.awk" <<'AWK'
# Sums a callgrind file: per function its own cost, its inclusive cost (the largest of what its callers gave it,
# recursion not counted twice: a call from inside itself is left out), and who calls it.
function name(s,   id, nm) { # (12) name | (12)
  id = s; sub(/\).*/, ")", id); nm = substr(s, length(id) + 2); if (nm != "") N[id] = nm; return id }
/^fn=/ { cur = name(substr($0, 4)); next }
/^cfn=/ { callee = name(substr($0, 5)); next }
/^(cfi|cfl|cob|ob|fl|fi|fe)=/ { next }
/^calls=/ { split($0, c, /[= ]/); cnt = c[2]; getline; cost = $NF; if ($0 !~ /^[+*0-9-]/) cost = 0
  I[cur SUBSEP callee] += cost; K[cur SUBSEP callee] += cnt; into[cur] += cost; next }
/^[+*0-9-]/ { if (NF >= 2) { S[cur] += $2; T += $2 } next }
END {
  for (e in I) { split(e, p, SUBSEP); if (p[1] != p[2]) { L[p[2]] += I[e]; C[p[2]] += K[e] } }
  printf "TOTAL %d\n", T
  for (f in S) printf "OWN %d %.2f%% %s\n", S[f], 100 * S[f] / T, N[f]
  for (f in N) { v = (f in L) ? L[f] : into[f] + S[f]; if (v > T) v = into[f] + S[f]; if (v > 0) printf "INC %d %.2f%% %d %s\n", v, 100 * v / T, C[f], N[f] }
  for (e in I) { split(e, p, SUBSEP); if (S[p[2]] > T * 0.004 && I[e] > 0.03 * (L[p[2]] + 1)) printf "BY %d %d %s <- %s\n", I[e], K[e], N[p[2]], N[p[1]] }
}
AWK
# Names of code alone: no path, no closure's place.
clean() { sed -E 's#([^ :<>()]*/)[^ :<>()/]+\.(rs|c|h|S|cc|cpp)[0-9:]*##g; s# +# #g' | cut -c1-900; }
{
  echo "rounds $A to $B of $rounds; $("$V" --version 2>/dev/null | head -1)"
  echo "OWN: instructions, share, function. INC: with all it calls, share, times called, function ('2: it was called from inside itself; such a share may be over 100 %)."
  echo "BY: instructions a caller had from a function, times, function <- caller; for functions of 0.4 % own cost and more."
  for n in $(seq "$A" "$B"); do
    f="$D/cg.$((n + 1))"; [ -f "$f" ] || f="$D/cg"
    [ -s "$f" ] || { echo "no profile of round $n"; continue; }
    echo; echo "==== round $n"
    echo "== steps, ms without valgrind"
    awk -v n="$n" 'BEGIN{r=1} r==n && !/bodies: /; /  round: /{r++}' "$D/steps" | awk '{print $(NF-1), $0}' | sort -rn | cut -d' ' -f2- | head -40
    awk -f "$D/sum.awk" "$f" | clean > "$D/sum"; echo; grep '^TOTAL' "$D/sum"
    grep '^OWN' "$D/sum" | sort -k2,2nr | head -70; echo
    grep '^INC' "$D/sum" | sort -k2,2nr | grep -v "'2" | head -260; echo
    grep '^BY' "$D/sum" | sort -k2,2nr | head -260
  done
} > "$OUT"
echo "written: $OUT ($(wc -l < "$OUT") lines)"
