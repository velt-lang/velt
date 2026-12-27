# four.sh <velt> <std>
export VELT_STD=$2 VELT_HOME=/root/insthome VELT_BUILD_CACHE=off VELT_ZIG=/root/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
cd /root/hole/n
for p in rec arr map obj cls objlit; do for s in "" _c; do $1 build $p$s.velt -o $p$s.x 2>&1 | head -3; echo "$p$s $(VELT_RC_STATS=1 ./$p$s.x 2>&1 | grep -o 'blocks=.*')"; done; done
