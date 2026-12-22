# relbuild.sh <side> <ref>: export and release-build one side the way run_vs_ref.py does
set -e
cd /home/user/velt
python3 - "$1" "$2" <<'P'
import sys, os
sys.path.insert(0, "/home/user/velt/bench")
import run_vs_ref as r
side, ref = sys.argv[1:]
w = "/home/user/b/rows"
r.export(ref, f"{w}/{side}")
print(r.build(f"{w}/{side}", f"{w}/target-{side}"))
P
