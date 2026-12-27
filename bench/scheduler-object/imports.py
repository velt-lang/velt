"""Size-only import experiment for the LLVM IR emitted by Velt on x86_64 Linux.
Use opt only to estimate body sizes. The definitions given to the pinned clang
are from the paired object's own unoptimized input.
"""
from pathlib import Path
import json
import re
import subprocess
import sys

sym = r'@(?:"[^"]+"|[-.$\w]+)'
symbol = re.compile(sym)
definition = re.compile(r'^(define [^@\n]+(' + sym + r')\(.*?^\})', re.S | re.M)
declaration = re.compile(r'^(declare [^@\n]+(' + sym + r')\(.*)', re.M)
global_ = re.compile(r'^((' + sym + r') = [^\n]*)', re.M)


def name(k):
    return k[1:].strip('"')


def estimate(src):
    out = src.with_suffix(".count")
    subprocess.run(["timeout", "180", "opt", "-passes=mem2reg,simplifycfg",
                    "-S", src, "-o", out], check=True)
    return {name(k): len(re.findall(r"^  [^ \];]", f, re.M))
            for f, k in definition.findall(out.read_text())}


def prepare(src, dest):
    text = src.read_text()
    sizes = estimate(src)
    # A formerly local reference from a caller must resolve to the original
    # object. Give locals hidden names, with no second definition of any data.
    rename = {}
    for body, k in definition.findall(text):
        if body.startswith("define internal "):
            rename[k] = '@"velt_import_' + name(k) + '"'
    for g, k in global_.findall(text):
        if " = private global " in g or " = private constant " in g:
            rename[k] = "@velt_import_" + name(k)
    sizes = {name(new): sizes[name(k)] for k, new in rename.items() if name(k) in sizes} | sizes
    text = symbol.sub(lambda m: rename.get(m[0], m[0]), text)
    text = text.replace("define internal ", "define hidden ")
    text = re.sub(r"^(@velt_import_\S+ = )private ", r"\1hidden ", text, flags=re.M)
    src.write_text(text)
    half = "pads" if text.count("invoke ") > 100 else "plain"
    index = dest / half
    index.mkdir(exist_ok=True)
    attrs = dict(re.findall(r"^attributes (#\d+) = \{ (.*) \}", text, re.M))
    refs = {k: v.split(" #")[0] for v, k in declaration.findall(text)}
    data = {}
    for g, k in global_.findall(text):
        if " = external " in g:
            refs[k] = g
        elif " = private unnamed_addr constant " in g:
            data[k] = g
        elif " = hidden " in g:
            match = re.match(r"^([^ ]+ = )hidden (global|constant) (\[.*?\]|<\{.*?\}>) ", g)
            assert match, g[:100]
            refs[k] = f"{k} = external hidden {match[2]} {match[3]}"
    functions = {}
    for i, (body, k) in enumerate(definition.findall(text)):
        header = body.splitlines()[0]
        decl = re.sub(r"^define (hidden |dso_local |linkonce_odr hidden )", "declare ",
                      header.rsplit(") ", 1)[0] + ")")
        refs[k] = decl
        if header.startswith("define linkonce_odr "):
            continue
        assert name(k) in sizes, k
        size = sizes[name(k)]
        functions[k] = [i, size]
        if size < 960:
            copy = body.replace("define ", "define available_externally ", 1)
            copy = re.sub(r"#\d+", lambda m: attrs[m[0]], copy)
            (index / str(i)).write_text(copy)
    (index / "index.json").write_text(json.dumps([functions, refs, data]))
    print(half, "body sizes", {k: v[1] for k, v in functions.items()
          if re.search(r"sched_(await_ready|await_tick|box|start)\"", k)}, file=sys.stderr)


def inject(src, index, limit):
    flat = limit < 0
    limit = abs(limit)
    text = src.read_text()
    functions, refs, data = json.loads((index / "index.json").read_text())
    known = set(k for _, k in definition.findall(text))
    declared = set(k for _, k in declaration.findall(text))
    existing = known | declared | {k for _, k in global_.findall(text)}
    imports, extra = {}, {}
    pending = declared.intersection(functions)
    bound = limit
    while pending and bound > 0:
        nxt = set()
        for k in sorted(pending):
            i, size = functions[k]
            if k in imports or k in known or size >= bound:
                continue
            body = (index / str(i)).read_text()
            imports[k] = body
            nxt.update(symbol.findall(body))
        pending = nxt.intersection(functions)
        if not flat:
            bound = 3 * bound // 4
    if not imports:
        return
    need = set(symbol.findall("\n".join(imports.values())))
    while need:
        k = need.pop()
        if k not in refs and k not in data and '@"' + name(k) + '"' in refs:
            k = '@"' + name(k) + '"'
        if k in existing or k in imports or k in extra:
            continue
        if k in data:
            extra[k] = data[k]
            need.update(re.findall(r"ptr (" + sym + ")", data[k]))
        else:
            extra[k] = refs[k]
    text = declaration.sub(lambda m: "" if m[2] in imports else m[0], text)
    text += "\n" + "\n".join(extra[k] for k in sorted(extra)) + "\n"
    text += "\n".join(imports.values()) + "\n"
    src.write_text(text)
    src.with_suffix(".imports").write_text("\n".join(imports) + "\n")


if __name__ == "__main__":
    if sys.argv[1] == "prepare":
        prepare(Path(sys.argv[2]), Path(sys.argv[3]))
    else:
        inject(Path(sys.argv[2]), Path(sys.argv[3]), int(sys.argv[4]))
