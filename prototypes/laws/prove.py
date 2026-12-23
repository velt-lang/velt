#!/usr/bin/env python3
"""Throwaway: proves `f_ensures(args, f(args))` given `f_requires(args)` from `velt build --emit=vir`.

prove.py <file.vir> [--unroll N] [--timeout S] [--solver z3|bitwuzla] [name ...]

Every path of the lowered code is walked with bit-vector and IEEE float terms. A loop is walked at
most N times round: an answer that had to stop there is `holds up to the bound`, not `proved`.
Anything the walk doesn't know is `not checked`, with the instruction, never skipped.
"""
import re, sys, time
import z3

RNE, RTZ = z3.RNE(), z3.RTZ()
F64 = z3.Float64()
BITS = {'i8': 8, 'i16': 16, 'i32': 32, 'i64': 64, 'u8': 8, 'u16': 16, 'u32': 32, 'u64': 64}


class Unknown(Exception):
    pass


class Fn:
    def __init__(self, name, ret):
        self.name, self.ret, self.params, self.types, self.blocks = name, ret, [], {}, {}


def parse(text):
    fns, fn, block = {}, None, None
    for line in text.splitlines():
        m = re.match(r'fn#(\d+) \w+ (\S+?)\((.*)\) -> (\S+)', line)
        if m:
            fn = fns[int(m[1])] = Fn(m[2], m[4])
        elif line == '}':
            fn = None
        elif fn:
            s = line.strip()
            m = re.match(r'(param|let) (_\d+): (\S+)', s)
            if m:
                fn.types[m[2]] = m[3]
                if m[1] == 'param':
                    fn.params.append(m[2])
            elif re.match(r'bb\d+:$', s):
                block = fn.blocks[s[:-1]] = []
            elif s:
                block.append(s)
    return fns


def sort(t):
    if t in BITS:
        return z3.BitVecSort(BITS[t])
    if t == 'bool':
        return z3.BoolSort()
    if t == 'f64':
        return F64
    raise Unknown(f'a value of type {t}')


def operand(s, env, types):
    if re.fullmatch(r'_\d+', s):
        if s not in env:
            raise Unknown(f'{s} read before it is set')
        return env[s], types[s]
    if s in ('true', 'false'):
        return z3.BoolVal(s == 'true'), 'bool'
    m = re.fullmatch(r'(-?[\w.+-]+)_(\w+)', s)
    if m and m[2] in BITS and re.fullmatch(r'-?\d+', m[1]):
        return z3.BitVecVal(int(m[1]), BITS[m[2]]), m[2]
    if m and m[2] == 'f64':
        return z3.FPVal(float(m[1]), F64), 'f64'
    raise Unknown(f'operand {s}')


def binary(op, a, b, t):
    if t == 'f64':
        ops = {'add': lambda: z3.fpAdd(RNE, a, b), 'sub': lambda: z3.fpSub(RNE, a, b),
               'mul': lambda: z3.fpMul(RNE, a, b), 'div': lambda: z3.fpDiv(RNE, a, b),
               'eq': lambda: z3.fpEQ(a, b), 'ne': lambda: z3.Not(z3.fpEQ(a, b)),
               'lt': lambda: z3.fpLT(a, b), 'le': lambda: z3.fpLEQ(a, b),
               'gt': lambda: z3.fpGT(a, b), 'ge': lambda: z3.fpGEQ(a, b)}
    elif t == 'bool':
        ops = {'eq': lambda: a == b, 'ne': lambda: a != b}
    else:
        n, signed = BITS[t], t[0] == 'i'
        # A shift count is taken modulo the width, as the back ends mask it.
        by = b & (n - 1) if op in ('shl', 'shr') else b
        ops = {'add': lambda: a + b, 'sub': lambda: a - b, 'mul': lambda: a * b,
               'div': lambda: a / b if signed else z3.UDiv(a, b),
               'rem': lambda: z3.SRem(a, b) if signed else z3.URem(a, b),
               'and': lambda: a & b, 'or': lambda: a | b, 'xor': lambda: a ^ b,
               'shl': lambda: a << by, 'shr': lambda: a >> by if signed else z3.LShR(a, by),
               'eq': lambda: a == b, 'ne': lambda: a != b,
               'lt': lambda: a < b if signed else z3.ULT(a, b),
               'le': lambda: a <= b if signed else z3.ULE(a, b),
               'gt': lambda: a > b if signed else z3.UGT(a, b),
               'ge': lambda: a >= b if signed else z3.UGE(a, b)}
    if op not in ops:
        raise Unknown(f'{op} on {t}')
    return ops[op]()


