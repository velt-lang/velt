# ab.sh <prog chat|hello> <rounds> <A|B|C ...>: the same one-line edit built by each in turn; rows to ab/<prog>.<who>.<round>
P=$1; N=$2; shift 2; O=/home/user/build/ab; mkdir -p $O/out
envof(){ unset VELT_STD_OBJECT VELT_STD VELT_BUILD_CACHE VELT_ZIG VELT_UNITS VELT_CLI VELT_COMPILER VELT_NATIVE_FROM_SOURCE CARGO_TARGET_DIR; case $1 in
 A) T=/home/user/branches/v060; V=/home/user/build/v060/x/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt; export VELT_HOME=/home/user/build/v060/home;;
 S) T=$(cat $O/B.tree); V=/home/user/build/gp/relB/velt; export VELT_HOME=$O/homeB VELT_STD=$T/std VELT_NATIVE_FROM_SOURCE=1 VELT_CLI=/home/user/build/cli/start3/velt-cli/velt VELT_COMPILER=/home/user/build/gp/relB/velt VELT_STD_OBJECT=0;;
 *) T=$(cat $O/$1.tree); V=$O/inst$1/bin/veltc; export VELT_HOME=$O/home$1 VELT_NATIVE_FROM_SOURCE=1 VELT_CLI=/home/user/build/cli/start3/velt-cli/velt VELT_COMPILER=$O/inst$1/bin/veltc;; esac; }
if [ $P = chat ]; then D=bench/chat/velt; F=server.velt; L='116s/0;/0 + %s;/'; else D=examples; F=http_hello.velt; L='s/counter.add(1);/counter.add(%s);/'; fi
for w in $*; do envof $w; cd $T/$D; cp $F $O/$w.$P.orig; $V build $F -o $O/out/$P$w > $O/$P.$w.first 2>&1 || { echo "$w fails"; tail -5 $O/$P.$w.first; }; done
for i in $(seq 1 $N); do for w in $*; do envof $w; cd $T/$D; cp $O/$w.$P.orig $F; sed -i "$(printf "$L" $((i+1000)))" $F; $V build $F -o $O/out/$P$w --timings > $O/$P.$w.$i 2>&1; echo "$?" > $O/$P.$w.$i.rc; cp $O/$w.$P.orig $F; done; done
