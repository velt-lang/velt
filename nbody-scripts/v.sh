# v.sh <tag> <progs...>: exp compiler with current VX_* env
export VELT=/home/user/b/exp/release/velt STD=/home/user/b/rows/head/std; tag=$1; shift
for p in "$@"; do bash /home/user/b/try.sh head $p | sed "s/^/$tag /"; done
