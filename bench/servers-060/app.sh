# app.sh <side> <new|old> : lays out and builds the three servers of a side with its installed velt
S=/root/r/s/$1; mkdir -p $S/out $S/tmp $S/app; cd $S/app
REPO=/root/r/repo6; REF=v0.6.0; [ $2 = new ] && REPO=${REPO7:-/root/r/repo7} && REF=${REF7:-origin/claude/batch-54-wip}
cp -r /root/r/src/bench .
for a in shop-api todo-api; do mkdir -p $a; git -C /home/user/velt archive ${REF7:-origin/claude/batch-54-wip} examples/apps/$a | tar -xm --strip-components=3 -C $a; rm -rf $a/velt.lock.json $a/tests $a/demo* $a/*.velt.bak; done
for f in bench/main.velt shop-api/src/server.velt todo-api/src/server.velt; do
  sed -i 's#"velt/net/http/server#"http-server#' $f; [ $2 = new ] && sed -i 's#"http-server#"velt/net/http/server#' $f; done
N=http-server; [ $2 = new ] && N=velt/net/http/server
for a in bench shop-api todo-api; do sed -i "s#file://REPO#file://$REPO#; s#\"http-server\": {#\"$N\": {#; s#\"velt/net/http/server\": {#\"$N\": {#; s#{ path: [^}]*}#{ git: \"file://$REPO\", branch: \"main\" }#" $a/package.velt; grep git: $a/package.velt; done
export HOME=$S/home TMPDIR=$S/tmp GIT_CONFIG_GLOBAL=/dev/null VELT_ZIG=/root/r/zig/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
[ $2 = old ] && export VELT_CLANG=/root/r/zigclang
V=$HOME/.velt/bin/velt; $V --version
for a in bench shop-api todo-api; do (cd $a; m=src/main.velt; [ -f $m ] || m=main.velt; $V build --release -o $S/out/$a $m 2>&1 | tail -25); done; ls -l $S/out
