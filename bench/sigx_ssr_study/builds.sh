# Release builds of the Velt runners: velt-tmpl (the portable template code) and velt-tmpl-std
# (the same with velt/text's escapeHtml, velt-std/escape.ts). Arg: extra build flags (e.g. -g).
. "$(dirname "$0")/env.sh"
G=${1:-}; SUF=${G:+-g}
mkdir -p $D/var-std && cp $ST/*.ts $D/var-std/ && cp $ST/velt-std/escape.ts $D/var-std/escape.ts
b() { (cd $1 && VELT_STD=$S VELT_HOME=$D/vhome timeout 1800 $V build main-velt.ts --release $G -o $D/$2$SUF > $D/build-$2$SUF.txt 2>&1); echo "BUILD $2$SUF $?"; grep -iE "error|debug build of the runtime" $D/build-$2$SUF.txt | head -3; }
b $ST velt-tmpl
b $D/var-std velt-tmpl-std
# velt-tmpl-pieces: velt-tmpl-std with one `+=` per piece (velt-pieces/render.ts).
mkdir -p $D/var-pieces && cp $ST/*.ts $D/var-pieces/ && cp $ST/velt-std/escape.ts $D/var-pieces/escape.ts && cp $ST/velt-pieces/render.ts $D/var-pieces/render.ts
b $D/var-pieces velt-tmpl-pieces
# velt-tmpl-sb: velt/text StringBuilder buffer, one append per piece (velt-sb/render.ts).
mkdir -p $D/var-sb && cp $ST/*.ts $D/var-sb/ && cp $ST/velt-std/escape.ts $D/var-sb/escape.ts && cp $ST/velt-sb/render.ts $D/var-sb/render.ts
b $D/var-sb velt-tmpl-sb
