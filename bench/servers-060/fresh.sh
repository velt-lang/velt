# copies the servers of all sides at one time, side by side; b0 is a copy of a0
for p in bench shop-api todo-api; do for s in a0 b0 $NEW; do mkdir -p /root/r/s/$s/run; f=$s; [ $s = b0 ] && f=a0; cp --remove-destination /root/r/s/$f/out/$p /root/r/s/$s/run/$p; done; done; sync
