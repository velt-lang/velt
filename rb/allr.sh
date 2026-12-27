#!/bin/bash
cd /home/user/w/rb; B=../reng/bench/regex; : > rows.txt
./runr.sh short.velt test exec global replace splitk replacek split new >> rows.txt 2>&1
./runr.sh $B/lines.velt $(awk '{print $2}' lines.txt) >> rows.txt 2>&1
./runr.sh $B/long.velt $(awk '{print $2}' long.txt) >> rows.txt 2>&1
./runr.sh $B/string_methods.velt >> rows.txt 2>&1; ./runr.sh $B/deep_copy.velt >> rows.txt 2>&1
echo "review rows done" >> ../run/b10l/steps
