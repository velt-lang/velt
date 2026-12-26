# all.sh <sha>: every short program of my reports on the built head: with std's objects filled by one program and used by the next, against what Node prints
R=/home/user/runner; H=$1; W=$R/er/all-$H; N=/home/user/branches/next; mkdir -p $W/cache $W/home; export VELT_STD=$N/std VELT_ZIG=$(cat $R/zig.path) VELT_DEBUG_ALLOC=1 VELT_HOME=$W/home VELT_BUILD_CACHE=$W/cache; V=/home/user/build/next/debug/velt
export VELT_CAN_THROW=strict
one() { n=$1; f=$2; want=$3; h=$4; r=$5; mkdir -p $W/$n$h$r; cd $W/$n$h$r; VELT_PREBUILT_HOOKS=$h timeout 100 $V run $r $f > out 2> err; x=$?; if [ $x = 0 ] && diff -q out $want > /dev/null; then echo "$n $h$r ok"; else echo "$n $h$r BAD exit $x $(grep -aoE -m1 'ICE.{0,90}|fn#.{0,90}|error: .{0,90}' err) $(head -c 60 out | tr '\n' ' ')"; fi; }
export -f one; export R H W N V
G=$N/tests/golden
for g in proxy_array_alias_table array_trap_replaces_field proxy_reflect proxy_array_read_methods overload_any_fields generic_union_written_flat any_generator_return_delegate proxy_text_subclass; do echo "$g $G/lang/$g.velt $G/lang/$g.out"; done > $W/list
for g in console_format_throws console_format_value hook_writes_borrowed_param_noinline; do echo "$g $G/std/$g.velt $G/std/$g.out"; done >> $W/list
for p in u1 u5 u6 u7 y1 y4 y7 w1; do cp $R/er/sm/$p.velt $W/$p.mts; node --no-warnings --experimental-transform-types $W/$p.mts > $W/$p.node; echo "$p $R/er/sm/$p.velt $W/$p.node"; done >> $W/list
sed 's/$/ fill/' $W/list | xargs -P3 -L1 bash -c 'one "$@"' _ > $W/res; sed 's/$/ 1/' $W/list | xargs -P3 -L1 bash -c 'one "$@"' _ >> $W/res
refused() { mkdir -p $W/$1; cd $W/$1; timeout 100 $V run $R/er/sm/$1.velt > out 2> err; x=$?; if [ $x = 1 ] && grep -q "$2" err; then echo "$1 refused ok"; else echo "$1 BAD exit $x, wanted the error: $2"; fi; }
for x in x1 x2 x3; do refused $x 'changes after the handler is installed'; done >> $W/res
echo "ERRS $H short programs: $(grep -c ' ok$' $W/res) ok, $(grep -c BAD $W/res) bad: $(grep BAD $W/res | cut -c1-130 | tr '\n' ';')"
