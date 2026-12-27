cd /home/user/b9; J=$PWD/pk/j2/bin/velt; export NAME=j2; date -u; uptime; for c in j2one j2ni; do [ -e T/$c ] || cp -a T/j2 T/$c; done
SIDES="j2one=$J j2ni=$J" python3 fillobj.py fill 2>&1 || exit 1
SIDES="j2=$J j2ni=$J j2one=$J" PROGS=wordfreq,readfile,regex,hello python3 rel.py 5 obj1 2>&1; date -u
for p in wordfreq readfile regex hello; do for w in first edit; do for c in j2 j2ni j2one; do echo "  $p $w $c: $(grep -oE '^velt: (parse|sema|lower|std cache|optimize|codegen|link|total) +[0-9.]+' out/rel-$p-$c-$w.txt | sed -E 's/velt: //; s/ +([0-9])/ \1/' | tr '\n' ' ')"; done; done; done
SIDES="j2ni=$J j2one=$J" python3 fillobj.py stats 2>&1; date -u; echo OBJEND
