# Wall time per render, warm, one process per (runner, scenario), 3 rounds interleaved.
# Prints the bench JSON lines prefixed with the runner. Single-threaded renders.
. "$(dirname "$0")/env.sh"
uptime
for round in 1 2 3; do
  for sc in "small-page 4000" "large-table-1k 300" "large-table 40" "deep-tree 8"; do
    set -- $sc
    echo "velt-tmpl $(cd $ST && timeout 900 $D/velt-tmpl time $1 $2 $D/out/velt-tmpl)"
    echo "velt-tmpl-std $(cd $ST && timeout 900 $D/velt-tmpl-std time $1 $2 $D/out/velt-tmpl-std)"
    echo "velt-tmpl-sb $(cd $ST && timeout 900 $D/velt-tmpl-sb time $1 $2 $D/out/velt-tmpl-sb)"
    echo "node-tmpl $(cd $ST && timeout 900 node --experimental-strip-types --no-warnings main-node.ts time $1 $2 $D/out/node-tmpl)"
    echo "node-sigx $(cd $ST/node-sigx && timeout 900 node --experimental-strip-types --no-warnings --conditions production main.ts time $1 $2 $D/out/node-sigx)"
  done
done
uptime
