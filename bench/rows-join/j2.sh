cd /home/user/b9; O=$1; until grep -qE "DONE j2|FAILED" $O; do sleep 3; done; grep -q "DONE j2" $O || exit 1
R=$(ls $PWD/r060/*/bin/velt); B=$PWD/pk/b17/bin/velt; J=$PWD/pk/j2/bin/velt; for t in b17 b17+p j2 j2+p; do cp programs/regex_server.velt T/$t/examples/; done
sleep 45; date -u; uptime
SIDES="0.6.0=$R 0.6.0b=$R b17=$B j2=$J" python3 bench.py 20 check,edit hello,wordfreq,readfile,regex j2a > out/j2a.txt 2>&1; echo rc=$?; python3 sure.py out-j2a.json; uptime; date -u; echo J2SMALL
SIDES="0.6.0=$R 0.6.0b=$R b17=$B j2=$J j2+p=$J" python3 bench.py 20 check,edit http_hello,todo-api,chat-server,regex-server j2b > out/j2b.txt 2>&1; echo rc=$?; python3 sure.py out-j2b.json; uptime; date -u; echo J2SERVERS
NAME=j2 python3 first4.py 9 > out/j2f4.txt 2>&1; echo rc=$?; cat out/j2f4.txt; date -u
NAME=j2 PROGS=http_hello,todo-api,regex-server python3 first3.py 9 > out/j2f3.txt 2>&1; echo rc=$?; cat out/j2f3.txt; uptime; date -u; echo J2END
