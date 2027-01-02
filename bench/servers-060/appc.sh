# appc.sh <side>: shop-api with the compiler /root/r/vb/<side>, batch 54's std and packages
S=/root/r/s/$1; mkdir -p $S/{out,tmp,home,run,app}; cp -r /root/velt-branches/b54/examples/apps/shop-api $S/app/; cd $S/app/shop-api; rm -f velt.lock.json
sed -i 's#\.\./\.\./\.\./packages#/root/velt-branches/b54/packages#' package.velt
VS=/root/velt-branches/b54/std VH=$S/home VB=/root/r/vb/$1/velt bash /root/r/v.sh build --release -o $S/out/shop-api src/main.velt 2>&1 | tail -5
