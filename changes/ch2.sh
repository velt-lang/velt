# ch2.sh <velt> <std> <program...>
v=$1; std=$2; shift 2
for p in "$@"; do s=$(date +%s.%N); VELT_STD=$std timeout 900 $v check /home/user/w/c48/$p.velt 2>&1 | head -c 300; echo "$p rc=${PIPESTATUS[0]} $(echo "$(date +%s.%N)-$s"|bc)"; done
