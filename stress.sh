S=28f44be40a; bad=0; n=0; end=$(($(date +%s)+75))
while [ $(date +%s) -lt $end ]; do for p in done held left leftheld; do for m in debug release; do
 [ $m = debug ] && export VELT_DEBUG_ALLOC=1 || unset VELT_DEBUG_ALLOC
 VELT_THREADS=8 timeout 20 out-$S/$p-$m.exe > st.txt 2> st.err </dev/null; c=$?; n=$((n+1))
 if [ $c != 0 ] || ! cmp -s st.txt out-$S/$p-$m-8.txt || grep -q debug-alloc st.err; then bad=$((bad+1)); echo "BAD $p $m exit $c"; diff st.txt out-$S/$p-$m-8.txt | head -4; grep -m2 debug-alloc st.err; fi
done; done; done; echo "runs $n bad $bad"
