// Usage: node gen.mjs <seed> <outfile>
import { writeFileSync } from "node:fs";
const ANY = process.env.ANY === "1";
export function gen(seed) {
  let s = (seed * 2654435761 + 12345) >>> 0;
  const rnd = () => { s = (s + 0x6d2b79f5) >>> 0; let t = s; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  const ri = (n) => Math.floor(rnd() * n);
  const pick = (a) => a[ri(a.length)];
  const chance = (p) => rnd() < p;
  const many = (lo, hi, f) => Array.from({ length: lo + ri(hi - lo + 1) }, f);

  const STR = ["", "a", "abc", "Hello, World", "aXbXc", "  pad\\t\\n", "\\u00e9t\\u00e9", "e\\u0301", "\\u{1F600}x\\u{1F468}\\u200d\\u{1F469}", "\\u4f60\\u597d\\u4e16\\u754c", "a,b,,c", "1.50", "-0", "0x1F", " 42 ", "1e3", "\\u0130stanbul", "stra\\u00dfe", "\\u03a3\\u03bf\\u03c6\\u03cc\\u03c2", "aaaa", "$1$&", "line1\\nline2\\r\\nline3", "\\ufeffbom\\u00a0", "foo.bar[0]", "\\u2028", "ABCabc123", "the quick brown fox jumps over", "\\0nul", "\\ufb01n", "Infinity", "1_000", ".5", "5.", "abcabcabcabcabcabcabcabcabcabc"];
  const NUM = ["0", "-0", "1", "-1", "2", "3", "7", "10", "0.5", "-0.5", "1.5", "2.5", "-1.5", "0.1", "1.005", "123.456", "1e21", "1.7976931348623157e308", "5e-324", "1e-7", "123456789012345680000", "NaN", "Infinity", "-Infinity", "4294967295", "4294967296", "2147483648", "-2147483649", "9007199254740991", "9007199254740993", "0.000001", "255", "256", "-128", "65536.7", "1e100", "0.1 + 0.2", "1 / 3", "100", "36", "31"];
  const IDX = ["0", "1", "2", "3", "5", "-1", "-2", "-3", "-100", "100", "1.7", "-1.7", "NaN", "Infinity", "-Infinity", "undefined", "2 ** 32", "-(2 ** 32) + 1", "-0"];
  const DEF = IDX.filter((x) => x !== "undefined");
  const RE = ["/a/", "/a/g", "/[a-c]+/gi", "/(\\w)(\\w)?/g", "/(?<x>[a-z])(?<y>\\d)?/", "/(?<x>[a-z])(?<y>\\d)?/g", "/\\s+/g", "/^/gm", "/$/gm", "/(?:)/g", "/(?:)/gu", "/./gu", "/./gs", "/./g", "/\\b/g", "/(a)|(b)/g", "/(a*)*/", "/(a*?)b?/g", "/\\p{L}+/gu", "/\\p{Lu}/u", "/[^a-z]/gi", "/\\d+(?:\\.\\d+)?/g", "/,/", "/,/g", "/a{2,3}/g", "/a{2,3}?/g", "/[\\s\\S]/g", "/\\u{1F600}/u", "/[\\u{1F600}-\\u{1F64F}]/gu", "/a/y", "/[abc]/gy", "/\\W/g", "/(x)?(b)?/g", "/\\r?\\n/", "/[\\u00e0-\\u00ff]/gi", "/\\u03c3/giu", "/((a)|b)+/g", "/(?:a|ab)(?:c|bcd)*/", "/(z)((a+)?(b+)?(c))*/", "/k/iu", "/[^]/g", "/\\bq\\w+/"];
  const REPL = ['""', '"-"', '"$&$&"', '"[$1]"', '"$`|$\'"', '"$$"', '"$2$1"', '"$<x>"', '"$0"', '"$10"', '"$01"', '"\\u{1F600}"'];
  const T = (x) => (ANY ? `String(${x})` : x);
  const str = (d = 0) => {
    if (d <= 0 || chance(0.25)) return chance(ANY ? 0.7 : 0.35) ? pick(sv) : `"${pick(STR)}"`;
    const a = () => str(d - 1), i = () => pick(IDX), n = () => num(d - 1);
    return pick([
      () => `${a()}.slice(${i()}, ${i()})`, () => `${a()}.slice(${i()})`, () => `${a()}.substring(${i()}, ${i()})`,
      () => `${a()}.charAt(${pick(DEF)})`, () => `${a()}.toUpperCase()`, () => `${a()}.toLowerCase()`, () => `${a()}.trim()`, () => `${a()}.trimStart()`, () => `${a()}.trimEnd()`,
      () => `${a()}.padStart(${pick(["0", "5", "12", "3.9", "-1", "NaN"])}, ${pick(['"ab"', '""', '"\\u{1F600}"', "undefined"])})`, () => `${a()}.padEnd(${pick(["0", "5", "12", "3.9"])}, ${pick(['"xyz"', '"\\u{1F600}"'])})`, () => `${a()}.padEnd(9)`,
      () => `${a()}.repeat(${pick(["0", "1", "2", "3.9", "-0.5", "NaN"])})`,
      () => `${a()}.replace(${re()}, ${pick(REPL)})`, () => `${a()}.replace(${a()}, ${pick(REPL)})`, () => `${a()}.replaceAll(${a()}, ${pick(REPL)})`, () => `${a()}.replaceAll(${reG()}, ${pick(REPL)})`,
      () => `${a()}.replace(${re()}, (m: string) => m.toUpperCase() + m.length)`, () => `${a()}.replace(${re()}, (m: string) => "<" + m.length + ">")`, () => `${a()}.replaceAll(${a()}, (m: string, o: number) => "{" + m + o + "}")`,
      () => `${a()}.replace(${pick(["/(\\w)(\\d)?/g", "/(b)?(.)/g"])}, (m: string, p1: string | undefined, p2: string | undefined, off: number, all: string) => "(" + p1 + "|" + p2 + "|" + off + "|" + all.length + ")")`,
      () => `${a()}.concat(${a()}, ${a()})`, () => `(${a()} + ${a()})`, () => `(${a()} + ${n()})`, () => "`${" + a() + "}|${" + n() + "}`",
      () => `${sa(d - 1)}.join(${pick(["", '""', '"-"', '", "', "undefined"])})`, () => `String(${na(d - 1)})`, () => `(${a()}.at(${pick(DEF)}) ?? "none")`,
      () => `(${n()}).toString(${pick(["2", "16", "36", "3", "10", "8", "7", "24"])})`, () => `(${n()}).toFixed(${pick(["0", "1", "2", "5", "20", "100"])})`, () => `(${n()}).toPrecision(${pick(["1", "2", "5", "21", "100"])})`, () => `(${ANY ? num(0).replace(/^n(\d)$/, "+n$1") : n()}).toExponential(${pick(["", "0", "1", "4", "20", "undefined"])})`,
      () => `String(${n()})`, () => `JSON.stringify(${a()})`, () => `String.fromCharCode(${n()}, ${n()})`, () => `String.fromCodePoint(${pick(["65", "0x1F600", "0xD800", "0"])})`,
      () => `encodeURIComponent(${a()})`, () => `encodeURI(${a()})`, () => `decodeURIComponent(${pick(['"%E4%BD%A0"', '"%"', '"a%20b"', '"%C0%80"', '"%F0%9F%98%80"'])})`, () => `[...${T(a())}].reverse().join("")`,
      () => `${a()}.toLocaleUpperCase()`, () => `${re()}.source`, () => `String(${re()})`, () => `${re()}.flags`, () => `(${a()}.match(${re()})?.[0] ?? "null")`, () => `String(JSON.stringify(${date()}))`, () => `${a()}.split("").sort().join("")`,
    ])();
  };
  const re = () => pick(RE), reG = () => pick(RE.filter((r) => /\/[a-z]*g[a-z]*$/.test(r)));
  const num = (d = 0) => {
    if (d <= 0 || chance(0.3)) return chance(ANY ? 0.7 : 0.3) ? pick(nv) : pick(NUM);
    const a = () => num(d - 1), t = () => str(d - 1);
    return pick([
      () => `(${a()} ${pick(["+", "-", "*", "/", "%"])} ${a()})`, () => `(${a()} ${pick(["|", "&", "^", "<<", ">>", ">>>"])} ${a()})`, () => `(~${a()})`, () => `(-${a()})`.replace("(--", "(- -"), () => `((${a()}) ** ${pick(["2", "0.5", "-1", "0", "3", "NaN", "Infinity"])})`,
      () => `Math.${pick(["floor", "ceil", "round", "trunc", "sign", "abs", "sqrt", "cbrt", "fround", "clz32", "log2", "log10"])}(${a()})`, () => `Math.${pick(["sin", "cos", "tan", "exp", "expm1", "log", "log1p", "sinh", "cosh", "tanh", "asin", "acos", "atan", "asinh", "acosh", "atanh"])}(${a()})`,
      () => `Math.${pick(["max", "min", "hypot"])}(${many(0, 4, a).join(", ")})`, () => `Math.${pick(["atan2", "pow", "imul"])}(${a()}, ${a()})`, () => `Math.max(...${na(d - 1)})`,
      () => `Number(${t()})`, () => `parseInt(${t()}, ${pick(["10", "16", "0", "2", "37", "undefined", "1", "36"])})`, () => `parseInt(${t()})`, () => `parseFloat(${t()})`, () => `(+${t()})`, () => `parseFloat(${pick(['"1e1000"', '"-.5e-3x"', '"+5"', '"  \\u00a07"', '"0x10"', '"1e"', '"--1"'])})`, () => `Number(${pick(['"0b101"', '"0o17"', '"-0x1"', '"1e1000"', '"\\u00a05"', '"12px"', '"+.5"', '"."', '"1__0"', '"0B1"'])})`,
      () => `${t()}.length`, () => `${t()}.indexOf(${t()}, ${pick(IDX)})`, () => `${t()}.lastIndexOf(${t()})`, () => `${t()}.lastIndexOf(${t()}, ${pick(IDX)})`, () => `(${t()}.codePointAt(${pick(DEF)}) ?? -7)`, () => `Number(${t()}.search(${re()}))`,
      () => `${na(d - 1)}.${pick(["indexOf", "lastIndexOf"])}(${a()})`, () => `${na(d - 1)}.${pick(["indexOf"])}(${a()}, ${pick(IDX)})`, () => `${na(d - 1)}.lastIndexOf(${a()}, ${pick(DEF)})`, () => `${na(d - 1)}.reduce((p, c) => p + c, 0)`, () => `${na(d - 1)}.findIndex((x) => x > 1)`, () => `${na(d - 1)}.findLastIndex((x) => x > 1)`, () => `(${na(d - 1)}.at(${pick(DEF)}) ?? -9)`, () => `${sa(d - 1)}.length`,
      () => `${ta()}.reduce((p, c) => p + c, 0)`, () => `${ta()}.indexOf(${a()})`, () => `(${ta()}.at(${pick(DEF)}) ?? -9)`, () => `Number((${a()}).toFixed(2))`, () => `${date()}.getTime()`, () => `Date.parse(${dstr()})`, () => `Date.UTC(${pick(["2024", "99", "-1", "1970", "275760"])}, ${pick(["0", "11", "12", "-1", "1.9"])}, ${pick(["1", "31", "0", "-5", "400"])}, ${pick(IDX.filter((x) => x !== "undefined"))})`, () => `${date()}.get${pick(["FullYear", "Month", "Date", "Day", "Hours", "Minutes", "Seconds", "Milliseconds", "TimezoneOffset", "UTCFullYear", "UTCMonth", "UTCDate", "UTCDay", "UTCHours"])}()`,
    ])();
  };
  const DS = ["2024-02-29", "2024-02-30", "2024-02-29T12:34:56", "2024-02-29T12:34:56.789Z", "2024-02-29T24:00:00Z", "2024-13-01", "+275760-09-13T00:00:00Z", "-000001-01-01T00:00:00Z", "-000000-01-01T00:00:00Z", "2024-03-10T02:30:00", "2024-11-03T01:30:00", "Feb 29 2024", "29 Feb 2024 10:00 GMT+0200", "Thu, 01 Jan 1970 00:00:00 GMT", "2024", "2024-06", "2024/06/05", "6/5/2024", "2024-06-05 10:20", "2024-06-05T10:20+05:30", "", "junk", "2024-06-05T10", "Jun 5, 2024 3:04 PM", "2024-06-05T10:20:30.123456Z", "1/1/70", "1/1/49", "2024-1-5", "Wed Jun 05 2024 10:20:30 GMT-0700 (PDT)", "2024-06-05T10:20:60Z", "12:30", "June 2024"];
  const dstr = () => `"${pick(DS)}"`;
  const date = () => chance(ANY ? 0.7 : 0.3) ? pick(dv) : pick([() => `new Date(${dstr()})`, () => `new Date(${num(0)})`, () => `new Date(${pick(["2024", "0", "99", "100", "-1", "1900"])}, ${pick(["0", "1", "2", "10", "12", "-1", "25"])}${chance(0.8) ? `, ${pick(["1", "31", "0", "-1", "10", "3"])}` : ""})`, () => `new Date(2024, ${pick(["2", "10"])}, ${pick(["10", "3"])}, ${pick(["1", "2", "3", "0", "25"])}, 30)`])();
  const na = (d = 0) => { const r = na_(d); return ANY && d > 0 ? `(${r} as number[])` : r; };
  const sa = (d = 0) => { const r = sa_(d); return ANY && d > 0 ? `(${r} as string[])` : r; };
  const na_ = (d = 0) => {
    if (d <= 0 || chance(0.35)) return chance(0.4) ? pick(av) : `[${many(1, 6, () => pick(NUM)).join(", ")}]`;
    const a = () => na(d - 1), i = () => pick(IDX);
    return pick([
      () => `${a()}.slice(${i()}, ${i()})`, () => `${a()}.map((x) => x * 2)`, () => `${a()}.map((x, i) => x + i)`, () => `${a()}.filter((x) => x > 0)`, () => `${a()}.filter((_, i) => i % 2 === 0)`, () => `${a()}.concat(${a()})`, () => `${a()}.concat([${num(0)}])`, () => `[...${a()}, ${num(0)}]`,
      () => `${a()}.toSorted((x, y) => (Object.is(x, y) ? 0 : x !== x ? 1 : y !== y ? -1 : x < y ? -1 : x > y ? 1 : 0))`, () => `${a()}.toReversed()`, () => `${a()}.concat([1]).with(${pick(["0", "-1", "0.9"])}, ${num(0)})`, () => `${a()}.toSpliced(${pick(DEF)}, ${i()}, ${num(0)})`, () => `${a()}.slice().fill(${num(0)}, ${i()}, ${i()})`, () => `${a()}.slice().copyWithin(${pick(DEF)}, ${pick(DEF)}, ${i()})`,
      () => `${a()}.flatMap((x) => [x, x + 1])`, () => `Array.from({ length: ${pick(["0", "3", "2.7"])} }, (_, i) => i * i)`, () => `Array.from(${ta()})`, () => `[...${T(str(d - 1))}].map((c: string) => c.length)`, () => `${sa(d - 1)}.map(Number)`, () => `${sa(d - 1)}.map((x) => parseInt(x))`, () => `Array.of(${num(0)}, ${num(0)})`, () => `[${a()}, ${a()}].flat()`, () => `new Array<number>(3).fill(${num(0)})`, () => `[...new Set(${a()})]`, () => `[...${a()}.keys()]`, () => `${a()}.slice().reverse()`,
    ])();
  };
  const sa_ = (d = 0) => {
    if (d <= 0 || chance(0.25)) return chance(0.4) ? pick(tv) : `[${many(1, 5, () => `"${pick(STR)}"`).join(", ")}]`;
    const a = () => sa(d - 1), t = () => str(d - 1);
    return pick([
      () => `${t()}.split(${pick(['""', '","', '"a"', '"abc"', '" "'])})`, () => `${t()}.split(${pick(['""', '","', '"a"'])}, ${pick(["0", "2", "-1", "1.9", "undefined", "NaN", "2 ** 32 + 1"])})`, () => `${t()}.split(${pick(["/a/", "/,/", "/\\s*/", "/(?:)/", "/(?:)/u", "/[bc]+/", "/$/m", "/,/y", "/\\r?\\n/"])}${chance(0.3) ? ", 3" : ""})`, () => `${t()}.split(${t()})`,
      () => `${a()}.toSorted()`, () => `${a()}.toSorted((x, y) => x.length - y.length)`, () => `${a()}.toSorted((x, y) => x.localeCompare(y)).slice(0, 0)`, () => `${na(d - 1)}.map(String)`, () => `[...${T(t())}]`, () => `Array.from(${T(t())})`, () => `(${t()}.match(${reG()}) ?? ["nomatch"])`, () => `[...${T(t())}.matchAll(${reG()})].map((m) => m[0] + "@" + m.index)`, () => `[...${T(t())}.matchAll(${reG()})].map((m) => Array.from({ length: m.length }, (_, i) => m[i] ?? "U").join("/"))`, () => `[...${T(t())}.matchAll(${reG()})].flatMap((m) => ["x=" + (m.groups?.["x"] ?? "U")])`, () => `${a()}.flatMap((x) => x.split("b"))`, () => `[...new Set(${a()})]`, () => `${a()}.concat(${a()})`, () => `Object.keys({ b: 1, 2: 1, a: 1, 1: 2, "-1": 0, "01": 3 })`, () => `${a()}.slice(${pick(IDX)}, ${pick(IDX)})`, () => `${a()}.filter((x, i, all) => all.indexOf(x) === i)`,
    ])();
  };
  const TA = ["Int8Array", "Uint8Array", "Uint8ClampedArray", "Int16Array", "Uint16Array", "Int32Array", "Uint32Array", "Float32Array", "Float64Array"];
  const ta = () => {
    const T = pick(TA), i = () => pick(IDX);
    const b = `new ${T}(${pick([() => na(0), () => `[${many(1, 6, () => pick(NUM)).join(", ")}]`, () => pick(["0", "3", "4"])])()})`;
    return pick([() => b, () => b, () => `${b}.slice(${i()}, ${i()})`, () => `${b}.subarray(${i()}, ${i()})`, () => `${b}.fill(${num(0)}, ${i()}, ${i()})`, () => `${b}.copyWithin(${pick(DEF)}, ${pick(DEF)}, ${i()})`, () => `${b}.sort()`, () => `${b}.toSorted()`, () => `${b}.reverse()`, () => `${b}.toReversed()`, () => `${b}.map((x) => x * 1.5)`, () => `${b}.filter((x) => x > 0)`, () => `${b}.with(${pick(DEF)}, ${num(0)})`, () => `${b}.toSorted((x, y) => (Object.is(x, y) ? 0 : x !== x ? 1 : y !== y ? -1 : y - x || 0))`, () => `${T}.from([${many(1, 4, () => pick(NUM)).join(", ")}], (x) => x + 1)`, () => `${T}.of(${pick(NUM)}, ${pick(NUM)})`])();
  };
  const bool = (d = 0) => { const t = () => str(d), i = () => pick(IDX); return pick([() => `${t()}.includes(${t()}, ${i()})`, () => `${t()}.startsWith(${t()}, ${i()})`, () => `${t()}.endsWith(${t()}, ${i()})`, () => `${re()}.test(${t()})`, () => `${t()} ${pick(["<", ">", "<=", ">=", "===", "!=="])} ${t()}`, () => `${num(d)} ${pick(["<", ">", "<=", ">=", "===", "!=="])} ${num(d)}`, () => `Number.is${pick(["Integer", "SafeInteger", "Finite", "NaN"])}(${num(d)})`, () => `Object.is(${num(d)}, ${num(d)})`, () => `${na(d)}.includes(${num(0)}, ${i()})`, () => `${na(d)}.some((x) => x < 0)`, () => `${na(d)}.every((x) => x === x)`, () => `${ta()}.includes(${num(0)})`, () => `!!${pick([t, () => num(d)])()}`, () => `new Set(${na(d)}).has(${num(0)})`, () => `isNaN(${num(d)})`])(); };
  const sv = ["s0", "s1", "hi", "lo"], nv = ["n0", "n1"], av = ["a0", "a1"], tv = ["t0", "t1"], dv = ["d0", "d1"];
  const key = () => pick(['"b"', '"a"', '"10"', '"2"', '""', '"\\u00e9"', '"__x"', '"01"', '"-1"', '"4294967295"', '"4294967294"']);
  const json = (d) => d <= 0 || chance(0.2) ? pick([() => (ANY ? pick(NUM) : num(0)), () => (ANY ? `"${pick(STR)}"` : str(0)), () => "null", () => "true", () => "undefined", () => (ANY ? "3" : date()), () => "[]", () => "{}"])() : chance(0.5) ? `[${many(0, 4, () => json(d - 1)).join(", ")}]` : `{ ${[...new Set(many(1, 4, key))].map((k) => `${k}: ${json(d - 1)}`).join(", ")} }`;
  const JT = ['{\\"b\\":1,\\"a\\":[1,2,{\\"c\\":null}],\\"2\\":true,\\"1\\":\\"x\\"}', "[1,2,3]", "-0", "1e400", '\\"\\\\ud83d\\"', '{\\"a\\":1,\\"a\\":2}', "[1,]", "01", '\\"\\\\x\\"', "nul", "", " [ ] ", '{\\"__proto__\\":1}', '\\"\\t\\"', "1.", "[0.1,1E5,-1e-7,123456789012345678901]", '{\\"k\\":{\\"k\\":{\\"k\\":[[]]}}}'];
  let id = 0;
  const stmts = [];
  const add = (body, extra = "") => stmts.push(`function f${id++}(): void {${extra}\n  ${body}\n}`);
  const out = (e) => `p(${id}, ${e});`;
  const mapv = () => `[${many(2, 6, () => `[${pick(["1", "2", "3", "NaN", "-0", "0", "4", "5"])}, ${pick(['"a"', '"b"', '"c"'])}]`).join(", ")}]`;
  const kinds = [
    [2, () => add(`const x = new Set<number>(${na(1)});\n  const y = new Set<number>(${na(1)});\n  ${out(pick(["na([...x.union(y)])", "na([...x.intersection(y)])", "na([...x.difference(y)])", "na([...x.symmetricDifference(y)])", 'String(x.isSubsetOf(y)) + x.isSupersetOf(y) + x.isDisjointFrom(y)', "na([...new Set([...x].filter((e) => y.has(e)))])"]))}`)],
    [2, () => add(out(pick([() => `${na(2)}.reduceRight((p, c) => p + "," + sn(c), "")`, () => `sa(${sa(2)}.slice().sort())`, () => `ss(${sa(2)}.toString())`, () => `ss(String([${na(1)}, ${na(1)}]))`, () => `String(${na(2)}.findLast((x) => x < 2))`, () => `String(${na(2)}.find((x) => x > 2))`, () => `[...${na(1)}.entries()].map(([i, x]) => i + ":" + sn(x)).join()`, () => `ss([${str(1)}, null, undefined, ${str(0)}].join("|"))`, () => `ss([[${num(0)}, ${num(0)}], [], [${num(0)}]].join(";"))`, () => `String([${str(0)}, ${str(0)}, ${str(0)}].map((x) => ${str(0)}.localeCompare(x) === 0))`, () => `na(Array.from(new Map<number, number>([[${num(0)}, 1], [${num(0)}, 2]]).keys()))`, () => `sa(Array.from(new Set<string>(${T(str(2))})))`, () => `na(Array.from(${T(str(1))}, (c: string, i: number) => c.length + i))`])()))],
    [2, () => add(`const m = ${str(1)}.match(${pick(["/(\\w)(\\d)?/", "/(?<a>[a-z]+)(?<b>,)?/", "/(a)|(b)|(c)/", "/^(.*?)(,|$)/", "/(\\d+)\\.?(\\d*)/"])});\n  ${out('m === null ? "null" : String(m.length) + ss(m[0])')}`)],
    [2, () => add(`let o = "";\n  const t: string = ${str(1)};\n  for (const m of t.matchAll(${reG()})) {\n    o += m.index + ":" + m.length + ss(m[0]) + (m[1] === undefined ? "U" : ss(m[1])) + (m[2] ?? "-") + ";";\n  }\n  ${out("o")}`)],
    [2, () => { const c = ri(9); add(`const [p0 = ${num(0)}, , p2 = ${num(0)}, ...pr] = ${na(2)};\n  const [q0 = "e", q1 = "d"] = ${sa(1)};\n  ${out('sn(p0) + sn(p2) + na(pr) + ss(q0) + ss(q1)')}`); }],
    [2, () => add(`const x: Record<string, number> = {};\n  for (const w of ${sa(2)}) {\n    x[w] = (x[w] ?? 0) + 1;\n  }\n  let o = "";\n  for (const k in x) {\n    o += ss(k) + x[k];\n  }\n  ${out('o + Object.values(x).join() + String(Object.keys(x).length) + String(JSON.stringify(x))')}`)],
    [2, () => add(`const m = new Map<string, number[]>();\n  ${sa(2)}.forEach((w, i) => {\n    const q = m.get(w);\n    if (q) {\n      q.push(i);\n    } else {\n      m.set(w, [i]);\n    }\n  });\n  ${out('[...m.entries()].map(([k, v]) => ss(k) + na(v)).join() + m.size')}`)],
    [2, () => add(`const v = { a: ${num(1)}, b: [${T(str(1))}, null, 7], c: { d: ${date()}, e: undefined, f: ${bool(0)} } };\n  ${out(`String(JSON.stringify(v${pick(["", ", null, 1", ', ["a", "b"]', ', ["c", "d", "f"], 2', ", null, 11"])}))`)}`)],
    [1, () => add(`const v = { x: ${na(1)}, s: ${T(str(1))}, m: new Map<string, number>([[${str(0)}, ${num(0)}]]), t: new Set<string>(${sa(1)}), d: ${date()} };\n  const c = structuredClone(v);\n  c.x.push(1);\n  c.m.set("new", 1);\n  ${out('na(v.x) + na(c.x) + ss(c.s) + v.m.size + c.m.size + sa([...c.t]) + sn(c.d.getTime())')}`)],
    [2, () => add(`const x: [number, string][] = ${mapv()};\n  ${out(pick(['[...new Map<number, string>(x)].map(([k, v]) => sn(k) + v).join()', 'x.toSorted((p, q) => (p[1] < q[1] ? -1 : p[1] > q[1] ? 1 : 0)).map(([k, v]) => sn(k) + v).join()', 'JSON.stringify(Object.fromEntries(x.map(([k, v]) => [String(k), v])))', 'JSON.stringify(Object.fromEntries(x.map(([k, v]) => [v, k])))']))}`)],
    [6, () => add(out(`ss(${str(3)})`))], [6, () => add(out(`sn(${num(3)})`))], [3, () => add(out(`na(${na(3)})`))], [3, () => add(out(`sa(${sa(3)})`))], [3, () => add(out(`na(Array.from(${ta()}))`))], [2, () => add(out(`String(${bool(2)})`))],
    [2, () => add(`const v: unknown = ${json(3).replace(/^undefined$/, "1")};\n  ${out(`String(JSON.stringify(v${pick(["", ", null, 2", ', null, "--"', ', ["a", "b", "2"]', ", [1, 2], 1", ", null, 20", ", undefined, 0.9", ', null, "0123456789abc"'])}))`)}`)],
    [0, () => add(`const v: any = JSON.parse("${pick(JT)}");\n  ${out("String(JSON.stringify(v))")}`)], [0, () => add(out(`String(JSON.stringify(JSON.parse("${pick(JT)}"${""})))`))],
    [2, () => add(`const d = ${date()};\n  ${many(0, 3, () => `d.set${pick(["FullYear(2023)", "Month(1)", "Month(13, 1)", "Date(0)", "Date(31)", "Hours(25, 61)", "Hours(2)", "Minutes(-1)", "Seconds(3600.9)", "Milliseconds(-1)", "UTCHours(24)", "UTCDate(-1)", "UTCMonth(1, 30)", "Time(NaN)", "FullYear(2024, 1, 29)", "Time(8.64e15 + 1)", "Time(1.9)", "Minutes(NaN)", "Year(99)"].filter((x) => !x.startsWith("Year")))};`).join("\n  ")}\n  ${out(pick(["sn(d.getTime())", "String(d)", "d.toUTCString()", "d.toDateString()", "d.toTimeString()", "String(JSON.stringify(d))", "d.toLocaleDateString()", "d.toLocaleTimeString()", "d.toLocaleString()", "String(d.valueOf())", "sn(d.getHours() * 100 + d.getMinutes())"]))}`)],
    [2, () => add(`const r = ${re()};\n  const t: string = ${str(1)};\n  let o = "";\n  for (let i = 0; i < 6; i++) {\n    const m = r.exec(t);\n    o += (m === null ? "null" : ss(m[0]) + "@" + m.index + "#" + m.length + "," + String(m[1] ?? "U")) + "/" + r.lastIndex + ";";${chance(0.2) ? "\n    if (i === 2) r.lastIndex = 1;" : ""}\n  }\n  ${out("o")}`)],
    [2, () => add(`const m = new Map<number, string>(${mapv()});\n  let o = "";\n  let n = 0;\n  ${pick(["for (const [k, v] of m) {", "for (const k of m.keys()) { const v = \"\";"]).replace(/^(.*)$/, "$1")}\n    o += k + v + " ";\n    if (n++ < 8) {\n      ${many(1, 3, () => pick(["m.delete(k);", "m.set(k + 10, \"n\");", "m.delete(k + 1);", "m.delete(2);", "m.set(2, \"z\");", "if (n === 2) m.clear();", "m.delete(1); m.set(1, \"r\");", "if (n === 3) m.set(-0, \"q\");", "m.delete(NaN);"])).join("\n      ")}\n    }\n  @END\n  ${out(`o + "|" + m.size + "|" + [...m].map(([k, v]) => sn(k) + v).join()`)}`)],
    [2, () => add(`const m = new Set<string>(${sa(1)});\n  let o = "";\n  let n = 0;\n  for (const k of m) {\n    o += ss(k) + " ";\n    if (n++ < 6) {\n      ${many(1, 3, () => pick(["m.delete(k);", "m.add(k + \"!\");", "m.delete(\"a\"); m.add(\"a\");", "if (n === 2) m.clear();", "m.add(k);"])).join("\n      ")}\n    }\n  }\n  ${out(`o + "|" + m.size + "|" + sa([...m])`)}`)],
    [2, () => add(`const x = ${na(2)}.slice();\n  let o = "";\n  ${many(1, 4, () => pick([() => `o += na(x.splice(${pick(DEF)}, ${pick(IDX.filter((q) => q !== "undefined"))}${chance(0.5) ? ", 77, 78" : ""})) + ";";`, () => `o += na(x.splice(${pick(DEF)})) + ";";`, () => `o += String(x.pop()) + ";";`, () => `o += String(x.shift()) + ";";`, () => `o += x.unshift(${pick(NUM)}, 5) + ";";`, () => `o += x.push(${pick(NUM)}) + ";";`, () => "x.reverse();", () => "x.sort((p, q) => (Object.is(p, q) ? 0 : p !== p ? 1 : q !== q ? -1 : p < q ? 1 : p > q ? -1 : 0));", () => "if (x.length > 2) x.length = 2;", () => `x.copyWithin(${pick(DEF)}, ${pick(DEF)});`])()).join("\n  ")}\n  ${out(`o + "|" + na(x)`)}`)],
    [1, () => { const n = pick([5, 12, 33, 70, 600]); add(`const x = Array.from({ length: ${n} }, (_, i) => ({ k: (i * ${pick([7, 13, 31])}) % ${pick([2, 3, 5, 9])}, i }));\n  x.sort((p, q) => ${pick(["p.k - q.k", "q.k - p.k", "0", "p.k === q.k ? 0 : p.k < q.k ? -1 : 1"])});\n  ${out(`x.map((e) => e.k + ":" + e.i).join()`)}`); }],
    [1, () => add(`const x: (number | undefined)[] = [${many(2, 7, () => pick([...NUM.filter((q) => q !== "NaN"), "undefined", "undefined"])).join(", ")}];\n  x.sort(${pick(["(p, q) => (p === q ? 0 : (p ?? 0) < (q ?? 0) ? -1 : (p ?? 0) > (q ?? 0) ? 1 : 0)"])});\n  ${out("x.map((e) => String(e)).join()")}`)],
    [2, () => { const T = pick(TA); add(`const b = new ArrayBuffer(${pick(["8", "16"])});\n  const w = new DataView(b);\n  ${many(1, 4, () => `w.set${pick(["Int8", "Uint8"])}(${ri(8)}, ${num(0)});`).join("\n  ")}\n  ${many(1, 3, () => { const k = pick(["Int16", "Uint16", "Int32", "Uint32", "Float32", "Float64"]); return `w.set${k}(${pick(["0", "1", "2", "3", "9"])}, ${num(0)}${pick(["", ", true", ", false"])});`; }).join("\n  ")}\n  ${out(`na(Array.from(new ${T}(b, ${pick(["0", "8", "4", "1"])}))) + na(Array.from(new Uint8Array(b)))`)}`); }],
    [1, () => { const T = pick(TA); add(`const x = new ${T}(6);\n  x.set(${pick([na(0), ta(), ta()])}, ${pick(["0", "1", "5", "-1", "1.5"])});\n  x[${pick(["0", "5"])}] = ${num(1)};\n  x[1] ${pick(["+=", "*=", "-=", "|="])} ${num(0)};\n  ${out("na(Array.from(x)) + x.join() + String(x)")}`); }],
    [2, () => add(`console.log(${id}, ${pick([() => str(2), () => num(2), () => na(2), () => sa(2), () => ta(), () => date(), () => `new Map(${mapv().replace(/\[/, "[")} as [number, string][])`, () => `new Set(${na(1)})`, () => `[${str(1)}, ${num(1)}, ${re()}, ${bool(0)}, null, undefined]`, () => `{ a: ${na(1)}, "b-c": ${str(1)}, d: ${date()} }`])()});`)],
    [1, () => add(`const o: Record<string, number> = {};\n  ${many(2, 6, () => `o[${key()}] = ${num(0)};`).join("\n  ")}\n  delete o[${key()}];\n  ${out(`Object.entries(o).map(([k, v]) => ss(k) + sn(v)).join() + JSON.stringify(o) + Object.keys(o).length`)}`)],
    [0, () => add(`const g = Object.groupBy(${sa(2)}, (x) => ${pick(["String(x.length)", "x.slice(0, 1)", "x"])});\n  ${out("Object.entries(g).map(([k, v]) => ss(k) + sa(v ?? [])).join()")}`)],
    [1, () => add(out(`${pick(["structuredClone(" + na(1) + ").length", "sn(Number.parseFloat(" + str(1) + "))", "Array.from(new Set(" + sa(1) + ").entries()).length", "[..." + sa(1) + ".entries()].map(([i, x]) => i + ss(x)).join()", `[${many(1, 5, () => str(0)).join(", ")}].sort((x, y) => (x < y ? -1 : x > y ? 1 : 0)).map(ss).join()`, `BigInt(${pick(['"0x1F"', '" 12 "', '"-5"', "9007199254740993", '"1.5"', '""', "1e21"])}).toString(${pick(["", "2", "16"])})`, `BigInt.asIntN(${pick(["8", "64", "1"])}, ${pick(["BigInt(255)", "BigInt(-1)", "BigInt(2) ** BigInt(63)"])}) + "/" + BigInt.asUintN(8, BigInt(-1))`])}`))],
  ];
  const total = kinds.reduce((a, k) => a + k[0], 0);
  const N = 25;
  for (let i = 0; i < N; i++) { let r = rnd() * total; for (const [w, f] of kinds) { r -= w; if (r < 0) { f(); break; } } }
  const src = stmts.map((x) => x.replace("@END", x.includes("m.forEach(") ? "});" : "}"));
  const head = `const hi: string = "a\\u{1F600}".slice(0, 2);
const lo: string = "\\u{1F600}b".slice(1);
const s0: string = "${pick(STR)}";
const s1: string = "${pick(STR)}";
const n0: number = ${pick(NUM)};
const n1: number = ${pick(NUM)};
const a0: number[] = [${many(0, 7, () => pick(NUM)).join(", ")}];
const a1: number[] = [${many(2, 5, () => pick(NUM)).join(", ")}];
const t0: string[] = [${many(1, 5, () => `"${pick(STR)}"`).join(", ")}];
const t1: string[] = [${many(0, 5, () => `"${pick(STR)}"`).join(", ")}];
const d0: Date = new Date(${dstr()});
const d1: Date = new Date(${pick(["0", "1717582830123", "-1", "8.64e15", "NaN", "951782400000"])});
`;
  return { src, head: ANY ? head.replace(/^const (s0|s1|hi|lo|n0|n1|d0|d1): \w+ =/gm, "const $1: any =") : head };
}
export const PRE = `function ss(s: string): string {
  let o = "'";
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    o += c >= 32 && c < 127 ? s.charAt(i) : "<" + c.toString(16) + ">";
  }
  return o + "'";
}
function sn(n: number): string {
  return Object.is(n, -0) ? "-0" : String(n);
}
function na(x: number[]): string {
  return "[" + x.map((e) => sn(e)).join(" ") + "]";
}
function sa(x: string[]): string {
  return "[" + x.map((e) => ss(e)).join(" ") + "]";
}
function p(id: number, s: string | number): void {
  console.log("#" + id + " " + s);
}
function run(id: number, f: () => void): void {
  try {
    f();
  } catch (e) {
    console.log("#" + id + " threw " + (e instanceof Error ? e.name : "other"));
  }
}
`;
export function program(seed, skip = new Set()) {
  const { src, head } = gen(seed);
  const keep = src.map((x, i) => [x, i]).filter(([, i]) => !skip.has(i));
  return PRE + head + keep.map(([x]) => x).join("\n") + "\n" + keep.map(([, i]) => `run(${i}, f${i});`).join("\n") + "\n";
}
