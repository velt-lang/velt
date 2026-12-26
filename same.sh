: "${VELT:?the compiler}" "${VELT_STD:?its std}" "${WORK:?a directory with a copy of programs/ in it}"; V=$VELT; R=$WORK/programs; export VELT_STD VELT_BUILD_STAMP=off; cd $R/app
clean() { grep -vE '^velt-units:' "$1" | sed '/^$/d'; }
run() { # <out> <units> <program>
  if [ $2 = whole ]; then VELT_HOME=$R/hw VELT_BUILD_CACHE=$R/cw VELT_UNITS=off timeout 200 $V run $3.velt > $1.o 2> $1.e; else
  VELT_HOME=$R/hu VELT_BUILD_CACHE=$R/cu VELT_UNITS=2 VELT_UNITS_DISK=$R/units VELT_UNITS_MAKE=1 VELT_UNITS_PACKAGES=all VELT_UNITS_SAY=1 timeout 200 $V run $3.velt > $1.o 2> $1.e; fi
  echo "rc=$?" >> $1.o; }
mkdir -p $R/o
for f in ${1:-*.velt}; do n=${f%.velt}; [ $n = package ] && continue
  run $R/o/$n.w whole $n; run $R/o/$n.1 units $n; run $R/o/$n.2 units $n
  s=same; for i in 1 2; do cmp -s $R/o/$n.w.o $R/o/$n.$i.o || s="OUT$i"; [ "$(clean $R/o/$n.w.e)" = "$(clean $R/o/$n.$i.e)" ] || s="$s ERR$i"; done
  echo "$n: $s $(tail -n 1 $R/o/$n.w.o) | $(grep -oE 'checked with the program: .*' $R/o/$n.2.e | head -n 1) $(grep -c 'loaded from disk' $R/o/$n.2.e) loads"
done
