# the ten steps of hand.txt on Linux with a velt that says it is a release: a user's machine, nothing set but where things are
R=/home/user/r; T=$R/pay/trel; H=$R/pay/th; mkdir -p $H; cd $H
v(){ env -i HOME=$H PATH=/usr/bin:/bin:/usr/local/bin GIT_CONFIG_GLOBAL=$R/pay/gitconfig SSL_CERT_FILE=/root/.ccr/ca-bundle.crt ${S:+VELT_UNITS_SAY=1} ${E} $T/bin/velt "$@"; }
u(){ ls -la $H/.velt/*/v5/std-unit/own $H/.cache/velt/v5/std-unit/own 2>/dev/null | awk '{print $5,$9}' | grep -E 'unit|mark|tmp'; }
now(){ date +%s%N; }
echo "1: $(v --version)"; v new app --template api 2>&1 | tail -3; cd app; grep -A2 http-server package.velt; S=1
echo "3:"; a=$(now); v build 2>&1 | grep -E 'units|error|warn'; echo "$(( ($(now)-a)/1000000 )) ms"; sleep 15; echo "4:"; u
echo "5:"; for i in 1 2 3 4 5; do echo "console.log(\"x$i\");" >> src/main.velt; a=$(now); v build > $H/o 2>&1; echo "$(( ($(now)-a)/1000000 )) ms $(grep -E 'units|error' $H/o | grep -vE 'costs less|rounds' | tr '\n' '|')"; done
echo "6:"; E=VELT_UNITS_PACKAGES=off; for i in 1 2 3 4 5; do echo "console.log(\"y$i\");" >> src/main.velt; a=$(now); v build > $H/o 2>&1; echo "$(( ($(now)-a)/1000000 )) ms"; done; E=
echo "7:"; cp src/server.velt $H/s; echo 'const wrong: number = "text";' >> src/server.velt; S=; v check > $H/e1 2>&1; E=VELT_UNITS=off v check > $H/e2 2>&1; E=; cat $H/e1; cmp $H/e1 $H/e2 && echo same; cp $H/s src/server.velt; v check; echo "rc $?"; S=1
echo "9:"; for f in $(ls $H/.velt/*/v5/std-unit/own/*-*.unit $H/.cache/velt/v5/std-unit/own/*-*.unit 2>/dev/null); do case $f in $H/*) mv $f $H/old.unit;; esac; done; echo 'console.log("z");' >> src/main.velt; (v build -o a.out > $H/b1 2>&1 & v build -o b.out > $H/b2 2>&1 & wait); grep -h "in the background" $H/b1 $H/b2; sleep 15; u
