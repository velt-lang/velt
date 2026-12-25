#!/usr/bin/env python3
"""Compares checks that start from kept facts (velt_sema `start_facts`) with cold ones (#7066).

    start_facts.py <velt> <program> <edits> [--remove | --rename | --change] [--any] [--seed s]

Checks <program> and keeps what its last round began with, then for each of <edits> edits compares
a cold check of the edited program with one that starts from the kept facts: the messages and the
lowered code. One line per edit: same or DIFF, the exit codes, the rounds and the times of both.
--rename (default): a comment line put in, or a plain text changed, after which the facts stand.
--remove: a line, a statement or a block taken out, after which the check has to start cold; with
--change: a name, a number, an operator, a text or a statement is another, mostly inside a body: the
facts stand where the bodies say the same (of the programs that give an error, one in ten is compared).
--any with these: it starts from the facts all the same (`VELT_START_ANY`), to see what that breaks.
`VELT_STD` and `VELT_HOME` are taken from the environment.
"""
import argparse, hashlib, os, random, re, subprocess, tempfile

a = argparse.ArgumentParser()
a.add_argument("velt"); a.add_argument("program"); a.add_argument("edits", type=int)
a.add_argument("--remove", action="store_true"); a.add_argument("--rename", action="store_true")
a.add_argument("--change", action="store_true"); a.add_argument("--any", action="store_true"); a.add_argument("--seed", default="")
o = a.parse_args()
prog = os.path.abspath(o.program)
env = dict(os.environ, VELT_BUILD_CACHE="off", VELT_THREADS="1", VELT_SEMA_TIMINGS="1")
if o.any:
    env["VELT_START_ANY"] = "1"


def check(path, **more):
    try:
        p = subprocess.run([o.velt, "build", "--emit", "vir", path], env=dict(env, **more),
                           capture_output=True, timeout=300)
    except subprocess.TimeoutExpired:
        return ("timeout", "", "", 0, 0.0, "")
    err = p.stderr.decode(errors="replace")
    says = "\n".join(l for l in err.split("\n") if not l.startswith("velt-sema"))
    rounds = sum(int(m) for m in re.findall(r"^velt-sema:   round: .*x(\d+)$", err, re.M))
    ms = re.findall(r"^velt-sema:   check +([\d.]+) ms +x", err, re.M)
    # A generated module is numbered by how many times the check asked for one, which is fewer from
    # kept facts: the same module under another name. To mend where they are named.
    code = re.sub(rb"generated/\d+\.velt", b"generated/N.velt", p.stdout)
    code = re.sub(rb"P\d+_\d+N\d+____gen__r\d+__", b"GEN__", code)
    code = re.sub(rb"__gen_r\d+_", b"__gen_r_", code)
    how = "gone" if "mark: kept facts did not stand" in err else "stood" if "mark: started from kept" in err else "cold"
    return (p.returncode, says, hashlib.sha1(code).hexdigest(), rounds, float(ms[-1]) if ms else 0.0, how)


src = open(prog, encoding="utf-8").read()
lines = src.split("\n")
rnd = random.Random(os.path.basename(prog) + o.seed)


def indent(l):
    return len(l) - len(l.lstrip())


def removed():
    idx = [i for i, l in enumerate(lines) if l.strip() and not l.strip().startswith(("//", "}", "*", "/*"))]
    rnd.shuffle(idx)
    for i in idx:
        j = i
        if lines[i].rstrip().endswith(("{", "(", "[")):
            below = (k for k in range(i + 1, len(lines)) if lines[k].strip() and indent(lines[k]) <= indent(lines[i]))
            j = next(below, None)
            if j is None:
                continue
        yield f"-{i + 1}..{j + 1}", "\n".join(lines[:i] + lines[j + 1:])


