# trees of side $1 (and $1+p) with the checkout's own http-server; the package's git repository of its own
set -e; D=/home/user/b9; n=$1; g=$D/gitvelt-$n; mkdir -p $g/packages; cp -a $D/tip/packages/http-server $g/packages/; cd $g; git init -q; git add -A; git -c user.name=x -c user.email=x@x -c commit.gpgsign=false commit -qm x; git tag v0.6.0
printf '[url "file://%s"]\n\tinsteadOf = https://github.com/velt-lang/velt\n' $g > $D/gitconfig-$n; [ -f ~/.gitconfig ] && cat ~/.gitconfig >> $D/gitconfig-$n
for s in $n $n+p; do t=$D/T/$s; mkdir -p $t/packages $t/bench $t/small; cp -a $D/tip/examples $t/; cp -a $D/tip/packages/http-server $t/packages/; cp -a $D/tip/bench/chat $t/bench/; cp -a $D/programs/head/*.velt $t/small/; done
for f in examples/package.velt bench/chat/velt/package.velt; do sed -i -E 's|\{ path: "(\.\./)+packages/http-server" \}|{ git: "https://github.com/velt-lang/velt", tag: "v0.6.0", path: "packages/http-server" }|' "$D/T/$n+p/$f"; grep http-server "$D/T/$n+p/$f"; done
