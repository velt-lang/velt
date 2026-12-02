#!/usr/bin/env bash
# What the goldens' release LLVM IR is made of (#4182, data for #2943): for each golden of LIST,
# `velt build --release --emit llvm`, then the IR lines of its functions, by kind (each function
# in one kind, in this order):
#   glue      `_G…`: drop, clone and the other per-type glue;
#   proxy     std's proxy, `any` record view, array view and reflect functions;
#   std-copy  a generic std function's second and later copies in the program (the mangled name
#             up to `_T<n>` names the function; what follows is its type arguments);
#   std       every other std function (`_V3std…`): one copy per function;
#   program   the program's own (`_V4main…`);
#   packages  other modules (`_V…`: packages such as http-server);
#   helpers   the rest (runtime helpers velt emits: `velt.*`, `velt_main`, …).
#
#   ir_mix.sh VELT REPO LIST WORK
#
# Prints the shares over all the goldens, and keeps each golden's IR in WORK.
set -uo pipefail
VELT=$1
REPO=$2
LIST=$3
W=$4
mkdir -p "$W"
export VELT_STD=$REPO/std VELT_BUILD_CACHE=off
while read -r g; do
  (cd "$W" && "$VELT" build --release --emit llvm "$REPO/tests/golden/$g" \
    >"$W/$(echo "$g" | tr '/' '_').ll" 2>/dev/null)
done <"$LIST"
awk '
  FNR == 1 { delete seen }
  /^define/ {
    match($0, /@"?[^"( ]+/); name = substr($0, RSTART + 1, RLENGTH - 1); sub(/^"/, "", name)
    base = name; sub(/_T[0-9].*$/, "", base)
    if (name ~ /^_G/) k = "glue"
    else if (name ~ /P5proxy|P11any__record|array_view|P6reflect/) k = "proxy"
    else if (name ~ /^_V3std/) k = (seen[base]++ ? "std-copy" : "std")
    else if (name ~ /^_V4main/) k = "program"
    else if (name ~ /^_V/) k = "packages"
    else k = "helpers"
    n = 0; inf = 1; next
  }
  inf { n++ }
  inf && /^}/ { inf = 0; c[k] += n; t += n }
  END {
    for (k in c) printf "%6.1f%%  %s\n", 100 * c[k] / t, k
    printf "total %d lines\n", t
  }' "$W"/*.ll | sort -rn
