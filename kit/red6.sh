S=$S; . $S/env.sh; cd $B/cback; export CARGO_TARGET_DIR=/home/user/vb/fixk VELT_BUILD_CACHE=$S/map-tests-cache; find crates -name '*.rs' -exec touch {} +
t() { cargo test --workspace --test std_known below_std 2>&1 | grep -E "^test (state|result)|panicked|^error|no \`" -A2| cut -c1-300; }
python3 - <<'P'
p='crates/velt_sema/src/module_state.rs'; s=open(p).read(); a=s.index('    let c_calls ='); b=s.index(';',a)+1
open(p,'w').write(s[:a]+'    let c_calls = exported;'+s[b:])
P
echo "== functions given to C not asked"; t; git checkout -q -- crates; touch crates/velt_sema/src/module_state.rs; echo "== mended"; t; VELT_GOLDEN=callback_state cargo test --workspace --test golden 2>&1 | grep -E "^test golden \.|FAILED|mismatch"; git status --short
