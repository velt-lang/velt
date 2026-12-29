# Linux x86-64, disposable empty directory. Arguments are absolute paths.
# bash run.sh /source /target/release /cases /reference /path/to/icount /path/to/layout-pairs.py
# /cases holds w_castslot.velt and w_anyslot.velt. /reference holds their earlier
# executables and *-count.out files. The layout runner is the 32-pair lld test.
set -euo pipefail
: "${VELT_ZIG:?set VELT_ZIG to the pinned zig}"
here=$(realpath "$(dirname "$0")")
export VELT_STD=$1/std VELT_UNITS=off VELT_PREBUILT_HOOKS=0 VELT_BUILD_CACHE=off VELT_STD_OBJECT=0 VELT_CACHE_WARM=off
export RUNTIME_DIR=$2 REFERENCE=$4 ICOUNT=$5
unset VELT_THREADS
ulimit -c 0
mkdir in
cp "$3"/w_{castslot,anyslot}.velt in/
printf 'console.log("hi");\n' > in/plain.velt
python3 -u "$here/measure.py" plain w_castslot w_anyslot
taskset -c "${CPU:-4}" python3 -u "$here/clock.py" w_castslot w_anyslot
mkdir runtime
ln -s "$1" runtime/src
cp "$2/libvelt_support.a" runtime/
export LAYOUT_SYMBOL=velt_main
for name in w_{castslot,anyslot}-{llvm,cranelift}; do
    case "$name" in *-cranelift) export LAYOUT_CL=1;; *) export LAYOUT_CL=0;; esac
    for side in 0 1; do cp "$side/$name-count.out" "$side/$name..ir.out"; done
    python3 "$6" link "layout-$name" "0/$name" runtime/libvelt_support.a "1/$name" runtime/libvelt_support.a > "$name-layout.log"
    grep offsets "$name-layout.log"
done
for name in w_{castslot,anyslot}-{llvm,cranelift}; do
    echo "$name"
    taskset -c "${CPU:-4}" python3 "$6" time "layout-$name" > "$name-layout-time.log"
    tail -2 "$name-layout-time.log"
done
