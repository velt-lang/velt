#!/usr/bin/env bash
# The list page on the server: the markup compared, then ms (runs in turn) and instructions.
# usage: server.sh [rounds]
set -euo pipefail
cd "$(dirname "$0")"
. ../env.sh
out=$(cd ../out/compiled && pwd)
(cd server && velt build --release -o "$out/server")
plain() { sed -E 's/<!--[^>]*-->//g; s/ data-hk="?[0-9a-z]+"?//g; s/ value=""//g; s/&#39;|&#x27;/'"'"'/g; s/&gt;/>/g'; }
"$out/server" folded html | plain > "$out/want.html"
for how in a compiled; do "$out/server" $how html | plain | cmp - "$out/want.html"; done
for how in solid solid-tuned; do node server/solid.mjs $how html | plain | cmp - "$out/want.html"; done
echo "same markup, $(wc -c < "$out/want.html") bytes"
export VELT_THREADS=1 NODE_ENV=production
for _ in $(seq "${1:-7}"); do
  for how in a compiled folded; do "$out/server" $how time 400; done
  for how in solid solid-tuned; do node server/solid.mjs $how time 300; done
done | awk '{m[$1]=m[$1]" "$2; if(!($1 in b)||$3<b[$1]) b[$1]=$3} END{for(k in m){n=split(m[k],v," ");for(i=1;i<=n;i++)for(j=i+1;j<=n;j++)if(v[j]+0<v[i]+0){t=v[i];v[i]=v[j];v[j]=t} print k, "median", v[int((n+1)/2)], "best", b[k]}}' | sort
ir() { valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$out/server" $1 count $2 2>&1 | awk '/I +refs/{gsub(",","",$NF); print $NF}'; }
for how in a compiled folded; do echo "$how instructions $(( ($(ir $how 22) - $(ir $how 2)) / 20 ))"; done
