cd /home/user/b9; O=$1; until grep -q B17END $O; do sleep 2; done; sleep 5
F=$PWD/pk/fin/bin/velt; B=$PWD/pk/b17/bin/velt; date -u; uptime
for p in readfile regex; do for k in build check; do SIDES="fin=$F b17=$B" python3 stages.py 12 $k $p; done; done
for p in readfile regex; do for k in build check; do echo "== $p $k"; grep -E "looked at|costs less|rounds" last-$k-$p-b17.txt; done; done
echo STAGES17END
[ -e T/b17-always ] || cp -a T/b17 T/b17-always
SIDES="b17=$B b17-always=$B" python3 bench.py 20 edit,check wordfreq b17w > out/b17w.txt 2>&1; echo rc=$?; python3 sure.py out-b17w.json; grep -h "^  \S* *stamp\|looked at" out/b17w.txt | cut -c1-300; uptime; date -u; echo ST17END
