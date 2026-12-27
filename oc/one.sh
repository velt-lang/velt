. /home/user/r/env.sh; unset VELT_ZIG; f=$1; n=$(echo $f | tr / _); d=/home/user/r/oc/cmp; cd /home/user/r/woc
for v in main new; do VELT_STD=/home/user/r/woc/std VELT_UNITS=off VELT_BUILD_CACHE=/home/user/r/oc/bc VELT_BUILD_STAMP=off timeout 120 /home/user/r/tmp/v.$v build --emit vir $f > $d/$n.$v 2>&1; echo "rc $?" >> $d/$n.$v; done
if cmp -s $d/$n.main $d/$n.new; then echo same; else echo "DIFF $f"; cp $d/$n.main $d/$n.main.kept; cp $d/$n.new $d/$n.new.kept; fi; : > $d/$n.main; : > $d/$n.new
