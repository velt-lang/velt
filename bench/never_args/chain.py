#!/usr/bin/env python3
"""Writes a program whose one expression is a left-nested chain of N `+` terms
(`const s = x + x + ... + x;`), the depth that lowering's check for an operand that never
gives a value must stay linear in (#4476).

    bench/never_args/chain.py N OUT.velt
"""
import sys

n = int(sys.argv[1])
terms = " + ".join("x" for _ in range(n))
with open(sys.argv[2], "w") as f:
    f.write("let x = Number(\"1\");\n")
    f.write(f"const s = {terms};\n")
    f.write("console.log(s);\n")
