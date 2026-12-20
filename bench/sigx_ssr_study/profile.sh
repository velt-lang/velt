# Where a Velt template render's instructions go: callgrind of a -g release build, n renders of
# one scenario. Usage: profile.sh <runner> <scenario> <n>   (runner: velt-tmpl | velt-tmpl-std)
. "$(dirname "$0")/env.sh"
r=$1; s=$2; n=$3
cd $ST && setsid timeout 1800 valgrind --tool=callgrind --callgrind-out-file=$C/$r-$s.cgout $D/$r-g count $s $n $D/out/$r > /dev/null 2>&1 < /dev/null
short() { sed -E "s|$S/||g; s|$D/||g; s|$ST/||g"; }
echo "== inclusive"; callgrind_annotate --inclusive=yes $C/$r-$s.cgout 2>/dev/null | grep -E '^ *[0-9,]+ \(' | head -30 | short
echo "== self"; callgrind_annotate $C/$r-$s.cgout 2>/dev/null | grep -E '^ *[0-9,]+ \(' | head -25 | short
