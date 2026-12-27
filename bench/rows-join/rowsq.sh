cd /home/user/b9; R=$(ls $PWD/r060/*/bin/velt); G=$PWD/pk/new/bin/velt; date -u; uptime
SIDES="0.6.0=$R 0.6.0b=$R new=$G new-always=$G" python3 bench.py 20 edit,check regex,readfile,wordfreq nw1 > out/nw1.txt 2>&1; echo rc=$?; date -u
SIDES="0.6.0=$R 0.6.0b=$R new=$G new+p=$G" python3 bench.py 20 edit,check http_hello,todo-api nw2 > out/nw2.txt 2>&1; echo rc=$?; date -u
SIDES="0.6.0=$R 0.6.0b=$R new=$G" python3 bench.py 21 edit,check hello nw3 > out/nw3.txt 2>&1; echo rc=$?; uptime; date -u; echo ROWSQ
