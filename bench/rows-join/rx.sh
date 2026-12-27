cd /home/user/b9; O=$1; until grep -q GROWEND $O; do sleep 2; done
bash relany.sh a074050077274e7de54444b92dc53e8f20c7d127 rx; R=$(ls $PWD/r060/*/bin/velt); F=$PWD/pk/fin/bin/velt; X=$PWD/pk/rx/bin/velt; uptime
SIDES="0.6.0=$R 0.6.0b=$R fin=$F rx=$X" python3 bench.py 20 edit,check regex rx1 > out/rx1.txt 2>&1; echo rc=$?; python3 sure.py out-rx1.json; grep -h "^  \S* *stamp" out/rx1.txt | cut -c1-250; date -u; echo RX1END
SIDES="0.6.0=$R 0.6.0b=$R fin=$F rx=$X" python3 bench.py 16 edit hello rx2 > out/rx2.txt 2>&1; echo rc=$?; python3 sure.py out-rx2.json
SIDES="0.6.0=$R 0.6.0b=$R fin+p=$F rx+p=$X" python3 bench.py 16 edit http_hello rx3 > out/rx3.txt 2>&1; echo rc=$?; python3 sure.py out-rx3.json; uptime; date -u; echo RXEND
