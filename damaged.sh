# Damaged and half-written units.
: "${VELT:?the compiler}" "${VELT_STD:?its std}" "${WORK:?a directory with a copy of programs/ in it}"; V=$VELT; R=$WORK/programs; export VELT_STD VELT_BUILD_STAMP=off; cd $R/app
export VELT_HOME=$R/hd VELT_BUILD_CACHE=$R/cd VELT_UNITS=2 VELT_UNITS_DISK=$R/dunits VELT_UNITS_PACKAGES=all VELT_UNITS_SAY=1
go() { VELT_UNITS_MAKE=$2 $V run union.velt > $R/o/d.o 2> $R/o/d.e; r=$?; cmp -s $R/o/union.w.o <(cat $R/o/d.o; echo "rc=$r") && s=same || s=DIFF; echo "$1 make=$2: rc=$r $s | $(grep -E 'loaded|refused|written|no unit|ICE|panic' $R/o/d.e | cut -c13-120 | tr '\n' ';')"; }
go first 1; go second 1; U=$(ls -S $R/dunits/*-*.unit | head -n 1); ls -la $R/dunits | awk '{print $5,$9}'; cp $U $R/good.unit; n=$(stat -c %s $U)
for m in 0 1; do
head -c $((n/2)) $R/good.unit > $U; go half $m; : > $U; go empty $m; head -c 12 $R/good.unit > $U; go header $m
for at in 9 20 $((n/3)) $((n-5)); do cp $R/good.unit $U; printf '\x5a' | dd of=$U bs=1 seek=$at conv=notrunc 2>/dev/null; go flip@$at $m; done
cp $R/good.unit $U; printf 'xxxx' >> $U; go longer $m; cp $(ls $R/dunits/*.unit | grep -v -- - | head -n 1) $U; go stds-unit-in-its-place $m; cp $R/good.unit $U; go good $m
done
cp $R/good.unit $U.4711.tmp; go tmp-left 0
# An edit of the package, and back; the same package elsewhere.
sed -i 's/3 \* s.r/4 * s.r/' $R/lib/src/lib.velt; go edited 0; go edited 1; go edited 0; sed -i 's/4 \* s.r/3 * s.r/' $R/lib/src/lib.velt; go back 0; ls $R/dunits | wc -l
# Two at once with none there.
U2=$R/d2units; export VELT_UNITS_DISK=$U2; (VELT_UNITS_MAKE=1 $V run union.velt > $R/o/p1.o 2>$R/o/p1.e &  VELT_UNITS_MAKE=1 $V run union.velt > $R/o/p2.o 2>$R/o/p2.e; wait); sleep 2; cmp $R/o/p1.o $R/o/p2.o && echo two at once same; ls $U2; go after 0
