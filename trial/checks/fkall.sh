cd /home/user/rows
for p in app20000 app100000 ui60; do for u in off 2; do for e in warm empty; do
 x=; [ $e = empty ] && x=VELT_FORK_EMPTY=1
 d=; [ $u = 2 ] && { d=VELT_UNITS_DISK=/home/user/rows/fk/units; [ -e fk/units/made-$p ] || { bash fk.sh /home/user/rows/fk/$p main.velt 2 $d > fk/$p.make; touch fk/units/made-$p; }; }
 bash fk.sh /home/user/rows/fk/$p main.velt $u VELT_FORK_TRIAL=1,2,4,8 $x $d > fk/$p.$u.$e; echo "$p units=$u $e: $(tail -1 fk/$p.$u.$e)"
done; done; done
echo ALLDONE
