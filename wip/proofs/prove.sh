S=/tmp/claude-0/-home-user-velt/957fd14c-1904-5a17-b325-bc835a9637dd/scratchpad; V=/home/user/build/b/debug/velt; T=/home/user/branches/phones-android-kit; A=/home/user/aosp
export VELT_STD=$T/std VELT_ZIG=/home/user/zig/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
for m in "" --release; do
 for a in x86_64:x86_64::x64 aarch64:arm64:/q:arm64; do IFS=: read t r q n <<<$a
  $V build $T/tests/android/hello.velt --target $t-linux-android $m -o $A/root-$r/g/hello$m 2>&1 | grep ^error
  TMPDIR=/data/local/tmp chroot $A/root-$r $q /g/hello$m 2>/dev/null | cmp - <(sed "s/android arm64/android $n/" $T/tests/android/hello.out) && echo "hello $t $m ok"; done
 (timeout 500 python3 $S/libtest.py $V $T x86_64 $m > $S/lt-x$m.log 2>&1) & timeout 500 python3 $S/libtest.py $V $T aarch64 $m > $S/lt-a$m.log 2>&1; wait
 for l in a x; do echo "== $l $m $(grep -c ^ok $S/lt-$l$m.log) ok"; grep -vE "^ok" $S/lt-$l$m.log | cut -c1-600; done
done
