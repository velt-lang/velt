"""Build the two scheduler-only collections of candidate ELF sections, without any state."""
from pathlib import Path
import json
import re
import subprocess
import sys
import os
import gzip

import imports
import inventory
from build import root


def static_name(key, value):
    # velt_codegen_llvm/statics.rs: original internal atomic name before import_words.
    data = bytes.fromhex(value)
    h = 0xcbf29ce484222325
    for b in (data + len(data).to_bytes(4, "little") + int(key[10:], 16).to_bytes(8, "little")
              + bytes([1, 1])):
        h = ((h ^ b) * 0x100000001b3) & ((1 << 64)-1)
    return f".s.{h:016x}"


def signature(header):
    return re.sub(r"^define (?:(?:available_externally|linkonce_odr|internal|hidden|dso_local) )*",
                  "", header.rsplit(") ", 1)[0] + ")")


def prototype(header):
    return "declare hidden " + signature(header)


def fmt(k):
    return '@"' + k + '"'


def build(source, dest, manifest):
    text = source.read_text()
    dest.mkdir(exist_ok=True)
    words = {k: static_name(k, value) for k, value in
             re.findall(r"^static (velt_word_\w+) ([a-f0-9]+)$", manifest.read_text(), re.M)}
    assert words and len(set(words.values())) == len(words)
    text = text.replace('@"velt_obj__V', '@"_V')
    text = re.sub(r'@"(velt_word_[0-9a-f]+)"', lambda m: "@" + words.get(m[1], m[1]), text)
    # Alias only functions selected in the consumer. Calls from a ready body
    # name the program's symbol, so the callee can stay local to the program.
    definitions = {imports.name(k): body for body, k in imports.definition.findall(text)}
    all_refs = {k: set(map(imports.name, imports.symbol.findall(v)[1:]))
                for k, v in definitions.items()}
    decls = {imports.name(k): line for line, k in imports.declaration.findall(text)}
    constants = {imports.name(k): line for line, k in imports.global_.findall(text)}
    headers = {k: v.split("\n", 1)[0] for k, v in definitions.items()}
    helper = {k for k, h in headers.items() if k.startswith("rare_read_") or (
        k.startswith("velt.") and "alwaysinline" in h)}
    bodies = {}
    indices = {}
    required = set()
    for k, header in headers.items():
        if not inventory.eligible(k):
            continue
        body = definitions[k]
        if "noinline" not in header and " cold " not in header and body.count("\n")+1 <= 800:
            continue
        if "alwaysinline" in header:
            continue
        ref = set()
        todo = list(all_refs[k])
        while todo:
            target = todo.pop()
            if target in ref:
                continue
            ref.add(target)
            if target in helper:
                todo.extend(all_refs[target])
            elif target in constants and "private unnamed_addr constant" in constants[target]:
                todo.extend(imports.name(x) for x in re.findall(r"ptr (" + imports.sym + ")",
                                                               constants[target]))
        required.update(ref)
        indices[k] = dict(header=header, refs=sorted(ref))
        bodies[k] = re.sub(r"^define (?:internal |dso_local |hidden )", "define hidden ",
                           body.replace(fmt(k), fmt("rare_" + k), 1))
    lines = ['target triple = "x86_64-unknown-linux-gnu"']
    externs = {}
    state = {}
    for k in sorted(required):
        if k in helper:
            lines.append(definitions[k])
        elif k in decls:
            lines.append(decls[k])
            externs[k] = decls[k]
        elif k in definitions:
            lines.append(prototype(headers[k]))
        else:
            c = constants[k]
            if "private unnamed_addr constant" in c:
                lines.append(c)
            elif "external " in c:
                state[k] = c
                lines.append(c)
            else:
                g = re.match(r'^(\S+ = )private (constant|global) (\[.*?\]|<\{.*?\}>) ', c)
                assert g, c[:130]
                state[k] = decl = f"{g[1]}external hidden {g[2]} {g[3]}"
                lines.append(decl)
    lines.extend(bodies.values())
    lines.extend(re.findall("^attributes .*", text, re.M))
    ir = dest / "sections.ll"
    ir.write_text("\n".join(lines)+"\n")
    index = dict(functions=indices, headers=headers, state=state,
                 externs=externs, helpers=sorted(helper))
    (dest / "index.json").write_text(json.dumps(index))
    if os.getenv("ONLY_INDEX"):
        print(dest, len(indices), len(words))
        return
    obj = dest / "sections.o"
    args = source.with_suffix(".args").read_text().split()
    assert args[:2] == ["-O3", "-c"] and args[-3:] == ["-", "-o", "-"]
    assert "-ffunction-sections" in args
    subprocess.run(["timeout", "-k5", "300", os.environ["VELT_ZIG"], "clang",
                    *args[:-3], ir, "-o", obj], check=True)
    symbols = subprocess.check_output(["nm", "--defined-only", obj], text=True)
    assert not re.search(r" [bBdDgGsS] ", symbols), "ready object defines state"
    print(dest, len(indices), len(words), obj.stat().st_size,
          "gzip", len(gzip.compress(obj.read_bytes(), mtime=0)), flush=True)


if __name__ == "__main__":
    folder = Path("hooks-rare")
    manifest = next(Path("rare/lib/hooks-fast").glob("*/lang_hooks_sched.manifest"))
    for source in folder.glob("*.ll"):
        data = source.read_bytes()
        if b"velt_hook_sched_box" not in data:
            continue
        half = "pads" if data.count(b"invoke ") > 100 else "plain"
        if not sys.argv[1:] or half in sys.argv[1:]:
            build(source, folder / half, manifest)
