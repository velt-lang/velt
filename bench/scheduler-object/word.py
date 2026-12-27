"""Immutable handover flag for the Linux measurement only. No fallback value."""
from pathlib import Path
import json
import re
import sys

from build import root

flag = "handedRejections"
symbol = "@velt_fact_handed"
read = "velt_read_handed"
decl = re.compile(r'^declare (?:zeroext )?i8 @"?' + read + r'"?\(\).*$', re.M)


def source():
    hooks = root / "word/std/lang/hooks"
    # The original stdUsed guard stays on the general object's path. No
    # assumption about library facts or mutable state is relaxed.
    needle = 'stdUsed("' + flag + '")'
    count = 0
    for p in hooks.glob("*.velt"):
        lines = p.read_text().splitlines(keepends=True)
        changed = False
        for i, line in enumerate(lines):
            if needle not in line or line.lstrip().startswith(("//", "*", "/*")):
                continue
            lines[i] = line.replace(needle, f"({needle} && {read}())")
            changed = True
            count += 1
        if changed:
            p.write_text("".join(lines) + f"\ndeclare function {read}(): bool;\n")
    assert count
    print(count, "guarded lines")


def replace_read(path):
    # A declaration used only between lowering and this wrapper. Its whole
    # definition is a load of the program's word, always inlined.
    src = path.read_text()
    helper = f"""{symbol} = external hidden constant i8
define internal i8 @{read}() alwaysinline nounwind {{
  %answer = load i8, ptr {symbol}, align 1
  ret i8 %answer
}}"""
    src = src.replace('@"' + read + '"', '@' + read)
    src, n = decl.subn(helper, src)
    if n != 1:
        raise ValueError(f"{path}: expected one declaration of the fact reader, got {n}")
    path.write_text(src)


def answer(name):
    proof = (root / (name + ".probe.ll")).read_bytes()
    if b"PROBE-control" not in proof:
        raise ValueError(f"{name}: whole-program lowering did not reach the control")
    actual = int(("PROBE-" + flag).encode() in proof)
    recorded = int(flag in json.loads((root / (name + ".facts")).read_text()))
    if actual != recorded:
        raise ValueError(f"{name}: conflicting whole-program answers")
    return actual


def define(text, name, value):
    if value != str(answer(name)):
        raise ValueError(f"{name}: missing or wrong value for {flag}")
    if not re.search(r'^define [^@\n]+@"?velt_main"?\(', text, re.M):
        return text
    # Only the unit containing velt_main defines the word.
    before = symbol + " = external hidden constant i8"
    after = symbol + " = hidden constant i8 " + value
    if before in text:
        return text.replace(before, after)
    return text + "\n" + after + "\n"


if __name__ == "__main__":
    if sys.argv[1] == "source":
        source()
    elif sys.argv[1] == "read":
        replace_read(Path(sys.argv[2]))
    else:
        path = Path(sys.argv[2])
        try:
            path.write_text(define(path.read_text(), sys.argv[3], sys.argv[4]))
        except ValueError as exc:
            sys.exit(str(exc))
