# one line whenever tasks waited on the disk for more than 1 s of the last 10; ends when b17's rows do
O=$1
p=$(sed -n 's/^full.*total=//p' /proc/pressure/io)
until grep -qE "B17END|FAILED" $O; do sleep 10; n=$(sed -n 's/^full.*total=//p' /proc/pressure/io); d=$(((n-p)/1000)); p=$n; [ $d -gt 1000 ] && echo "$(date -u +%T) all waited on the disk $d ms of 10 s"; done; echo IOWEND
