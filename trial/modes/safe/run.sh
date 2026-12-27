cd /home/user/rows/nt/safe; V=/home/user/wci/target/debug/velt; export VELT_BUILD_CACHE=off VELT_DEBUG_ALLOC=1
f=$1; b=${f%.ts}; n=${b%.*}; cp $f $b.velt; o=/home/user/rows/nt/safe/prog-$$
for m in "" --release; do
 $V build $m $b.velt -o $o > $b.log 2>&1; r=$?
 if [ $r != 0 ]; then echo "$b [$m] refused: $(grep -a error $b.log | head -1 | cut -c1-150)"; continue; fi
 timeout 60 $o > $b.out 2> $b.err; r=$?
 cmp -s $b.out $n.node && [ $r = 0 ] && [ ! -s $b.err ] && echo "$b [$m] same" || echo "$b [$m] DIFFERS rc=$r $(tr '\n' '|' < $b.out | cut -c1-120) $(head -c 200 $b.err)"
done
