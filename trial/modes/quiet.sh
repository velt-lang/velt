P="$(pgrep -x xargs) $(pgrep -f 'velt-nt check')"; kill -STOP $P 2>/dev/null; sleep 2
export HOME=/home/user/rows/nt/hr VELT_HOME=/home/user/rows/nt/hr/velt VELT_NOTES_TIME=1; mkdir -p $HOME
cd /home/user/wci
for i in 1 2 3 4 5; do for p in app100000 app20000; do for u in off 2; do for l in full lean; do
x=; [ $l = lean ] && x=VELT_NOTES_LEAN=1
env $x VELT_BUILD_CACHE=off VELT_UNITS=$u VELT_NOTES=/home/user/rows/nt/q.$p.$u.$l target/release/velt check /home/user/rows/fk/$p/main.velt >/dev/null 2>&1; done; done; done; done
kill -CONT $P
