#!/bin/bash
# run.sh <program> <args...>: base against the engine behind numbers, release, instructions
cd /home/user/w/rb; export VELT_ZIG=$(cat ../zigpath) VELT_HOME=/home/user/w/ab/home; p=$1; b=$(basename $p .velt); shift
for t in rre reng; do e=R$t-$b; [ $e -nt ../$t/std/text/regex/engine.velt ] 2>/dev/null && [ $t = rre ] && [ -x $e ] || VELT_STD=$([ $t = rre ] && echo /home/user/w/rre || echo /home/user/w/rsd)/std VELT_BUILD_CACHE=/home/user/w/rb/cR-$t $([ $t = rre ] && echo ../r/tr/velt || echo ../r/ngr/velt) build ${MODE---release} $p -o $e >/dev/null 2>$e.err || { echo "$t build failed"; head -5 $e.err; }; done
for a in "${@:-}"; do r=; for t in rre reng; do i=$(valgrind --tool=callgrind --callgrind-out-file=/dev/null ./R$t-$b $a 2>&1 >$t.out | grep -oE "Collected : [0-9]+" | cut -d' ' -f3); r="$r $i"; done; cmp -s rre.out reng.out && o=same || o=DIFFERENT; echo "$b $a $r $(python3 -c "a,b='$r'.split();print(round((int(b)/int(a)-1)*100,1),'%')") $o"; done
