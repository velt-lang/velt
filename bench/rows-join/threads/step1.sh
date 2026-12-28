cd /home/user/b9; S=$(dirname $(find $PWD/scale/app100000 -name main.velt)); T="VELT_TRIAL_CATCH=1 VELT_TRIAL_THREADS=1 VELT_TRIAL_MOVE=1"
v(){ echo "$1:VELT_TRIAL_PUT=$2,$(echo $T | tr ' ' ,),VELT_TRIAL_CHUNK=$3$4"; }
sleep 15; python3 thr.py tx 15 service99 plain:VELT_TRIAL_CATCH=1 $(v copy4 4 262) $(v own2 2 525 ,VELT_TRIAL_OWN=1) $(v own4 4 262 ,VELT_TRIAL_OWN=1); python3 thr.py tx 15 service20 plain:VELT_TRIAL_CATCH=1 $(v copy4 4 52) $(v own4 4 52 ,VELT_TRIAL_OWN=1)
echo CLOCK END
cd $S; env HOME=/home/user/b9/coldh/thr-tx TMPDIR=/home/user/b9/tmp VELT_BUILD_STAMP=off VELT_CACHE_WARM=off VELT_TRIAL_COUNT=1 /home/user/b9/pk/tx/bin/veltc check main.velt 2>&1 | grep "^count"; cd /home/user/b9
bash vir2.sh tx $S main.velt $PWD/out/th/big.0 VELT_TRIAL_CATCH=1; stat -c %s out/th/big.0; for r in 1 2; do bash vir2.sh tx $S main.velt $PWD/out/th/big.4 $T VELT_TRIAL_PUT=4 VELT_TRIAL_CHUNK=262 VELT_TRIAL_OWN=1; cmp out/th/big.0 out/th/big.4 && echo "big run $r same bytes"; done; truncate -s 0 out/th/big.0 out/th/big.4 out/th/big.0.bin out/th/big.4.bin
echo VIR END
export VELT_TRIAL_THREADS=1 VELT_TRIAL_MOVE=1 VELT_TRIAL_DRY=1 VELT_TRIAL_OWN=1 J=2; VELT_TRIAL_CHUNK=1 python3 putthr.py tx own1 4 1 > /dev/null 2>&1; python3 thrsum.py own1; echo; VELT_TRIAL_CHUNK=4 python3 putthr.py tx own4 4 1 > /dev/null 2>&1; python3 thrsum.py own4; echo STEP1 END
