set -euo pipefail
lib=(-lutil -lrt -lpthread -lm -ldl -lc)
for side in old new; do
  for name in w_{castslot,casthot}-{llvm,cranelift}; do
    f=$side/$name
    timeout -k 2 25 cc -fuse-ld=lld -Wl,--threads=1 -pie -Wl,--gc-sections -s "$f.o" "$f.entry.o" -static-libgcc -Wl,--as-needed "${lib[@]}" "$side/libvelt_support.a" "${lib[@]}" -Wl,--no-as-needed -Wl,--symbol-ordering-file="$side/order" -Wl,--no-warn-symbol-ordering -Wl,-Map="$f.map" -o "$f.link"
    cmp "$f" "$f.link"
    grep -E ' _V1[BC]M4size$| velt_main$' "$f.map"
  done
done
