cd /home/user/b9; R=$(ls $PWD/r060/*/bin/velt); G=$PWD/pk/fin/bin/velt; date -u
SIDES="0.6.0=$R 0.6.0b=$R fin=$G" python3 bench.py 20 edit,check regex,wordfreq,hello fin3 > out/fin3.txt 2>&1; echo rc=$?
SIDES="0.6.0=$R 0.6.0b=$R fin=$G" python3 bench.py 20 edit readfile fin4 > out/fin4.txt 2>&1; echo rc=$?
SIDES="0.6.0=$R 0.6.0b=$R fin=$G fin+p=$G" python3 bench.py 20 edit,check todo-api fin5 > out/fin5.txt 2>&1; echo rc=$?
SIDES="0.6.0=$R 0.6.0b=$R fin=$G fin+p=$G" python3 bench.py 20 check http_hello fin6 > out/fin6.txt 2>&1; echo rc=$?; uptime; date -u
for i in 3 4 5 6; do python3 sure.py out-fin$i.json; done; grep -h Error out/fin[3-6].txt; echo FIN2END
