cd /home/user/branches/onmain
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=false CARGO_TARGET_DIR=/home/user/w/target VELT_ZIG=$(cat /home/user/w/logs/zig.path) RUSTUP_TOOLCHAIN=1.99.0-x86_64-unknown-linux-gnu PATH=/home/user/w/wt:$PATH
cargo xtask precheck > /home/user/w/logs/pcv.log 2>&1; echo "precheck $?"; sed "s,\x1b[[][0-9;]*m,,g" /home/user/w/logs/pcv.log | grep -nE "^(error|warning)|FAILED" -A8 | head -50
export VELT_STD=$PWD/std VELT_BUILD_STAMP=off VELT_BUILD_CACHE=off VELT_CAN_THROW=strict
for f in any_object_rest any_frozen_array_reflect any_cast_failed_caught_record_view any_write_refused_tuple generic_record_write_stays plain_record_closure_stays constant_record_built_in_steps constant_record_beside_locals readonly_array_same_shape guard_tag_destructured symbol_text_caught_by_caller view_without_member_caught; do $CARGO_TARGET_DIR/debug/velt run tests/golden/lang/$f.velt 2>/dev/null | cmp - tests/golden/lang/$f.out && echo ok $f; done

cargo test -j 2 -p velt_vir --lib throw_sites 2>&1 | grep -E "^test |^error" 
cargo test -j 2 -p velt_sema --test lang_throws_climb_rounds 2>&1 | grep -E "^test |^error"
