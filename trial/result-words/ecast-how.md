Run on Linux x86-64 in a disposable directory with old/ and new/ holding
each velt executable, std, libvelt_support.a and the corresponding
crates/velt_link/startup_order/linux.txt copied to order. Put the four
inputs under in/ and use a separate fresh VELT_HOME for each executable.
Set VELT_ZIG to the pinned zig. Build each from its own directory with
VELT_CACHE_WARM=off and VELT_STD pointing at that directory's std.

    ./velt build --release --backend "$backend" "$input" -o "$name"
    "./$name" > "$name-count.out"

Use the input's stem followed by a hyphen and cranelift or llvm as name.
Compare the two -count.out files. From the parent of old and new, with
$s pointing at this script directory, run the following.

    taskset -c 4 python3 "$s/ecast.py"
    bash "$s/ecast-map.sh"
    for p in w_castslot-cranelift w_casthot-cranelift w_casthot-llvm; do
        PROGRAM=$p taskset -c 4 python3 "$s/ecast-pebs.py" 41
    done

The map step requires the system linker and verifies the relink byte for
byte. The profile uses hardware user cycles on the child process. It
requires precise sampling on this CPU. Each annotated line shows the
share of samples at an instruction. This locates work, not the latency
of that instruction alone.
