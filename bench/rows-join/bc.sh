cd /home/user/b9; O=$1; until grep -qE "DONE bc|FAILED" $O; do sleep 3; done; cat $O | head -3; R=$(ls $PWD/r060/*/bin/velt); G=$PWD/pk/bc/bin/velt; uptime; date -u
SIDES="0.6.0=$R 0.6.0b=$R bc=$G" python3 bench.py 24 edit http_hello bc1 > out/bc1.txt 2>&1; echo rc=$?; SIDES="0.6.0=$R 0.6.0b=$R bc=$G" python3 bench.py 20 check http_hello bc2 > out/bc2.txt 2>&1; echo rc=$?
SIDES="0.6.0=$R 0.6.0b=$R bc=$G" python3 bench.py 20 edit,check todo-api bc3 > out/bc3.txt 2>&1; echo rc=$?
SIDES="0.6.0=$R 0.6.0b=$R bc=$G" python3 bench.py 20 edit,check chat-server bc4 > out/bc4.txt 2>&1; echo rc=$?; uptime; date -u
for i in 1 2 3 4; do python3 sure.py out-bc$i.json; grep -h Error out/bc$i.txt; done; grep -h "bc before [02]" out/bc[134].txt | cut -c1-520; echo BCEND
