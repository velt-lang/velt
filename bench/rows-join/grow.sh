cd /home/user/b9; O=$1; until grep -q "check, medians" $O; do sleep 2; done; sleep 3; G=$PWD/pk/fin/bin/velt; [ -d T/fin-always ] || cp -a T/fin T/fin-always; date -u
SIDES="fin-always=$G" python3 bench.py 1 edit hello,wordfreq w-al > out/w-al.txt 2>&1; echo rc=$?
for p in hello wordfreq readfile regex; do SIDES="fin-always=$G" python3 stages.py 12 build $p > out/gr-$p.txt 2>&1; echo $p rc=$?; done
for p in http_hello todo-api; do SIDES="fin+p=$G" python3 stages.py 10 build $p > out/gr-$p.txt 2>&1; echo $p rc=$?; done
uptime; date -u; echo GROWEND
