#!/bin/bash
# seqI.sh: #7746's page, velt_sema's tests in parts, both generators
echo $$ > /home/user/w/run/seqI.pid; W=/home/user/w; cd $W; export VELT_ZIG=$(cat zigpath)
./reltr.sh && ./pktr.sh
i=1; ls rre/crates/velt_sema/tests/*.rs | xargs -n1 basename | sed 's/\.rs$//;s/^/--test /' | xargs -n 70 > run/parts2
while read -r p; do python3 cleanexe.py 0; ./ct.sh re targetr rest$i test -p velt_sema --no-fail-fast $p; i=$((i+1)); done < run/parts2
echo "$(date -u +%H:%M:%SZ) review re sema done" >> run/b10l/steps
export UNIT_PROGRAMS_DIR=$W/updir
for s in 21 22; do python3 up/scripts/unit-programs/run.py $W/r/re2/velt $W/rre/std $s 150 3 > run/gen$s.log 2>&1; c=$?; echo "$(date -u +%H:%M:%SZ) review gen $s $c $(grep '^ALL' run/gen$s.log)" >> run/b10l/steps; done
python3 up/scripts/unit-programs/runstd.py $W/r/re2/velt $W/rre/std 21 80 3 > run/genstd21.log 2>&1; c=$?; echo "$(date -u +%H:%M:%SZ) review genstd 21 $c $(grep '^ALL' run/genstd21.log)" >> run/b10l/steps
