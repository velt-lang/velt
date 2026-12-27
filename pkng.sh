#!/bin/bash
# pkng.sh: rwh's release laid out like tc13, into tcl
cd /home/user/w; T=/home/user/w/tcn; export VELT_ZIG=$(cat zigpath); unset VELT_STD
python3 -c "import shutil; shutil.rmtree('$T',ignore_errors=True)"; mkdir -p $T/bin $T/lib; cp r/ngr/velt $T/bin/veltc; cp r/ngr/libvelt_support.a $T/lib/; cp -R reng/std $T/std; find $T/std -name '*.test.velt' -type f -delete
export VELT_BUILD_CACHE=off; for k in hooks generator-host std-snapshot std-unit; do $T/bin/veltc cache $k --out $T/lib/$(case $k in generator-host) echo generate-host;; *) echo $k;; esac) > run/pkng.log 2>&1 || echo "review pkng $k FAILED" >> run/b10l/steps; done; echo "review pkng packed" >> run/b10l/steps
