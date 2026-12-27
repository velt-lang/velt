cd /home/user/b9; R=$(ls $PWD/r060/*/bin/velt); date -u; uptime
export SIDES="0.6.0=$R 0.6.0b=$R j2=$PWD/pk/j2/bin/velt j2w=$PWD/pk/j2w/bin/velt" NAME=j2; PROGS=regex-server,log-server,http_hello,todo-api python3 first6.py 9 2>&1; uptime; date -u; echo W7END
