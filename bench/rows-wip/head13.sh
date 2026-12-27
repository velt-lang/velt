. /home/user/b9/env.sh; cd /home/user/b9; until grep -qE "FINISHED|error" rel13.out; do sleep 3; done; cat rel13.out; grep -q FINISHED rel13.out || exit 1
for x in b14:rb14:tb14 b15:rb15f:tb15; do IFS=: read n r t <<< $x; python3 layout2.py $n $r $t; h=$(git -C $t rev-parse --short=10 HEAD); sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+$h/" pk/$n/lib/targets/x86_64-unknown-linux-gnu/kit.stamp; python3 st.py $n $D/$t; done
IR=1 python3 batch.py ub 0 0 0 b14=b14=tb14 b15=b15=tb15; python3 batch.py ub 21 11 11 b14=b14=tb14 b15=b15=tb15; echo headend
