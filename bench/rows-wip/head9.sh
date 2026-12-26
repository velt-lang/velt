. /home/user/b9/env.sh; cd /home/user/b9; until grep -qE "FINISHED|error" rel9.out; do sleep 3; done; cat rel9.out; grep -q FINISHED rel9.out || exit 1
python3 layout2.py once ronce tonce; o=pk/once; sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+d82c2d6f9e/" $o/lib/targets/x86_64-unknown-linux-gnu/kit.stamp
python3 st.py once $D/tonce; mkdir -p uo; python3 once.py 11 15; echo headend
