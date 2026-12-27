cd /home/user/b9; R=$(ls $PWD/r060/*/bin/velt); F=$PWD/pk/fin/bin/velt
bash relgo.sh 38e1086a9de51bc1ac3cc6d2bb286d8385585517 b17 || exit 1
echo BUILD17END; B=$PWD/pk/b17/bin/velt; sleep 45; uptime
SIDES="0.6.0=$R 0.6.0b=$R fin=$F b17=$B" python3 bench.py 20 check,edit hello,wordfreq,readfile,regex b17a > out/b17a.txt 2>&1; echo rc=$?; python3 sure.py out-b17a.json; uptime; date -u
echo SMALLEND
SIDES="0.6.0=$R 0.6.0b=$R fin=$F fin+p=$F b17=$B b17+p=$B" python3 bench.py 20 check,edit http_hello,todo-api,chat-server b17b > out/b17b.txt 2>&1; echo rc=$?; python3 sure.py out-b17b.json; uptime; date -u; echo B17END