def renamed():
    texts = [m for m in re.finditer(r'"([A-Za-z,.!]+(?: [A-Za-z,.!]+)+)"', src)]
    for n in range(10 ** 6):
        if texts and n % 2 == 0:
            m = rnd.choice(texts)
            new = " ".join(rnd.choice(["quite", "another", "text", "than", "before"]) + rnd.choice("abcxyz") for _ in range(rnd.randint(2, 5)))
            yield f"text@{src.count(chr(10), 0, m.start()) + 1}", src[:m.start(1)] + new + src[m.end(1):]
        else:
            at = [i for i, l in enumerate(lines) if not l.strip() or l.rstrip().endswith(("{", "}", ";"))]
            i = rnd.choice(at) if at else 0
            # Not inside a template literal: its text would change.
            if "\n".join(lines[:i + 1]).count("`") % 2:
                continue
            yield f"line@{i + 1}", "\n".join(lines[:i + 1] + ["// a line more " + "x" * rnd.randint(0, 40)] * rnd.randint(1, 3) + lines[i + 1:])


def changed():
    """One token or one statement is another of the file's."""
    token = re.compile(r'"[^"\\\n]*"|\'[^\'\\\n]*\'|//[^\n]*|\.?[A-Za-z_]\w*|\d+(?:\.\d+)?|===|!==|<=|>=|&&|\|\||[-+*<>]')
    ops = [["===", "!=="], ["<=", ">=", "<", ">"], ["&&", "||"], ["+", "-", "*"]]
    words = {"if", "else", "for", "of", "const", "let", "return", "new", "function", "class", "import", "from", "export"}
    all_ = [m for m in token.finditer(src) if not m[0].startswith("//") and m[0] not in words]
    whole = [i for i, l in enumerate(lines) if l.startswith((" ", "\t")) and l.rstrip().endswith(";") and l.count("(") == l.count(")")]
    for n in range(10 ** 6):
        if n % 4 == 3 and whole:
            i, j = rnd.choice(whole), rnd.choice(whole)
            how = rnd.choice(["twice", "gone", "copied"])
            new = {"twice": [lines[i]] * 2, "gone": [], "copied": [lines[i], lines[j]]}[how]
            yield f"{how}@{i + 1}", "\n".join(lines[:i] + new + lines[i + 1:])
            continue
        m = rnd.choice(all_)
        t = m[0]
        if t[0].isdigit():
            new = rnd.choice(["0", "1", "2", "7", "100"])
        elif t[0] in "\"'":
            others = [x[0] for x in all_ if x[0][0] in "\"'"]
            new = rnd.choice(others + [t[0] + rnd.choice(["other words", "x", "none"]) + t[0]])
        elif t[0].isalpha() or t[0] in "._":
            near = [x[0] for x in all_ if (x[0][0] == ".") == (t[0] == ".") and (x[0][0].isalpha() or x[0][0] in "._")
                    and abs(x.start() - m.start()) < 1500]
            new = rnd.choice(near)
        else:
            new = rnd.choice(next(o for o in ops if t in o))
        if new != t:
            yield f"{t}->{new}@{src.count(chr(10), 0, m.start()) + 1}", src[:m.start()] + new + src[m.end():]


f = tempfile.NamedTemporaryFile(dir=os.path.dirname(prog), prefix=".start_", suffix=".velt", delete=False)
f.close()
facts = f.name + ".facts"


def write(text):
    with open(f.name, "w", encoding="utf-8") as out:
        out.write(text)


def show(what, cold, warm):
    r = "same" if warm[:3] == cold[:3] else "DIFF-says" if warm[:2] != cold[:2] else "DIFF-code"
    print(f"{r} {warm[5]} {o.program} {what} exit {cold[0]} {warm[0]} rounds {cold[3]} {warm[3]} ms {cold[4]:.0f} {warm[4]:.0f}", flush=True)


try:
    write(src)
    first = check(f.name, VELT_START_SAVE=facts)
    if os.path.exists(facts):
        show("unchanged", first, check(f.name, VELT_START_FROM=facts))
        done = 0
        for what, text in (removed() if o.remove else changed() if o.change else renamed()):
            if done == o.edits:
                break
            write(text)
            cold = check(f.name)
            if cold[0] != 0 and re.search(r"expected|unexpected", cold[1][:400]):
                continue
            if o.change and cold[0] != 0 and rnd.random() > 0.1:
                continue
            show(what, cold, check(f.name, VELT_START_FROM=facts))
            done += 1
finally:
    os.unlink(f.name)
    if os.path.exists(facts):
        os.unlink(facts)
