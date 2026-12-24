# Non-ASCII strings: Velt vs Node

Workloads over non-ASCII text with a Node baseline, for Velt's JavaScript string semantics
(UTF-16 code units; design:
[docs/internals/design/strings.md](../../docs/internals/design/strings.md)).

Each part is a Velt program (`<part>.velt`) and the same program for Node (`<part>.js`). Text is
generated with the same LCG in both, so runs are deterministic; each prints one checksum line
(lengths, counts, a hash, a sample).

| part | measures |
|---|---|
| `char_code_at` | `for (let i = 0; i < s.length; i++) s.charCodeAt(i)`, twice over each of three 2M-character texts: Latin with ~5% accented letters, CJK, and emoji-heavy (one character in three an emoji, including `❤️` and `👍🏽`) |
| `for_of` | `for (const c of s)` (the compiler's loop over the characters) and a walk of the same string as an `Iterable<string>` (the string iterator), over each of three 400k-character texts like `char_code_at`'s |
| `slice` | `charAt` of every unit, `at` from the end, `slice(i, i + 5)` every third unit, `substring(i + 300, i)` every 97th, and a parser consuming 100k units from the front (`rest = rest.slice(7)`), over each of three 400k-character texts like `for_of`'s |
| `sort` | `sort()` without a comparator on 200k words of 2–8 characters from ASCII, accented Latin, CJK, Hangul, emoji, `ﬁ` and `€` |
| `csv` | 100k lines with non-ASCII fields: `join("\n")`, `split("\n")`, `split(",")` per line, re-joined with `";"` and `"\n"` |
| `json` | `JSON.stringify` and `JSON.parse<Item[]>` (Node: `JSON.parse`) of 50k objects whose strings hold accents, CJK and emoji, 3 rounds |
| `append` | 20 strings of about 190k characters, each built by 100k `s += piece` appends of non-ASCII pieces, with a strided `charCodeAt` checksum (the in-place append of #381) |
| `append_char` | 1M one-character `s += "x"` appends onto one string (a tokenizer's or escaper's loop), with a strided checksum |
| `escape` | sigx's `escapeHtml` (`charCodeAt` scan, `substring` pieces appended, `& < > " '`) of text nodes of 16 to 80 characters cut from three 50k-character texts like `char_code_at`'s with one character in 30 to escape, 20 rounds |
| `append_halves` | 100k `s += hi; s += lo` pairs of surrogate halves, each low half joining the high one before it into one code point in place, with a strided checksum |

## Running

```sh
bench/strings_utf16/run.sh [runs] [only-part]   # default 5 runs
```

It builds a release `velt`, builds each part with `--release --backend cranelift` and
`--release --backend llvm` (`n/a` when a build fails), and prints the best wall-clock time per
part. Needs cargo, node, python3, and clang for the LLVM column.

The programs are plain TypeScript with JavaScript's meaning, and their outputs must match Node's:
the last column reports it and must say `yes` for every part.

## Results

`bench/strings_utf16/run.sh 3` on a shared 4-core cloud container (Intel Xeon @ 2.80GHz, Linux
x86_64), Node v22.22; 2026-10-05, commit 9b8847e0b. Best of 3, milliseconds including process
start; the machine is noisy, so compare ratios.

| part | Velt cranelift release | Velt LLVM release | Node | output matches Node |
|---|---:|---:|---:|---|
| append | 89 | 78 | 158 | yes |
| char_code_at | 291 | 256 | 320 | yes |
| csv | 117 | 64 | 287 | yes |
| json | 139 | 105 | 282 | yes |
| sort | 104 | 81 | 349 | yes |

- `char_code_at` indexes code units: on non-ASCII text std steps from the thread's last position
  in the same string (std/lang/string/positions.velt).
- `sort` compares by code units; `append` and `csv` pay for code-unit `charCodeAt`, `slice` and
  `split` translations on non-ASCII text.
