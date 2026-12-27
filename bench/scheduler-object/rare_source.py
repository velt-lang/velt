"""Generate a fact-reading executor in a disposable copy. Preserve the compiler's checks."""
from pathlib import Path
import json
import re
import sys
import os

from build import root
import facts
import rare_key

query = re.compile(r'stdUsed\("([A-Za-z0-9_-]+)"\)')
text = (Path(os.environ["S"]) / "crates/velt_common/src/std_hooks/prebuilt.rs").read_text()
test_only = set(re.findall(r'"(\w+)"', text.split("pub const TESTS_ONLY:", 1)[1].split("];")[0]))
assert len(test_only) == 4


def names():
    return json.loads((root / "rare-keys.json").read_text())


def source(check=False):
    keys = set()
    assert (root / "rare/bin/veltc").read_bytes() == (root / "install/bin/veltc").read_bytes()
    seen = set()
    for path in (root / "rare/std/lang/hooks").glob("sched*.velt"):
        local = set()

        def rewrite(m):
            key = m[1]
            if key in test_only:
                return m[0]
            assert key.isidentifier()
            local.add(key)
            return f"({m[0]} && rare_read_{key}())"

        lines = [s if s.strip().startswith(("//", "*", "/*")) else query.sub(rewrite, s)
                 for s in (root / "install/std/lang/hooks"/path.name).read_text().splitlines(keepends=True)]
        if local:
            keys.update(local)
            seen.add(path)
            expected = "".join(lines) + "".join(
                f"\ndeclare function rare_read_{k}(): bool;\n" for k in sorted(local))
            if not check:
                path.write_text(expected)
            assert path.read_text() == expected
    for path in (root / "install/std").rglob("*.velt"):
        copy = root / "rare/std" / path.relative_to(root / "install/std")
        if copy not in seen:
            assert path.read_bytes() == copy.read_bytes()
    (root / "rare-compiler").write_text(rare_key.compiler("install"))
    print("readers", sorted(keys), flush=True)
    (root / "rare-keys.json").write_text(json.dumps(sorted(keys)))


def read(path):
    text = path.read_text()
    for k in names():
        fn = "rare_read_" + k
        text = text.replace('@"' + fn + '"', '@' + fn)
        if "@" + fn not in text:
            continue
        decl = re.compile(r'^declare (?:zeroext )?i8 @' + fn + r'\(\).*$', re.M)
        text, n = decl.subn(f"""@rare_flag_{k} = external hidden constant i8
define internal i8 @{fn}() alwaysinline nounwind {{
  %answer = load i8, ptr @rare_flag_{k}, align 1
  ret i8 %answer
}}""", text)
        assert n == 1, (fn, n)
    path.write_text(text)


def proof(program):
    data = (root / (program + ".probe.ll")).read_bytes()
    assert b"PROBE-control" in data
    keys = sorted(set(names()) | test_only)
    expected = {k: int(("PROBE-"+k).encode() in data) for k in keys}
    actual = set(json.loads((root / (program + ".facts")).read_text()))
    assert expected == {k: int(k in actual) for k in keys}
    assert set(keys) == set(json.loads((root / (program + ".asked")).read_text()))
    return expected


def prove(programs):
    facts.facts = sorted(set(names()) | test_only)
    for program in programs:
        facts.probe([program])
        (root / (program + ".asked")).write_text(json.dumps(facts.facts))
        print(program, proof(program))


if __name__ == "__main__":
    if sys.argv[1] in ("source", "check"):
        source(sys.argv[1] == "check")
    elif sys.argv[1] == "read":
        read(Path(sys.argv[2]))
    else:
        prove(sys.argv[1:])
