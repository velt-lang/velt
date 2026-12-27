. /home/user/w/env.sh; date -u +%T; cargo build -j 3 --release -p veltc > $W/logs/rel.log 2>&1; echo "release $?"; date -u +%T; free -g | sed -n 2p; df -h /home | tail -1
