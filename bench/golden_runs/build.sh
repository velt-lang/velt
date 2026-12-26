#!/bin/bash
# build.sh <tree>
T=/home/user/velt-build/$1; mkdir -p $T; cd /home/user/branches/$1 || exit 1
export CARGO_TARGET_DIR=$T/target CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only RUSTC_WRAPPER=
s=$(date +%s); cargo test --workspace --test golden --no-run > $T/build.log 2>&1; rc=$?
for b in $(grep -oE '\([^)]*/golden-[0-9a-f]+\)' $T/build.log | tr -d '()'); do n=$($b --list 2>/dev/null | grep -c ': test'); echo "$b $n"; [ "$n" -gt 5 ] && echo $b > $T/golden.bin; done
echo "build $1 rc=$rc $(( $(date +%s)-s ))s $(cat $T/golden.bin)"
[ $rc = 0 ] || tail -30 $T/build.log
