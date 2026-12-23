#!/usr/bin/env python3
"""Throwaway: how many functions of a program the walk of prove.py can read. scope.py <file.vir> ..."""
import collections, sys
import z3
from prove import Unknown, Walk, parse, sort

for path in sys.argv[1:]:
    fns = parse(open(path).read())
    for who, ids in (('its own', [i for i, f in fns.items() if not f.name.startswith('_V3std')]),
                     ('std', [i for i, f in fns.items() if f.name.startswith('_V3std')])):
        ok, why = 0, collections.Counter()
        for i in ids:
            f = fns[i]
            try:
                if f.ret == 'unit':
                    raise Unknown('returns nothing')
                args = [z3.Const(f'a{k}', sort(f.types[p])) for k, p in enumerate(f.params)]
                Walk(fns, 2).call(i, args, z3.BoolVal(True))
                ok += 1
            except Unknown as e:
                s = str(e)
                why['a pointer or object' if 'type ptr' in s or 'type agg' in s or '&' in s or '*' in s
                    else 'returns nothing (acts by effect)' if 'nothing' in s
                    else 'a C or runtime call' if 'extern' in s else 'other'] += 1
        print(path.split('/')[-1], who, f'{ok} of {len(ids)}', dict(why))
