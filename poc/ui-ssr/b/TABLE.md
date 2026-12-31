# A and B, the whole table

Library and apps of commit 678620a53d. One cloud machine, 4 virtual cores, nothing else of ours running; A and B in turn. Both built by the same compiler, this branch's release build without LTO (sha256 e96dd4dfb0fc…), Chromium of the Playwright on the machine. A: the body of a component runs once, signals are live. B: setup and a render function.

Programs (sha256, first 12): `bench` A a7047ef621ac, B 13106e2e3bd8; `server` A 529279005fa4, B 49ec6eaf7278; browser bench A 02dac5d6410a, B 4e24fde5c642; shop A e62910a23655, B 1078737d60bf; shop's script A 136491a8504f, B c6f5c6da3530. The pages of A and B are the same bytes.

## Server

| one render | A | B | B / A |
|---|---:|---:|---:|
| **instructions** (`bench/ir.sh`): list | 0.812 M | 0.760 M | 0.94 |
| small page | 15.5 k | 16.8 k | 1.09 |
| table, 1,000 rows | 2.83 M | 2.86 M | 1.01 |
| deep tree, 265,720 components | 56.3 M | 91.8 M | **1.63** |
| the same as plain functions | 56.3 M | 56.3 M | 1.00 |
| **ms** (`bench/whole.sh time 9`, median): list | 0.075 | 0.066 | 0.88 |
| small page | 0.0013 | 0.0015 | 1.15 |
| table | 0.289 | 0.287 | 0.99 |
| deep tree | 5.22 | 8.28 | **1.59** |
| the same as plain functions | 5.22 | 5.16 | 0.99 |

| renders a second, no HTTP (`threads 5`, median) | A, 1 thread | B | A, 4 threads | B |
|---|---:|---:|---:|---:|
| list | 11,885 | 14,173 | 37,065 | 47,125 |
| small page | 720 k | 610 k | 1,627 k | 1,477 k |
| table | 3,400 | 3,307 | 12,254 | 10,340 |
| deep tree | 138 | 110 | 276 | 211 |

These spread by up to a third from round to round; a difference under 20 % says nothing here.

| HTTP, 64 connections (`http 3`, median; the load comes from the same machine) | A, 1 thread | B | A, 4 threads | B |
|---|---:|---:|---:|---:|
| list, 28 KB: requests/s | 8,717 | 9,318 | 30,695 | 32,084 |
| p99, ms | 8.7 | 7.7 | 35 | 36 |
| memory after it, MB | 16.7 | 13.8 | 18.2 | 16.6 |
| table, 179 KB: requests/s | 2,748 | 2,699 | 9,007 | 8,851 |
| p99, ms | 28 | 29 | 115 | 119 |
| memory after it, MB | 7.8 | 8.3 | 10.5 | 12.6 |

The table's four rows are from a second run (5 rounds, servers 14fc1d10027c and 4281ce9fe670). In the first A answered a quarter fewer requests: its server gave `<Table …/>` as a value, which is built as strings, where the other benchmarks and B write it. That was the bench's fault (4.7 M instructions a request against 3.2), not the library's; but an app can fall into it too, and nothing says so.

**The deep tree.** It was 1.72 times A and is 1.63 (1.59 in ms). What is left is 134 instructions for each component, by profile: 53 to ask the allocator for the render function's closure and give it back, 81 to fill, call and drop it. None of it is in the library: the closure is the model. A component without setup can be a plain function and costs what it costs in A. For the others Velt could put a closure that doesn't outlive the function that calls it on the stack; that would be a general ability. The smallest program that shows it, instructions a call:

```ts
function setup(depth: number, at: number): () => number {
  return () => (depth <= 1 ? at % 7 : sum(depth - 1, at * 2) + sum(depth - 1, at * 2 + 1));
}
function sum(depth: number, at: number): number {
  return setup(depth, at)();   // 107; with the body of setup written here as `const show = () => …; return show();` 24.5, as without a closure
}
```

 In a page with content the share is small: the list is faster in B.

## Browser

`bench/browser/run.mjs 9`, script time until the page has changed, median of 9, KB allocated.

| | 1,000 rows: A ms | KB | B ms | KB | 10,000 rows: A ms | KB | B ms | KB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| first show | 10.0 | 3,063 | 9.9 | 2,193 | 81 | 28,195 | 65 | 17,891 |
| hydrate | 6.5 | 3,040 | 8.3 | 2,823 | 69 | 29,387 | 62 | 22,895 |
| like in one row (again) | 0.4 (0.1) | 18 (1) | 0.5 (0.1) | 19 (1) | 0.6 (0.2) | 18 (1) | 0.7 (0.3) | 19 (1) |
| a signal every row reads | 1.4 | 261 | 2.2 | 607 | 15.0 | 2,639 | 20.7 | 5,700 |
| filter, first and second key | 3.2, 1.6 | 373, 261 | 3.7, 1.7 | 278, 623 | 34, 20 | 3,885, 2,123 | 35, 20 | 2,702, 1,332 |
| filter cleared | 5.8 | 1,864 | 4.3 | 1,338 | 57 | 17,415 | 42 | 10,492 |
| every 10th row changed | 0.5 | 44 | 0.9 | 724 | 4.0 | 358 | 7.8 | 933 |
| swap two rows | 0.7 | 176 | 0.7 | 465 | 4.8 | 2,173 | 6.7 | 1,222 |
| add 1,000 | 9.6 | 3,332 | 7.0 | 2,292 | 14.5 | 6,045 | 10.0 | 2,433 |
| clear | 8.3 | 1,030 | 7.0 | 400 | 62 | 3,775 | 55 | 1,038 |

| | A | B |
|---|---:|---:|
| deep tree, 2,047 components, ms | 3.5 and 4.0 | 7.8 and 9.1; as plain functions 6.5 |
| a key in a form of 10 inputs, ms | 0.2 to 0.5 | 0.2 to 0.3 |

A like in one row takes the same with 1,000 and 10,000 rows, but for 0.2 ms.

Script, gzip: this bench A 3.8 KB, B 7.5 (sigx 14.7); the shop A 4.8, B 7.7 (8.5 before an app could leave out the inputs, the portal and the error scope it doesn't use). What B's holds beyond A's: the blocks and their comparing, props that are followed, any renderer (about 0.5).

## Building and saving

| | A | B |
|---|---:|---:|
| 200 components, `velt check`, ms, median of 5 | 348 | 383 |
| `velt build --release`, ms, median of 5 (first) | 1,932 (2,107) | 2,046 (4,884) |
| that program, KB | 610 | 1,096 |
| the shop, KB | 5,389 | 5,880 |
| a text saved in `velt dev`, ms, 3 runs of 9, medians | 39, 44, 42 | 59, 50, 49 |
| an element put in, ms, 1 run | 650 | 731 |

The element row stays in the bench (`bench/dev_save.py <app> element`), to be measured again when `main`'s work on such saves is in.
