"""Writes a Velt program of random `@gpu` functions over whole numbers, for card.py.

    python programs.py <seed> <functions> [loop] > bench/gpu/random.velt
    velt run bench/gpu/random.velt > jobs.txt && python card.py jobs.txt

Declarations, assignments, `if`, all loops, `switch`, nested expressions, and helpers that write to a
buffer in the middle of one, and conditions as arguments. Whole numbers must be the same on both
sides, whatever is done to them.
With `loop` each function has an ordinary loop instead of an `@index`, half of them with `let i = 0`:
what it writes lies at `i`, and two more arrays are read anywhere."""
import random
import sys

HEAD = """import { gpu, gpuCode, index } from "velt/gpu";
import { job, words, ints } from "./_job";
const FOUR: u32 = 4;
const TABLE: readonly u32[] = [1, 4294967295, 77, 31];
const LESS: i32 = -7;
function write_u(xs: u32[], i: u32, v: u32): u32 { xs[i] = xs[i] * 3 + v; return xs[i] ^ v; }
function write_i(xs: i32[], i: u32, v: i32): i32 { const old = xs[i]; xs[i] = v - old; return old; }
function pure_u(a: u32, b: u32): u32 { return a > b ? a - b : a ^ b; }
function pure_b(a: boolean, b: boolean): boolean { return a !== b; }
function pure_i(a: i32, b: i32): i32 { if (a < b) { return a + 1; } return b * 3; }
let seed: u32 = 7;
function next(): u32 { seed = seed * 1664525 + 1013904223; return seed ^ (seed >> 15); }
const RUNS: u32 = 64;"""

RUN = """{
  const u: u32[] = [];
  const s: i32[] = [];
  for (let i: u32 = 0; i < RUNS * 4; i++) {
    u.push(i % 3 == 0 ? next() : next() % 40);
    s.push(i % 3 == 0 ? next() as i32 : (next() % 40) as i32 - 20);
  }
  const before = [words("U", u), ints("I", s)];
  for (let i: u32 = 0; i < RUNS; i++) { NAME(u, s, 12, -3, i); }
  const after = [words("U", u), ints("I", s)];
  job("NAME", gpuCode(NAME), RUNS, before, after, `,"n":12,"m":-3`, "");
}"""

RUN_LOOP = RUN.replace("const before", """const a: u32[] = u.toReversed();
  const b: i32[] = s.toReversed();
  const before""").replace('ints("I", s)]', 'ints("I", s), words("A", a), ints("B", b)]')
RUN_LOOP = RUN_LOOP.replace("for (let i: u32 = 0; i < RUNS; i++) { NAME(u, s, 12, -3, i); }", "NAME(u, s, a, b, 12, -3, RUNS);")
RUN_LOOP = RUN_LOOP.replace('"m":-3', '"m":-3,"runs":64')

TYPES = {"u": "u32", "i": "i32", "b": "boolean"}
NUMBERS = {
    "u": [0, 1, 2, 3, 31, 32, 255, 65537, 4294967295, 2147483648],
    "i": [0, 1, -1, 7, -13, 32, 2147483647, -2147483648],
}


