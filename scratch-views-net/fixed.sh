#!/bin/bash
# fixed.sh <compiler>: the fixed list; a line per program: ok|BAD name, what it gave, what is expected
c=$1; G=${T:-/home/user/branches/errtests}/tests/golden/lang; O=/home/user/build/r10/fx; mkdir -p $O; export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_DEBUG_ALLOC=1 VELT_CAN_THROW=strict VELT_HOME=/home/user/build/pe-home-$c VELT_STD=/home/user/build/std-$c; V=/home/user/build/bin/$c/velt
say() { [ "$2" = "$3" ] && echo "ok  $1: $2" || echo "BAD $1: got $2, expected $3"; }
for f in plain_record_closure_stays constant_record_built_in_steps constant_record_beside_locals error_cause_setter_uncalled error_cause_sent_beside_closure error_closure_field_panics any_tag_write_no_member rejected_closure_inner_panics generic_record_write_stays readonly_array_same_shape; do want=0; [ -f $G/$f.code ] && want=$(cat $G/$f.code)
$V run $G/$f.velt > $O/o 2> $O/e; rc=$?; cmp -s $O/o $G/$f.out && s=same || s=OTHER; say "run $f" "exit $rc, output $s" "exit $want, output same"; done
cd $G/errors; for f in error_cause_*sent.velt view_*_sent.velt; do f=${f%.velt}; $V check $f.velt > $O/o 2>&1; rc=$?; grep -E '^[^ ].*error:' $O/o | cmp -s - $f.err && s=same || s=OTHER; say "check $f" "exit $rc, errors $s" "exit 1, errors same"; done
cd /home/user/build/db/packages/postgres; $V check tests/zz_all.test.velt > $O/o 2>&1; say "check postgres, 34 files" "exit $?" "exit 0"
