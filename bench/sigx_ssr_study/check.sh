# Byte-compares every runner's HTML with Node + published sigx (renderToString), the reference.
. "$(dirname "$0")/env.sh"; REF=$D/out/node-sigx
mkdir -p $D/out/velt $D/out/node-tmpl $D/out/node-sigx
cd $ST
for r in velt-tmpl velt-tmpl-std velt-tmpl-pieces velt-tmpl-sb; do mkdir -p $D/out/$r; timeout 600 $D/$r count all 1 $D/out/$r; echo "$r exit $?"; done
timeout 600 node --experimental-strip-types --no-warnings main-node.ts count all 1 $D/out/node-tmpl; echo "node-tmpl exit $?"
cd node-sigx && timeout 600 node --experimental-strip-types --no-warnings --conditions production main.ts count all 1 $D/out/node-sigx; echo "node-sigx exit $?"
for s in small-page large-table-1k large-table deep-tree; do
  for r in velt-tmpl velt-tmpl-std velt-tmpl-pieces velt-tmpl-sb node-tmpl node-sigx; do
    cmp -s $REF/$s.html $D/out/$r/$s.html && echo "$s $r SAME" || echo "$s $r DIFF $(cmp $REF/$s.html $D/out/$r/$s.html 2>&1 | head -1)"
  done
done
