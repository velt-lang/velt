"""Final ELF trial. Program definitions take precedence over weak fallback definitions."""
from pathlib import Path
import csv
import gzip
import json
import os
import re
import subprocess
import sys
import imports
import inventory
import rare_source
import rare_key
from rare_object import static_name, prototype, signature
from rare_plan import inputs
from build import root

node = "_V3stdP4langP5hooksP11sched__nodeN8nodePoll"
compact = os.getenv("SIZE_COLD") == "1"
folder = root / ("weak-size" if compact else "weak")
folder.mkdir(exist_ok=True)


def process_words():
    # Process statics shared only in a whole executor build have private
    # identities otherwise. Use the same names as static_atomic.rs.
    table = Path(os.environ["S"]) / "crates/velt_common/src/std_hooks"
    body = (table / "prebuilt.rs").read_text().split("const EXECUTOR_STATICS:", 1)[1]
    hooks = table.with_suffix(".rs").read_text()
    source = (root / "install/std/lang/hooks/process_statics.velt").read_text()
    for key in re.findall(r'"(\w+)"', body.split("];")[0]):
        name = re.search(r'\b' + key + r' => lang_hooks_process_statics, "(\w+)"', hooks)[1]
        width = int(re.search(r'const '+name+r' = new Atomic<u(\d+)>\(0\)', source)[1])
        i = 0xcbf29ce484222325
        for b in f"std/lang/hooks/process_statics::{name}:U{width}".encode():
            i = ((i ^ b) * 0x100000001b3) & ((1 << 64)-1)
        yield "velt_process_" + key, f"velt_word_{i:016x}", "00"*(width//8)


def prepare():
    source = next(p for p in (root/"hooks-rare").glob("*.ll")
                  if "velt_hook_sched_box" in p.read_text() and p.read_text().count("invoke ") < 100)
    data = source.read_text()
    manifest = next((root / "rare/lib/hooks").glob("*/lang_hooks_sched.manifest")).read_text()
    values = dict(re.findall(r"^static (velt_word_\w+) ([a-f0-9]+)$", manifest, re.M))
    tls = {int(i): (int(bits), int(x, 16)) for i,bits,x in
           re.findall(r"^tls velt_tls_(?:get|set)_(\d+)_(\d+)_([0-9a-f]+)$", manifest, re.M)}
    for old, new, value in process_words():
        data = data.replace('@"'+old+'"', '@"'+new+'"')
        values[new] = value
    words = {}
    def global_decl(m):
        line, k = m[1], imports.name(m[2])
        if k.startswith("velt_word_"):
            if k not in values:
                assert data.count(m[2]) == 1, k
                return ""
            key = static_name(k, values[k])
            words[k] = key
            value = bytes.fromhex(values[k])
            init = "".join(f"\\{b:02X}" for b in value)
            return f'@{key} = weak hidden global [{len(value)} x i8] c"{init}", align {len(value)}'
        if k.startswith("velt_tls_data_"):
            if int(k[14:]) not in tls:
                assert data.count(m[2]) == 1, k
                return ""
            bits, val = tls[int(k[14:])]
            assert f"global i{bits}," in line, line
            return line.replace("external hidden", "weak hidden").replace(
                f"global i{bits},", f"global i{bits} {val},")
        return line.replace(" = private global ", " = weak hidden global ")
    data = imports.global_.sub(global_decl, data)
    data = re.sub(r'@"(velt_word_[0-9a-f]+)"', lambda m: "@" + words[m[1]], data)
    data = re.sub(r'@"velt_obj_(_V3stdP4langP5hooksP\d+sched\w+)"', r'@"\1"', data)
    def fallback(m):
        s, k = m[1], imports.name(m[2])
        if inventory.eligible(k) or k.startswith("std_sched_"):
            return re.sub(r"^define (?:internal |dso_local |hidden )", "define weak hidden ", s)
        return s
    data = imports.definition.sub(fallback, data)
    if compact:
        # Keep clang at -O3. Only the marked definitions get a size attribute.
        def size_mark(m):
            line = m[0]
            if not re.search(r"\b(cold|noinline)\b", line):
                return line
            return re.sub(r"(?= personality | \{$)", " optsize", line, count=1)
        data, n = re.subn(r"^define .*\{$", size_mark, data, flags=re.M)
        assert n and "minsize" not in data
        for line in data.splitlines():
            if line.startswith("define "):
                assert (" optsize" in line) == bool(re.search(r"\b(cold|noinline)\b", line)), line
        original = (root / "weak/sections.ll").read_text()
        assert data.replace(" optsize", "") == original.split("\n@object_node_address =")[0]
        print("optsize definitions", data.count(" optsize"), flush=True)
    data += f'\n@object_node_address = hidden constant ptr @"{node}"\n'
    (folder/"sections.ll").write_text(data)
    args = source.with_suffix(".args").read_text().split()
    assert args[:2] == ["-O3","-c"] and "-ffunction-sections" in args
    obj = folder/"sections.o"
    subprocess.run(["timeout","-k5","300",os.environ["VELT_ZIG"],"clang",*args[:-3],
                    folder/"sections.ll","-o",obj], check=True)
    state = {imports.name(k): s for s,k in imports.global_.findall(data) if
             "weak hidden" in s or "rare_flag_" in s}
    (folder/"index.json").write_text(json.dumps(dict(state=state)))
    print("object bytes", obj.stat().st_size, "gzip", len(gzip.compress(obj.read_bytes(), mtime=0)))


def abi(header):
    return re.sub(r"\b(?:readonly|writeonly|noalias|nocapture|nonnull|noundef|dereferenceable\(\d+\)) ",
                  "", signature(header.replace("weak hidden ", "hidden ")))


def plan(name):
    dest = root / ("size-cut" if compact else "weak-cut") / name
    dest.mkdir(parents=True, exist_ok=True)
    values = rare_source.proof(name)
    assert not any(values[k] for k in ["isolates", "catchesPanics", *rare_source.test_only])
    ready = (folder/"sections.ll").read_text()
    general = {imports.name(k): s.split("\n",1)[0] for s,k in imports.definition.findall(ready)
               if s.startswith("define weak hidden ")}
    state = json.loads((folder/"index.json").read_text())["state"]
    with open("inventory.csv") as f:
        candidates = {r["function"] for r in csv.DictReader(f)
                      if r["program"] == name and r["status"] == "candidate"}
    selected = set()
    before = after = 0
    shared = set()
    addresses = 0
    for p in inputs(name):
        text = p.read_text()
        before += text.count("\n")
        unit = dest / (str(p.stat().st_size)+"-"+p.stem)
        unit.mkdir(exist_ok=True)
        (unit/"original").write_text(str(p.resolve()))
        def cut(m):
            body, k = m[1], imports.name(m[2])
            h = body.split("\n",1)[0]
            if "available_externally" in h or k not in general:
                return body
            if abi(h) != abi(general[k]):
                raise ValueError((k,h,general[k]))
            if k in candidates and signature(h) == signature(general[k].replace("weak hidden ", "hidden ")):
                selected.add(k)
                return prototype(h)
            return body.replace("define internal ", "define hidden ", 1)
        prepared = imports.definition.sub(cut,text)
        def share(m):
            line,k=m[1],imports.name(m[2])
            if k in state and " global " in line and "external " not in line and "available_externally " not in line:
                shared.add(k)
                return line.replace(" = private global ", " = hidden global ")
            return line
        prepared = imports.global_.sub(share,prepared)
        if re.search(r'^define [^@\n]+@"?velt_main"?\(',prepared,re.M):
            (unit/"entry").touch()
            prepared += "".join(f"\n@rare_flag_{k} = hidden constant i8 {v}\n" for k,v in values.items())
        if not addresses and re.search(r'^(?:define|declare) [^@\n]+@"'+node+r'"\(',prepared,re.M):
            prepared += f'\n@program_node_address = hidden constant ptr @"{node}"\n'
            addresses += 1
        (unit/"prepared.ll").write_text(prepared)
        after += prepared.count("\n")
    assert addresses == 1
    print(name, "moved", len(selected), "shared", len(shared), before, "to", after)
    (dest/"values.json").write_text(json.dumps(values))
    (dest/"object").write_text(str(folder/"sections.o"))
    (dest/"aliases").write_text("")
    (dest/"shared.json").write_text(json.dumps(sorted(shared)))
    (dest/"stamp").write_text(rare_key.inputs(dest))


if __name__ == "__main__":
    for name in sys.argv[1:]:
        prepare() if name == "object" else plan(name)
