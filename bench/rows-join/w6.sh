cd /home/user/b9; until grep -q W5END $1; do sleep 2; done
NAME=j2 PROGS=todo-api python3 first5.py 9 2>&1; uptime; NAME=j2 python3 statw.py 0 2>&1; date -u; echo W6END
