# oldstd.sh <sha> : std (and what stands beside it) of a commit in /home/user/w/std-<sha>
mkdir -p /home/user/w/std-$1 && git -C /home/user/velt archive $1 std | tar -x -C /home/user/w/std-$1
