# cg.sh <install> <program> <out>: an edited build under callgrind, by the unit
. /home/user/b/inst/ie.sh /home/user/b/inst/$1 $1; export VELT_UNITS=${U:-always}; mkdir -p /home/user/b/inst/w_$1; cd /home/user/b/inst/w_$1
for i in 1 2; do (echo "// $i"; cat $2) > p.velt; $T/bin/veltc build -v p.velt -o p > log 2>&1 || tail -3 log; done; grep -E "velt: (lower|total)|std lines" log
(echo "// cg"; cat $2) > p.velt; valgrind --tool=callgrind --callgrind-out-file=$3 $T/bin/veltc build p.velt -o p > /dev/null 2>&1; callgrind_annotate --inclusive=yes $3 > $3.txt 2>/dev/null
