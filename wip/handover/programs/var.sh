# var.sh name : builds with std1 and prints the short rows beside main
VELT_STD=/home/user/w/srt/std1 VELT_BUILD_STAMP=off VELT_BUILD_CACHE=off /home/user/w/target-base/debug/velt build --release /home/user/w/srt/perf.velt -o /home/user/w/srt/p_ex 2>&1 | grep error -A5
ir(){ valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 | grep "I *refs" | tr -dc '0-9 ' | awk '{print $2}'; }
echo -n "$1: "; for a in "str 5 4000" "str 15 4000" "obj 5 4000" "obj 15 4000" "obj 5000 4" "str 5000 4" "num 5 4000"; do m=$(ir /home/user/w/srt/p_main $a); o=$(ir /home/user/w/srt/p_ex $a); echo -n "[$a] $(python3 -c "print(round(100*($o/$m-1),1))")%  "; done; echo