def cast(a, frm, to):
    if frm == to:
        return a
    if frm in BITS and to in BITS:
        n, m = BITS[frm], BITS[to]
        if m <= n:
            return z3.Extract(m - 1, 0, a)
        return z3.SignExt(m - n, a) if frm[0] == 'i' else z3.ZeroExt(m - n, a)
    if frm in BITS and to == 'f64':
        return z3.fpSignedToFP(RNE, a, F64) if frm[0] == 'i' else z3.fpUnsignedToFP(RNE, a, F64)
    raise Unknown(f'cast {frm} as {to}')


FN1 = {'math.floor': lambda a: z3.fpRoundToIntegral(z3.RTN(), a),
       'math.ceil': lambda a: z3.fpRoundToIntegral(z3.RTP(), a),
       'math.trunc': lambda a: z3.fpRoundToIntegral(RTZ, a),
       'math.abs': z3.fpAbs, 'math.sqrt': lambda a: z3.fpSqrt(RNE, a)}


class Walk:
    """All paths of one call: `returns` [(condition, value)], `panics` and `cut` [condition]."""

    def __init__(self, fns, unroll):
        self.fns, self.unroll, self.steps = fns, unroll, 0

    def call(self, fid, args, cond, depth=0):
        if depth > 20:
            raise Unknown('recursion')
        fn = self.fns[fid]
        out = {'returns': [], 'panics': [], 'cut': []}
        work = [('bb0', 0, dict(zip(fn.params, args)), cond, {})]
        while work:
            bb, at, env, cond, seen = work.pop()
            if at == 0:
                seen = {**seen, bb: seen.get(bb, 0) + 1}
                if seen[bb] > self.unroll + 1:
                    out['cut'].append(cond)
                    continue
            env = dict(env)
            for k, s in enumerate(fn.blocks[bb][at:], at):
                self.steps += 1
                if self.steps > 200000:
                    raise Unknown('too many paths')
                m = re.match(r'(?:(_\d+) = )?call fn#(\d+) (\S+?)\((.*)\) -> (bb\d+)$', s)
                if m:
                    if 'panicExit' in m[3]:
                        out['panics'].append(cond)
                        break
                    vals = [operand(x, env, fn.types)[0] for x in m[4].split(', ') if x]
                    got = self.call(int(m[2]), vals, cond, depth + 1)
                    out['panics'] += got['panics']
                    out['cut'] += got['cut']
                    for c, v in got['returns']:
                        work.append((m[5], 0, {**env, m[1]: v} if m[1] else env, c, seen))
                    break
                if s.startswith('return'):
                    v = s[7:]
                    out['returns'].append((cond, operand(v, env, fn.types)[0]))
                    break
                m = re.match(r'goto (bb\d+)$', s)
                if m:
                    work.append((m[1], 0, env, cond, seen))
                    break
                m = re.match(r'branch (\S+), (bb\d+), (bb\d+)$', s)
                if m:
                    c = z3.simplify(operand(m[1], env, fn.types)[0])
                    for way, to in ((c, m[2]), (z3.Not(c), m[3])):
                        both = z3.simplify(z3.And(cond, way))
                        if not z3.is_false(both):
                            work.append((to, 0, env, both, seen))
                    break
                m = re.match(r'(_\d+) = (.*)$', s)
                if not m:
                    raise Unknown(s)
                self.assign(m[1], m[2], env, fn, s, fn.blocks[bb][k + 1:])
        return out

    def assign(self, to, rhs, env, fn, line, rest):
        # The message of a panic: its block ends in `panicExit`, so what builds it doesn't matter.
        if any('panicExit' in r for r in rest) and fn.types[to] not in ('bool', 'f64'):
            env[to] = None
            return
        m = re.match(r'cast (\S+) as (\S+)$', rhs)
        if m:
            a, t = operand(m[1], env, fn.types)
            env[to] = cast(a, t, m[2])
            return
        m = re.match(r'([\w.]+)\((\S+)\)$', rhs)
        if m and m[1] in FN1:
            env[to] = FN1[m[1]](operand(m[2], env, fn.types)[0])
            return
        m = re.match(r'(\w+) (\S+), (\S+)$', rhs)
        if m:
            (a, t), (b, _) = operand(m[2], env, fn.types), operand(m[3], env, fn.types)
            env[to] = binary(m[1], a, b, t)
            return
        m = re.match(r'(neg|not) (\S+)$', rhs)
        if m:
            a, t = operand(m[2], env, fn.types)
            env[to] = z3.Not(a) if t == 'bool' else z3.fpNeg(a) if t == 'f64' else -a if m[1] == 'neg' else ~a
            return
        try:
            env[to] = operand(rhs, env, fn.types)[0]
        except Unknown:
            raise Unknown(line)


