"""Linux x86_64 IR experiment. Only plain programs import definitions.
Let clang inline a hook across the boundary; never copy a definition of mutable data.
"""
import json
from pathlib import Path
import re
import sys

symbols = r'@(?:"[^"]+"|[-.$\w]+)'
box = '@"velt_hook_sched_box"'
start = '@"velt_hook_sched_start"'
node = '@"velt_obj__V3stdP4langP5hooksP11sched__node'
release = node + 'N7release"'
alloc = '@"velt.heap.alloc"'
heap = '@"_V3stdP4langP5hooksP4heapN9heapAlloc"'
wide_entry = node + 'N5start_LA"'
wide_inline = ('@"_V3stdP4langP5hooksP11sched__wakeN4wake"',
               '@"velt_obj__V3stdP4langP5hooksP10sched__allN8pollJoin"')


def required(wide):
    return (box, start, release, alloc, heap) + ((wide_entry, *wide_inline) if wide else ())


def validate(bodies, wide):
    missing = set(required(wide)) - bodies.keys()
    if missing:
        raise ValueError(f"missing scheduler definitions: {sorted(missing)}")


def available(body):
    return body.replace("define dso_local ", "define available_externally dso_local ", 1).replace(
        " #0 {", " #0 alwaysinline {", 1)


def prepare(src, dest):
    text = src.read_text()
    bodies = {k: v for v, k in re.findall(
        r'^(define [^@\n]+(' + symbols + r')\(.*?^\})', text, re.S | re.M)}
    wide = dest.name in ("hooks-wide", "hooks-solo")
    validate(bodies, wide)
    globals_ = {k: v for v, k in re.findall(
        r'^((' + symbols + r') = [^\n]*)', text, re.M)}
    decl = {k: v for v, k in re.findall(
        r'^(declare [^@\n]+(' + symbols + r')\(.*)', text, re.M)}
    # The object's drop callback has one address. Inline release into it there.
    text = text.replace(bodies[release], bodies[release].replace(" #0 {", " #0 alwaysinline {", 1))
    imports = {key: available(bodies[key]) for key in (box, start)}
    if wide:
        imports[wide_entry] = available(bodies[wide_entry])
        for key in wide_inline:
            text = text.replace(bodies[key], bodies[key].replace(" #0 {", " #0 alwaysinline {", 1))
    # Only the constant-sized boxes will see this allocator body. Leave other calls alone.
    imports[alloc] = bodies[alloc].replace("#0 #16 noinline", "#0 alwaysinline")
    imports[heap] = bodies[heap]
    refs = {}
    rename = {}
    todo = list(imports.values())
    while todo:
        body = todo.pop()
        for key in set(re.findall(symbols, body)):
            if key in imports or key in refs:
                continue
            if key in decl:
                refs[key] = decl[key].split(" #")[0]
            elif key in globals_:
                g = globals_[key]
                assert " = external " in g or "private unnamed_addr constant" in g, g[:120]
                refs[key] = g
                todo.append(g)
            else:
                f = bodies[key]
                if f.startswith("define internal "):
                    # Only functions. Give cold calls a distinct, hidden name in the object.
                    assert 'sched__' in key, key
                    rename[key] = key.replace('@"', '@"velt_cold_')
                    text = text.replace(f, f.replace("define internal ", "define hidden ", 1))
                refs[key] = re.sub(r"^define (internal |dso_local )", "declare ",
                                   f.splitlines()[0].split(" #")[0])
    data = json.dumps([imports, refs])
    rename[alloc] = '@"velt.box.alloc"'
    rename[heap] = '@"velt.box.heap"'
    for k, v in rename.items():
        data = data.replace(json.dumps(k)[1:-1], json.dumps(v)[1:-1])
        if k not in (alloc, heap):
            text = text.replace(k, v)
    pads = text.count("invoke ") > 100
    (dest / ("pads.json" if pads else "plain.json")).write_text(data)
    src.write_text(text)


def inject(src, dest):
    text = src.read_text()
    imports, refs = json.loads((dest / "plain.json").read_text())
    if not any(k in text for k in (box, start)):
        return
    # This experiment is restricted to the plain variant. Verify the linked
    # half of the pair separately after each build.
    assert "velt_eh_try" not in text, src
    present = set(re.findall(r"^(?:declare [^@\n]+|define [^@\n]+)?(" + symbols + r")", text, re.M))
    for k in imports:
        text = re.sub(r"^declare [^@\n]+" + re.escape(k) + r"\(.*$", "", text, flags=re.M)
    extra = [v for k, v in refs.items() if k not in present]
    extra.extend(imports.values())
    src.write_text(text + "\n" + "\n".join(extra) + "\n")


if __name__ == "__main__":
    (prepare if sys.argv[1] == "prep" else inject)(Path(sys.argv[2]), Path(sys.argv[3]))
