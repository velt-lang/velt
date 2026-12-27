"""Join function and call-site marks in two sets of LLVM modules by original symbol."""
from collections import defaultdict, Counter
from pathlib import Path
import re
import sys
import imports

flags = re.compile(r"\b(alwaysinline|inlinehint|noinline|cold|minsize|optsize|fastcc|coldcc|ccc|cc \d+)\b")
visibility = re.compile(r"\b(internal|dso_local|hidden|available_externally|linkonce_odr|private)\b")
direct = re.compile(r"\b(?:call|invoke)\b[^@\n]*(" + imports.sym + r")\(")
programs = ("fanout_all", "inline_all_await_element", "all_small_runtime",
            "all_converted_first", "all_started")


def key(s):
    return imports.name(s).removeprefix("velt_import_").removeprefix("velt_obj_")


def extract(files, selector):
    defs, calls, linkage = (defaultdict(set) for _ in range(3))
    for f in files:
        text = f.read_text()
        attrs = dict(re.findall(r"^attributes (#\d+) = \{ (.*) \}", text, re.M))

        def marks(s):
            line = re.sub(r"#\d+", lambda m: attrs.get(m[0], ""), s)
            return " ".join(sorted(set(flags.findall(line)))) or "-"

        for b, k in imports.definition.findall(text):
            head, *rest = b.splitlines()
            name = key(k)
            if selector in head:
                defs[name].add(marks(head))
                linkage[name].add(" ".join(visibility.findall(head)))
            for line in rest:
                if m := direct.search(line):
                    calls[name, key(m[1])].add(marks(line))
    return defs, calls, linkage


def compare(name, obj):
    own = extract((Path("remarks") / name).glob("*.ll"), "")
    imp = extract((Path("automatic-word") / (name+"-word-320-ir")).glob("*.ll"), "available_externally")
    print(name)
    for title, other in (("import", imp), ("object", obj)):
        for idx, label in enumerate(("functions", "sites", "linkage")):
            common = own[idx].keys() & other[idx].keys()
            if idx == 1:
                common = {k for k in common if k[1] in other[0]}
            diffs = Counter()
            print(title, label, len(common), "/", len(other[idx]))
            for k in sorted(common):
                a, b = own[idx][k], other[idx][k]
                if a != b:
                    diffs[tuple(sorted(a)), tuple(sorted(b))] += 1
                    if idx != 2:
                        print("DIFF", k, a, b)
            print("changed", diffs)
    for k in sorted(imp[0].keys() - own[0].keys()):
        if "sched" in k:
            print("absent in own", k, imp[0][k])


if __name__ == "__main__":
    obj = extract([Path(sys.argv[1])], "")
    for name in programs:
        compare(name, obj)
