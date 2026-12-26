#!/bin/bash
# net.sh <main> <mine>: both compilers on every program of net/
cd /home/user/build/r10/net; export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
one() { r="$1"; for c in $2 $3; do o=$(VELT_HOME=/home/user/build/pe-home-$c VELT_STD=/home/user/build/std-$c timeout 100 /home/user/build/bin/$c/velt run $1 2>&1); rc=$?; case "$o" in *"must stay on the task"*) k=REFUSED;; *"error:"*) k="ERROR $(echo "$o" | grep -m1 error: | sed 's/^[^ ]* //' | cut -c1-90)";; *"went to another task"*) k=STOP;; *) k="rc$rc $(echo "$o" | tail -2 | tr '\n' '~' | cut -c1-70)";; esac; r="$r|$k"; done; echo "$r"; }
export -f one; ls *.velt | xargs -P 4 -I{} bash -c "one {} $1 $2" | sort > ../net-$2.txt
