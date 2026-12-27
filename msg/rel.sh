# rel.sh <tag>: release build of sw2's tree as velt_<tag>
. /home/user/env5.sh; cd /home/user/branches/sw2; export CARGO_TARGET_DIR=/home/user/b/rel

nice cargo build -q -j 3 --release -p veltc > /home/user/b/msg/$1.log 2>&1; r=$?; echo "rc $r" >> /home/user/b/msg/$1.log
[ $r = 0 ] && cp /home/user/b/rel/release/velt /home/user/b/velt_$1; echo "done" >> /home/user/b/msg/$1.log
