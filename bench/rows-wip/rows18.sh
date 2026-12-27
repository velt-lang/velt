. /home/user/b9/env.sh; cd $D
until grep -q pgo16end pgo16.out; do sleep 2; done; test -x pk/b16pgo/bin/velt || { echo "error: no guided layout"; echo guidedend; exit 1; }
ONLY=http_hello,chat-server TAG=-g16s python3 batch.py ub 11 5 9 b16=b16=tb16 g16=b16pgo=tb16 b16+p=b16=tb16 g16+p=b16pgo=tb16; echo "rows rc=$?"
ONLY=regex,readfile TAG=-g16k python3 batch.py ub 11 5 9 b16=b16=tb16 g16=b16pgo=tb16; echo "rows rc=$?"; echo guidedend