def merged(got):
    """The value of a call as one term, under the condition that it returned."""
    v = got['returns'][-1][1]
    for c, w in got['returns'][:-1]:
        v = z3.If(c, w, v)
    return v


def solve(goal, args, solver, limit):
    s = z3.Solver()
    s.add(goal)
    if solver == 'bitwuzla':
        import bitwuzla as b
        text = '(set-logic ALL)\n' + re.sub(r'\b(bv[su](?:div|rem))_i\b', r'\1', s.to_smt2())
        tm, o = b.TermManager(), b.Options()
        o.set(b.Option.PRODUCE_MODELS, True)
        o.set(b.Option.TIME_LIMIT_PER, limit * 1000)
        p = b.Parser(tm, o)
        p.parse(re.sub(r'\(check-sat\)', '', text), True, False)
        r = p.bitwuzla().check_sat()
        if r == b.Result.SAT:
            by = {str(x): x for x in p.get_declared_funs()}
            return 'sat', [show_bw(p.bitwuzla().get_value(by[str(a)])) if str(a) in by else 'any' for a in args]
        return ('unsat' if r == b.Result.UNSAT else 'unknown'), None
    s.set('timeout', limit * 1000)
    r = str(s.check())
    if r != 'sat':
        return r, None
    m = s.model()
    return r, [show(m.eval(a, model_completion=True)) for a in args]


def show_bw(v):
    import struct
    if v.sort().is_fp():
        sign, exp, man = v.value(2)
        return repr(struct.unpack('>d', int(sign + exp + man, 2).to_bytes(8, 'big'))[0])
    n = v.sort().bv_size()
    x = int(v.value(10))
    return str(x - (1 << n) if x >> (n - 1) else x)


def show(v):
    if z3.is_fp(v):
        import struct
        bits = z3.simplify(z3.fpToIEEEBV(v)).as_long()
        return repr(struct.unpack('>d', bits.to_bytes(8, 'big'))[0])
    return str(v.as_signed_long()) if z3.is_bv(v) else str(v)


def main():
    argv, opts, names = sys.argv[1:], {'--unroll': '8', '--timeout': '20', '--solver': 'z3'}, []
    path = argv.pop(0)
    while argv:
        a = argv.pop(0)
        if a in opts:
            opts[a] = argv.pop(0)
        else:
            names.append(a)
    t0 = time.time()
    fns = parse(open(path).read())
    by = {}
    for i, f in fns.items():
        # The emitter writes `_` as `__` and puts the length of each part in front.
        by[re.sub(r'^_V\d+', '', f.name).replace('__', '_')] = i
    print(f'read {len(fns)} functions in {time.time() - t0:.2f}s')
    for name in names or sorted(n[:-8] for n in by if n.endswith('_ensures')):
        t0 = time.time()
        fn = fns[by[name]]
        try:
            args = [z3.Const(f'a{k}', sort(fn.types[p])) for k, p in enumerate(fn.params)]
            walk = Walk(fns, int(opts['--unroll']))
            before = walk.call(by[name + '_requires'], args, z3.BoolVal(True))
            asked = z3.Or([z3.And(c, v) for c, v in before['returns']])
            got = walk.call(by[name], args, z3.BoolVal(True))
            bad = list(got['panics'])
            cut = list(got['cut'])
            if got['returns']:
                r = merged(got)
                after = walk.call(by[name + '_ensures'], args + [r], z3.Or([c for c, _ in got['returns']]))
                bad += [z3.And(c, z3.Not(v)) for c, v in after['returns']] + after['panics']
                cut += after['cut']
            walked = time.time() - t0
            res, vals = solve(z3.simplify(z3.And(asked, z3.Or(bad))), args, opts['--solver'], int(opts['--timeout']))
            if res == 'sat':
                say = f'FAILS for ({", ".join(vals)})'
            elif res != 'unsat':
                say = f'no answer in {opts["--timeout"]}s'
            elif cut and solve(z3.simplify(z3.And(asked, z3.Or(cut))), args, opts['--solver'], int(opts['--timeout']))[0] != 'unsat':
                say = f'holds up to the bound ({opts["--unroll"]} rounds of a loop)'
            else:
                say = 'proved'
            print(f'{name}: {say}  [walk {walked:.3f}s, all {time.time() - t0:.3f}s, {opts["--solver"]}]')
        except Unknown as e:
            print(f'{name}: not checked: {e}')


if __name__ == "__main__":
    main()
