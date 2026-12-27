# inst.sh <b17|b17fk> <dir> [env...]: as after an install, nothing of ours set
r=$1; d=$2; shift 2
H=/home/user/rows/h-inst-$r; mkdir -p $H; cd $d
env -i PATH=/usr/bin:/bin HOME=$H TMPDIR=/home/user/rows/tmp LANG=C.UTF-8 "$@" /home/user/rows/$r/bin/velt check -v main.velt 2>&1; echo "exit $?"
