#!/bin/bash
# -g release build of the prototype driver (preview velt without #5317, which builds -g), then
# callgrind of 1 and 2 fast renders of large-table-1k and deep-tree... large-table-1k only here
cd ~/velt-build/s665/sx
export VELT_STD=/home/andy/velt/branches/s643-prev/std VELT_HOME=/home/andy/velt-build/s665/phome
timeout 3000 ~/velt-build/s643/prev/bin2/velt build experiments/velt-real/main3.ts --release -g -o ~/velt-build/s665/main3g > ~/velt-build/s665/main3g-build.txt 2>&1
echo "build exit=$?"
cd ~/velt-build/s665
for n in; do
  setsid timeout 1800 valgrind --tool=callgrind --callgrind-out-file=cgf-$n.out ./main3g pout large-table-1k $n fast 0 > cgf-$n.txt 2>&1 < /dev/null
done
echo PROTOG-END
