#!/bin/bash
# chkb.sh <base|head> <file>: velt check's output kept under /home/user/w/chk.<side>
W=/home/user/w; s=$1; f=$2; o=$W/chk.$s/$(echo $f | tr / _); [ -s "$o" ] && [ $s = base ] && exit
if [ $s = base ]; then T=$W/target S=$W/sort H=$W/vh; else T=$W/target2 S=$W/all H=$W/vh2; fi
cd $W/sort; VELT_HOME=$H VELT_STD=$S/std timeout 60 $T/debug/velt check "$f" > $o 2>&1; echo "exit $?" >> $o; sed -i "s#$S/##g" $o
