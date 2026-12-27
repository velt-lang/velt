# bld.sh <tag>: debug build of key-order's tree as velt_<tag> with std_<tag>
. /home/user/env2.sh; cd /home/user/branches/key-order; export CARGO_TARGET_DIR=/home/user/b/tb; H=$(git rev-parse HEAD); L=/home/user/b/msg/$1.log
nice cargo build -q -j 2 -p veltc -p velt_support > $L 2>&1; r=$?; echo "rc $r" >> $L; [ $r = 0 ] || exit 1
cp /home/user/b/tb/debug/velt /home/user/b/velt_$1; cp /home/user/b/tb/debug/libvelt_support.a /home/user/b/libvelt_support_$1.a; mkdir -p /home/user/b/std_$1; git archive $H std | tar x -C /home/user/b/std_$1; echo "done $H" >> $L
