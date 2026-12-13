#!/usr/bin/env python3
"""Writes packages/vpm/src/extract/nfc_tables.velt: the canonical decompositions, the combining
classes and the composition exclusions behind Unicode normalisation form C (nfc.velt), from
Python's unicodedata. Run it from the repository's root."""

import sys
import unicodedata as u

OUT = "packages/vpm/src/extract/nfc_tables.velt"
HANGUL = range(0xAC00, 0xD7A4)

decompositions, classes = [], []
for cp in range(sys.maxunicode + 1):
    if cp in HANGUL or 0xD800 <= cp <= 0xDFFF:
        continue
    c = chr(cp)
    if u.combining(c):
        classes.append((cp, u.combining(c)))
    d = u.decomposition(c)
    if d and not d.startswith("<"):
        parts = [int(x, 16) for x in d.split()]
        # 1: the pair composes back to this character (it is not excluded from composition).
        composes = int(len(parts) == 2 and u.normalize("NFC", c) == c)
        decompositions.append((cp, parts[0], parts[1] if len(parts) == 2 else 0, composes))

# Runs of consecutive characters with one class: first, last, class.
runs = []
for cp, k in classes:
    if runs and runs[-1][1] == cp - 1 and runs[-1][2] == k:
        runs[-1][1] = cp
    else:
        runs.append([cp, cp, k])


def table(name, doc, rows):
    """Rows of hexadecimal numbers as text: `velt fmt` gives an array of numbers a line each."""
    out, line = [f"/** {doc} */", f"export const {name}: string[] = ["], ""
    for row in rows:
        item = " ".join(f"{n:x}" for n in row) + ";"
        if len(line) + len(item) > 92:
            out.append(f'  "{line}",')
            line = ""
        line += item
    return out + [f'  "{line}",', "];"]


lines = [
    "// vpm (internal): Unicode normalisation data for nfc.velt, written by",
    f"// scripts/gen-nfc-tables.py (Unicode {u.unidata_version}). Do not edit.",
    "",
    *table(
        "DECOMPOSITIONS",
        "Character, first, second (0: none), 1 when the pair composes back; by character.",
        decompositions,
    ),
    "",
    *table("CLASSES", "First, last, canonical combining class; by character.", runs),
]
with open(OUT, "w") as f:
    f.write("\n".join(lines) + "\n")
print(f"{OUT}: {len(decompositions)} decompositions, {len(runs)} class runs, {len(lines)} lines")
