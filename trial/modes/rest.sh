out=/home/user/rows/nt/all; cd /home/user/wci; export VELT_BUILD_CACHE=off
one() { f=$1; k=$(echo $f | tr '/ ' '__'); rm -f $2/$k.n; VELT_NOTES=$2/$k.n timeout 120 target/debug/velt-nt check $f > $2/$k.log 2>&1; echo "$? $f" >> $2/codes.txt; }
export -f one
cut -d' ' -f2 $out/codes.txt | sort > /home/user/rows/nt/have.txt
find tests/golden -name '*.velt' | sort | comm -23 - /home/user/rows/nt/have.txt | xargs -P 3 -I{} bash -c 'one {} '$out
echo rest done
