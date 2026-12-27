cd /home/user/w/srt
VELT_STD=/home/user/branches/onmain/std VELT_BUILD_STAMP=off VELT_BUILD_CACHE=off /home/user/w/target-base/debug/velt build --release perf.velt -o p_ours 2>&1 | grep error -A5
ir(){ valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 | grep "I *refs" | tr -dc '0-9 ' | awk '{print $2}'; }
for a in "num 20000 5" "str 20000 5" "strp 20000 5" "obj 20000 5" "num 5 20000" "numcap 5 20000" "str 5 20000" "obj 5 20000" "obj 15 20000" "str 15 20000" "obj 2 20000"; do m=$(ir ./p_main $a); o=$(ir ./p_ours $a); echo "$a main $m ours $o $(python3 -c "print(round(100*($o/$m-1),2))")%"; done
ls -la p_main p_ours
