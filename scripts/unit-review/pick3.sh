# pick.sh <sha>...: cherry-picks in src4; a conflict in the unit's FORMAT line alone is set to 0xcc
cd $RV/src3; . $RV/id.sh
F=crates/velt_sema/src/units/codec/unit.rs
cont() { GIT_EDITOR=true git cherry-pick --continue >/dev/null 2>&1 || { git diff --cached --quiet && git cherry-pick --skip; }; }
for c in "$@"; do
  if ! git cherry-pick $c >/dev/null 2>&1; then
    u=$(git diff --name-only --diff-filter=U)
    if [ "$u" = $F ] && [ "$(git diff $F | grep -c '^++<<<<<<<')" = 1 ] && git diff $F | grep -A1 '^++<<<<' | grep -q 'FORMAT'; then python3 $RV/w/fixf.py; sed -i 's/\(FORMAT: .*\\x00\)\\x..\(";\)/\1\\xcc\2/' $F; git add $F; cont
    else echo "STOP at $c: $u"; exit 1; fi
  fi
  echo "ok $c $(git log -1 --format='%h %s')"
done
grep -n 'FORMAT: ' $F
