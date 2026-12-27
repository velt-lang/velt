D=/home/user/b9; cd $D/tip && git checkout -q --detach a9fc3c67d8 && cd $D && bash lay.sh kw r-kw tip > out/lay-kw.txt 2>&1; echo lay rc=$?; mkdir -p cgu/kw; mv pk/kw/bin/velt.* cgu/kw/; bash trees2.sh kw | tail -1; ls pk/kw/bin T/kw T/kwb; cp -a T/kwb T/kwb2; date -u; uptime
B=$D/pk/kwb/bin/velt; K=$D/pk/kw/bin/velt
SIDES="kwb=$B kwb2=$B kw=$K" python3 bench.py 20 edit,check hello,wordfreq,regex,readfile kw1 > out/kw1.txt 2>&1; echo rc=$?
SIDES="kwb=$B kwb2=$B kw=$K" python3 bench.py 20 edit,check http_hello kw2 > out/kw2.txt 2>&1; echo rc=$?; uptime; date -u
python3 sure.py out-kw1.json; python3 sure.py out-kw2.json; grep -h Error out/kw?.txt; echo KWEND
