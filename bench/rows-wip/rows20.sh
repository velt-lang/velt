. /home/user/b9/env.sh; cd $D
until grep -q guidedend rows19.out; do sleep 1; done
ONLY=todo-api TAG=-re python3 batch.py ub 15 1 9 b16=b16=tb16 b16+p=b16=tb16; echo "rows rc=$?"
for x in b16 b16 b15 b16pgo; do H=$D/wu/$x-$RANDOM; mkdir -p $H; s=$(date +%s.%N); env -i PATH=$PATH HOME=$H VELT_ZIG=$VELT_ZIG TMPDIR=$TMPDIR VELT_NATIVE_FROM_SOURCE=1 HTTPS_PROXY=$HTTPS_PROXY SSL_CERT_FILE=$SSL_CERT_FILE pk/$x/bin/velt cache warm > $H/out 2>&1; echo "warm-up $x rc=$? $(python3 -c "import time;print(round(time.time()-$s,1))") s | $(grep warmed $H/out)"; done; echo reend
