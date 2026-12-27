set -e; D=/home/user/b9; mkdir -p $D/T $D/H
mk() { t=$D/T/$1; mkdir -p $t/packages $t/bench $t/small; cp -a $2/examples $t/; cp -a $2/packages/http-server $t/packages/; cp -a $2/bench/chat $t/bench/; cp -a $D/programs/$3/*.velt $t/small/; }
mk 0.6.0 $D/v060tree v060; mk 0.6.0b $D/v060tree v060; mk join $D/tip head; mk join+p $D/tip head
# the packages' unit takes http-server from git at a tag: the join's own, in a repository of its own
g=$D/gitvelt; mkdir -p $g/packages; cp -a $D/tip/packages/http-server $g/packages/; cd $g; git init -q; git add -A; git -c user.name=x -c user.email=x@x commit -qm x; git tag v0.6.0
printf '[url "file://%s"]\n\tinsteadOf = https://github.com/velt-lang/velt\n' $g > $D/gitconfig-p; [ -f ~/.gitconfig ] && cat ~/.gitconfig >> $D/gitconfig-p; true
sed -i 's|{ path: "../packages/http-server" }|{ git: "https://github.com/velt-lang/velt", tag: "v0.6.0", path: "packages/http-server" }|' $D/T/join+p/examples/package.velt
sed -i 's|{ path: "../../../packages/http-server" }|{ git: "https://github.com/velt-lang/velt", tag: "v0.6.0", path: "packages/http-server" }|' $D/T/join+p/bench/chat/velt/package.velt
grep -h http-server $D/T/join+p/examples/package.velt $D/T/join+p/bench/chat/velt/package.velt
