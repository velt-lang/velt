#!/bin/bash
# stages.sh <prog> <tc>: stages of an edit's build, whole sema breakdown
cd /home/user/w; export VELT_ZIG=$(cat zigpath) VELT_HOME=/home/user/w/fbd/home VELT_BUILD_STAMP=off; unset VELT_STD; p=$1; t=$2
d=st-$t; python3 -c "import shutil; shutil.rmtree('/home/user/w/$d',ignore_errors=True)"; mkdir -p $d; cp fbd/hello/$p.velt $d/p.velt; cp fbd/hello/a.txt $d/ 2>/dev/null; cd $d
VELT_BUILD_CACHE=$PWD/c ../$t/bin/veltc build p.velt -o a >/dev/null 2>&1; echo 'console.log("edited");' >> p.velt
VELT_SEMA_TIMINGS=1 VELT_BUILD_CACHE=$PWD/c ../$t/bin/veltc build --timings p.velt -o a > log 2>&1
grep -vE " [0-3]\.[0-9]* ms" log
