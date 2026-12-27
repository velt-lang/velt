. /home/user/b9/env.sh; cd $D
until grep -q reend rows20.out; do sleep 1; done
ONLY=http_hello TAG=-31 python3 batch.py ub 41 1 1 b16+p=b16=tb16 g16+p=b16pgo=tb16; echo "rows rc=$?"; echo longend