class Function:
    """One function: `u` and `i` are its kinds of numbers, `b` its conditions."""

    def __init__(self, rng, i="i", loop=False):
        self.rng = rng
        # The number of the run as a `u32`, and whether the function has a loop for it.
        self.i = i
        self.looped = loop
        self.vars = {"u": [], "i": [], "b": []}
        self.count = 0
        self.leave = "continue all" if loop else ""
        # In the argument of a call that writes: Velt refuses the buffer there.
        self.bufferless = 0

    def name(self, prefix):
        self.count += 1
        return f"{prefix}{self.count}"

    def leaf(self, t):
        known = self.vars[t]
        if known and self.rng.random() < 0.75:
            return self.rng.choice(known)
        if t == "b":
            return self.rng.choice(["(n > 9)", "(m === 0)"])
        number = f"({self.rng.choice(NUMBERS[t])} as {TYPES[t]})"
        if self.bufferless:
            return self.rng.choice(["n", self.i, number] if t == "u" else ["LESS", "m", number])
        more = ["n", self.i, "U[k + 1]", "TABLE[n & 3]"] if t == "u" else ["I[k]", "LESS", "m"]
        if self.looped:
            at = self.rng.choice(["i", "i + 7", "(k * 5) & 255", "i * 3 + 2"])
            more = ["n", self.i, self.own("U"), f"A[{at}]"] if t == "u" else [self.own("I"), f"B[{at}]", "m"]
        return self.rng.choice(more + [number])

    def own(self, array):
        """One of the four elements of a written array that are the turn's."""
        c = self.rng.randrange(4)
        return self.rng.choice([f"{array}[i * 4 + {c}]", f"{array}[k + {c}]", f"{array}[{c} + i * FOUR]"])

    def condition(self, depth):
        def part(t):
            return self.expr(t, depth - 1)

        t = self.rng.choice("ui")
        forms = ["compare", "compare", "and", "or", "not", "choose", "pure"] + ([] if self.bufferless else ["length"])
        form = self.rng.choice(forms)
        if form == "compare":
            op = self.rng.choice(["<", "<=", ">", ">=", "===", "!=="])
            return f"({part(t)} {op} {part(t)})"
        if form == "length":
            return f"({part('u')} < U.length)" if t == "u" else f"({part('i')} >= I.length)"
        if form == "choose":
            return f"({part('b')} ? {part('b')} : {part('b')})"
        if form == "pure":
            return f"pure_b({part('b')}, {part('b')})"
        if form == "not":
            return f"!{part('b')}"
        return f"({part('b')} {'&&' if form == 'and' else '||'} {part('b')})"

    def expr(self, t, depth):
        if depth <= 0 or self.rng.random() < 0.18:
            return self.leaf(t)
        if t == "b":
            return self.condition(depth)

        def part(kind=t):
            return self.expr(kind, depth - 1)

        forms = ["math"] * 4 + ["shift", "invert", "divide", "choose", "convert", "pure"]
        form = self.rng.choice(forms + ["minus"] * (t == "i") + ["write"] * (not self.bufferless) * 2)
        if form == "math":
            return f"({part()} {self.rng.choice('+-*&|^')} {part()})"
        if form == "shift":
            return f"({part()} {self.rng.choice(['<<', '>>', '>>>'])} {part()})"
        if form == "divide":
            return f"({part()} {self.rng.choice('/%')} (({part()} & 7) + 1))"
        if form == "choose":
            return f"({part('b')} ? {part()} : {part()})"
        if form == "convert":
            return f"({part('i' if t == 'u' else 'u')} as {TYPES[t]})"
        if form == "pure":
            return f"pure_{t}({part()}, {part()})"
        if form == "write":
            self.bufferless += 1
            value = part()
            self.bufferless -= 1
            at = f"k + {self.rng.randrange(4)}"
            return f"write_{t}({t.upper()}, {at}, {value})"
        return f"({'~' if form == 'invert' else '-'}{part()})"

    def block(self, depth, count):
        """Statements in a scope of their own."""
        kept = {t: list(v) for t, v in self.vars.items()}
        lines = [line for _ in range(count) for line in self.stmt(depth)]
        self.vars = kept
        return lines

    def loop(self, depth):
        j = self.name("j")
        body = []
        if self.rng.random() < 0.5:
            leave = self.rng.choice(["continue", "break"])
            body = [f"if ({self.expr('b', 1)}) {{ {leave}; }}"]
        body += self.block(depth - 1, 2)
        n = self.rng.randrange(1, 5)
        form = self.rng.randrange(3)
        if form == 0:
            return [f"for (let {j}: u32 = 0; {j} < {n}; {j}++) {{", *body, "}"]
        if form == 1:
            until = f"}} while ({j} < {n} && {self.expr('b', 1)});"
            return [f"let {j}: u32 = 0;", "do {", f"{j}++;", *body, until]
        return [f"let {j}: u32 = {n};", f"while ({j}-- > 0 && {self.expr('b', 1)}) {{", *body, "}"]

    def switch(self, depth):
        lines = [f"switch ({self.expr('u', 1)} & 3) {{"]
        for case in self.rng.sample(range(4), self.rng.randrange(1, 4)):
            lines += [f"case {case}: {{", *self.block(depth - 1, 1), "break;", "}"]
        if self.rng.random() < 0.6:
            lines += ["default: {", *self.block(depth - 1, 1), "}"]
        return [*lines, "}"]

    def stmt(self, depth):
        kind = self.rng.random()
        if kind < 0.3 or (depth <= 0 and kind < 0.5):
            t = self.rng.choice("uuiib")
            x = self.name("v")
            line = f"let {x}: {TYPES[t]} = {self.expr(t, 3)};"
            self.vars[t].append(x)
            return [line]
        if kind < 0.62 or depth <= 0:
            t = self.rng.choice("ui")
            place = f"{t.upper()}[k + ({self.expr('u', 1)} & 3)]"
            if self.looped:
                place = self.own(t.upper())
            if self.vars[t] and self.rng.random() < 0.5:
                place = self.rng.choice(self.vars[t])
            op = self.rng.choice(["=", "=", "+=", "-=", "*=", "^=", "<<=", ">>="])
            if op in ("<<=", ">>=") and self.rng.random() < 0.5:
                return [f"{place} {self.rng.choice([op, '>>>='])} {self.rng.randrange(40)};"]
            return [f"{place} {op} {self.expr(t, 3)};"]
        if kind < 0.78:
            lines = [f"if ({self.expr('b', 2)}) {{", *self.block(depth - 1, 2)]
            if self.rng.random() < 0.6:
                lines += ["} else {", *self.block(depth - 1, 2)]
            return [*lines, "}"]
        if self.looped and kind < 0.8:
            return [f"if ({self.expr('b', 2)}) {{ {self.leave}; }}"]
        return self.loop(depth) if kind < 0.9 else self.switch(depth)


def main():
    rng = random.Random(int(sys.argv[1]))
    names = [f"f{k}" for k in range(int(sys.argv[2]))]
    loop = "loop" in sys.argv
    print(HEAD.replace(", index", "") if loop else HEAD)
    for k, name in enumerate(names):
        print("@gpu")
        if loop:
            arrays = "U: u32[], I: i32[], A: readonly u32[], B: readonly i32[]"
            print(f"function {name}({arrays}, n: u32, m: i32, runs: u32): void {{")
            typed, i = [("", "(i as u32)"), (": u32", "i")][k % 2]
            bound = ["runs", "count"][k // 2 % 2]
            body = Function(rng, i, True).block(3, 6)
            print(f"const count = runs; all: for (let i{typed} = 0; i < {bound}; i++) {{")
            print("\n".join([f"const k = {i} * 4;", *body, "}", "}"]))
            continue
        print(f"function {name}(U: u32[], I: i32[], n: u32, m: i32, @index i: u32): void {{")
        print("\n".join(["const k = i * 4;", *Function(rng).block(3, 6), "}"]))
    for name in names:
        print((RUN_LOOP if loop else RUN).replace("NAME", name))


main()
