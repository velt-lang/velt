"""Whole-program compiler probe. No executable produced or run here."""
import json
import os
from pathlib import Path
import shutil
import sys

from build import env, inputs, new, root, run

special = "handedRejections"
facts = ["extraSource", "fetch-pool-reactor", "foreignCalls", special, "inputInPoll",
         "yields", "nodeTimers", "catchesPanics"]


def specialize():
    # A separate installation and cache key. No program which can reach
    # transfer() may use this pair. Keep the general pair for those.
    file = root / "solo/std/lang/hooks/sched_node_handed.velt"
    src = file.read_text()
    mark = 'noteStdUse("handedRejections");'
    assert src.count(mark) == 1
    file.write_text(src.replace(mark, 'noteStdUse("noTransferProbe");'))


def probe(names):
    copy = root / "fact-std"
    if not copy.exists():
        shutil.copytree(root / "install/std", copy)
    hook = copy / "lang/hooks/sched.velt"
    src = (root / "install/std/lang/hooks/sched.velt").read_text()
    needle = "  rl.blockOn(exec(), poll, state);"
    assert src.count(needle) == 1
    # Each live marker appears only in IR in which lowering answered yes.
    # An unconditional one verifies that this hook was compiled.
    marks = ['  console.log("PROBE-control");']
    marks.extend('  if (stdUsed("' + k + '")) { console.log("PROBE-' + k + '"); }' for k in facts)
    end = "  rl.finish(code);"
    assert src.count(end) == 1
    hook.write_text(src.replace(needle, "\n".join([*marks, needle])).replace(
        end, "\n".join([*marks, end])))
    e = dict(env("base", root / "fact-home"), VELT_STD=str(copy), VELT_PREBUILT_HOOKS="0")
    benches = Path(os.environ["S"]) / "bench/async"
    for name in names:
        f = root / "new" / inputs[name] if name in inputs else next(benches.rglob(name + ".velt"))
        log = root / (name + ".probe.ll")
        run([new, "build", "--release", "--emit=llvm", f], e, f.parent, log)
        text = log.read_text()
        if "PROBE-control" not in text:
            # Synchronous channels can link the pair for its thread hook
            # without a blockOn or finish call. Probe from the exit hook.
            sync = root / "fact-std-sync"
            if not sync.exists():
                shutil.copytree(root / "install/std", sync)
            path = sync / "lang/hooks/out_hooked.velt"
            original = (root / "install/std/lang/hooks/out_hooked.velt").read_text()
            entry = "export function flushForExit(): void {"
            assert original.count(entry) == 1
            path.write_text(original.replace("hookCall, inline", "hookCall, inline, stdUsed")
                            .replace(entry, "\n".join([entry, *marks])))
            run([new, "build", "--release", "--emit=llvm", f],
                dict(e, VELT_STD=str(sync)), f.parent, log)
            text = log.read_text()
        assert "PROBE-control" in text, log
        enabled = [k for k in facts if "PROBE-" + k in text]
        print(name, "enabled", enabled, "absent", sorted(set(facts) - set(enabled)), flush=True)
        (root / (name + ".facts")).write_text(json.dumps(enabled))


def verify(name):
    enabled = json.loads((root / (name + ".facts")).read_text())
    if special in enabled:
        raise ValueError(f"{name} requires the general object")


if __name__ == "__main__":
    if sys.argv[1:] == ["specialize"]:
        specialize()
    else:
        probe(sys.argv[1:])
