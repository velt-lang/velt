cd /home/user/b9; bash relany.sh 1a9637638d5e3a029bab569fa6db56c20304b60f fin; R=$(ls $PWD/r060/*/bin/velt); G=$PWD/pk/fin/bin/velt; uptime
SIDES="0.6.0=$R 0.6.0b=$R fin=$G" python3 bench.py 24 check readfile fin1 > out/fin1.txt 2>&1; echo rc=$?
SIDES="0.6.0=$R 0.6.0b=$R fin=$G fin+p=$G" python3 bench.py 24 edit http_hello fin2 > out/fin2.txt 2>&1; echo rc=$?; uptime; date -u
python3 sure.py out-fin1.json; python3 sure.py out-fin2.json; grep -hE "Error|warm-up|^  \S+ +stamp" out/fin?.txt | cut -c1-260; echo FINEND
