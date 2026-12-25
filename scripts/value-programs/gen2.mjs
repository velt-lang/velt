import { PRE as P0 } from "./gen.mjs";
export function gen(seed) {
  let s = (seed * 2654435761 + 777) >>> 0;
  const rnd = () => { s = (s + 0x6d2b79f5) >>> 0; let t = s; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  const ri = (n) => Math.floor(rnd() * n), pick = (a) => a[ri(a.length)], chance = (p) => rnd() < p;
  const many = (lo, hi, f) => Array.from({ length: lo + ri(hi - lo + 1) }, f);
  const STR = ["", "a", "abc", "a b", "a+b", "%41", "%zz", "&=", "\\u00e9", "\\u{1F600}", "\\u4f60", "x=1&y=2", "a/b", "../c", "A", "Z", "_", "\\n", "\\\"q\\\"", "'", "~!*()", "10", "9", "b", "B", "\\u00df", "\\u0000", "\\x7f", "\\u2028"];
  const q = () => `"${pick(STR)}"`;
  const NUM = ["0", "-0", "1", "-1", "2", "3", "7", "0.5", "-1.5", "2.5", "1234.5678", "1234567.891", "1e21", "1e-7", "NaN", "Infinity", "-Infinity", "255", "256", "65536", "4294967296", "-2147483649", "0.1", "1.005", "999.995", "123456789"];
  const n = () => pick(NUM);
  const BIG = ["0n", "1n", "-1n", "7n", "-7n", "255n", "2n ** 64n", "-(2n ** 63n)", "10n ** 30n", "123456789012345678901234567890n", "(1n << 100n) - 1n", "-(1n << 65n)"];
  const b = (d = 1) => d <= 0 || chance(0.3) ? `(${pick(BIG)})` : pick([
    () => `(${b(d - 1)} ${pick(["+", "-", "*", "&", "|", "^"])} ${b(d - 1)})`, () => `(${b(d - 1)} ${pick(["/", "%"])} ${b(d - 1)})`, () => `(${b(d - 1)} ${pick(["<<", ">>"])} ${pick(["0n", "1n", "64n", "65n", "-3n"])})`,
    () => `(-${b(d - 1)})`, () => `(~${b(d - 1)})`, () => `BigInt.asIntN(${pick(["1", "8", "64", "65"])}, ${b(d - 1)})`, () => `BigInt.asUintN(${pick(["0", "8", "64", "100"])}, ${b(d - 1)})`, () => `BigInt(${pick(["12", "-5", "2 ** 70", '"0xff"', '" 42 "', '"-9"', '""', '"0b101"', "true", "1e21"])})`, () => `(${b(d - 1)} ** ${pick(["0n", "1n", "5n", "13n"])})`])();
  const J = (d = 2) => d <= 0 || chance(0.35) ? pick(["1", "-0", "1e3", "1.5e-9", "true", "null", '""', '"a\\\\u0041\\\\n"', '"\\\\ud83d\\\\ude00"', '"\\\\ud83d"', "123456789012345678901", '"2020-01-01"', "0.1", "1E400"]) : chance(0.5) ? `[${many(0, 3, () => J(d - 1)).join(pick([",", " , "]))}]` : `{${many(0, 4, () => `"${pick(["a", "b", "1", "0", "x y", "", "\\\\u0062"])}":${J(d - 1)}`).join(",")}}`;
  const V = (d = 2) => d <= 0 || chance(0.35) ? pick([q, n, () => "null", () => "undefined", () => "true", () => `new Date(${pick(["0", "NaN", "1e12"])})`, () => `[${n()}, ${n()}]`, () => `new Map([[1, 2]])`, () => `new Set([1])`, () => `new Uint8Array([1, 2])`])() : chance(0.5) ? `[${many(0, 4, () => V(d - 1)).join(", ")}]` : `{ ${[...new Set(many(0, 4, () => pick(["a", "b", "2", "1", '"x-y"', '""', "toStr"])))].map((k) => `${k}: ${V(d - 1)}`).join(", ")} }`;
  const PATHS = ["", ".", "..", "/", "//", "/a/b/c.txt", "a/b/../c", "./x/", "/a//b/./c/..", "../../q", "/..", "a.b.c", ".bashrc", "a/.b.", "/x.y/z", "..a", "a/", "file.tar.gz", "C:\\\\x"];
  const pa = () => `"${pick(PATHS)}"`;
  const URLS = ["http://user:pa%20ss@Example.COM:80/a/../b/./c?q=1&q=2#h", "https://a.b/%7Efoo/\\u00e9?x=\\u00e9 y#z z", "https://h:443", "http://h:8080/", "file:///C:/a/../b", "http://[::1]:3000/x", "http://1.2.3/", "http://0x7f.1/", "mailto:a@b.c", "data:text/plain,hi there", "http://h/a\\\\b", "http://h?x", "http://h/%zz%41", "http://h/a;b=1,c", "ws://h:80/s", "http://h/..//x", "nope", "http://", "http://a b/"];
  const REL = ["../x?y#z", "/abs", "//other/p", "?q=2", "#frag", "", "a/./b/../c", "http:foo", "x:y", ".", "..", "\\\\w"];
  const usp = () => pick([() => `new URLSearchParams(${q()})`, () => `new URLSearchParams("${pick(["a=1&b=2&a=3", "?x=%20+y&&=v&k", "a=%E9&b=%F0%9F%98%80", "z=1&a=2&m=3&a=1", "a==b&c=d=e"])}")`, () => `new URLSearchParams([[${q()}, ${q()}], ["k", ${q()}]])`, () => `new URLSearchParams({ a: ${q()}, b: ${q()} })`])();
  const it = () => pick([() => `cnt(${ri(8)})`, () => `new Set<number>([${many(1, 6, () => ri(9)).join(", ")}]).values()`])();
  const itc = () => { let e = it(); for (let k = 1 + ri(3); k--; ) e += pick([".map((x) => x * 2)", ".map((x, i) => x + i)", ".filter((x) => x % 2 === 0)", ".filter((x, i) => i !== 1)", ".take(3)", ".take(0)", ".drop(2)", ".drop(0)", ".flatMap((x) => [x, -x])", ".take(100)"]); return e; };
  const set = () => `new Set<number>([${many(0, 6, () => ri(8)).join(", ")}])`;
  const buf = () => pick([() => `Buffer.from(${q()})`, () => `Buffer.from(${pick(['"68656c6c6f"', '"6g66"', '"abc"', '"FFfe"'])}, "hex")`, () => `Buffer.from(${pick(['"aGVsbG8="', '"aGVsbG8"', '"_-8="', '"a GV\\ns"', '"=="', '"YQ==YQ"'])}, "base64")`, () => `Buffer.from([${many(0, 9, () => pick(["0", "1", "127", "128", "255", "256", "-1", "3.7", "237", "160"])).join(", ")}])`, () => `Buffer.concat([Buffer.from(${q()}), Buffer.from("xyz")]${chance(0.4) ? `, ${ri(9)}` : ""})`])();
  const enc = () => pick(['"utf8"', '"hex"', '"base64"', '"latin1"', '"ascii"', '"utf16le"', '"base64url"', '"binary"']);
  const idx = () => pick(["0", "1", "2", "-1", "-3", "4", "100"]);
  const loc = () => pick(['"en-US"', '"en-US"', '"de-DE"', '"en-GB"', "undefined"]);
  const nfo = () => `{ ${[...new Map(many(0, 3, () => pick([["minimumFractionDigits", () => ri(4)], ["maximumFractionDigits", () => 3 + ri(4)], ["style", () => '"percent"'], ["useGrouping", () => pick(["false", "true"])], ["minimumIntegerDigits", () => 1 + ri(5)], ["maximumSignificantDigits", () => 1 + ri(6)], ["notation", () => '"compact"'], ["signDisplay", () => pick(['"always"', '"never"', '"exceptZero"'])]]))).entries()].map(([k, v]) => `${k}: ${v()}`).join(", ")} }`;
  const stmts = []; const add = (body) => stmts.push(`function f${stmts.length}(): void {\n  ${body.replace(/@/g, String(stmts.length))}\n}`);
  const P = (e) => `p(@, ${e});`;
  const kinds = [
    [3, () => add(`const v: unknown = JSON.parse('${J(3).replace(/'/g, "")}');\n  ${P(`JSON.stringify(v${pick(["", ", null, 2", ', null, "--"', ", null, 20", ", null, 0"])})`)}`)],
    [2, () => add(`let o = "";\n  const v: unknown = JSON.parse('${J(3)}', (k: string, x: unknown) => { o += k + ","; return ${pick(["x", 'k === "a" ? undefined : x', 'typeof x === "number" ? x + 1 : x', 'k === "0" ? "z" : x', "Array.isArray(x) ? x.length : x"])}; });\n  ${P("ss(o) + JSON.stringify(v)")}`)],
    [4, () => add(P(`String(JSON.stringify(${V(3)}${pick(["", "", ", null, 2", ', ["a", "b"]', ', ["1", "a"], 1', ', (k: string, x: unknown) => (k === "b" ? undefined : x)', ', (k: string, x: unknown) => (typeof x === "number" ? String(x) : x), 1'])}))`))],
    [4, () => add(`console.log("#" + @, ${pick([() => V(3), () => `${V(1)}, ${V(2)}`, () => `new Map<unknown, unknown>([[${V(1)}, ${V(1)}], [${n()}, ${V(1)}]])`, () => `new Set<unknown>([${V(1)}, ${V(1)}])`, () => `[${many(3, 30, () => n()).join(", ")}]`, () => `[${many(3, 9, q).join(", ")}]`, () => `new Float64Array([${n()}, ${n()}])`, () => `${usp()}`])()});`)],
    [2, () => add(`console.log("#" + @ + " ${many(1, 4, () => pick(["%s", "%d", "%i", "%f", "%j", "%o", "%O", "%%", "%c", "%x", "a", "%"])).join(" ")}", ${many(0, 4, () => V(1)).join(", ") || "1"});`)],
    [3, () => add(P(`ss(path.${pick([() => `join(${pa()}, ${pa()})`, () => `normalize(${pa()})`, () => `basename(${pa()}${chance(0.5) ? ', ".txt"' : chance(0.3) ? ', ".gz"' : ""})`, () => `dirname(${pa()})`, () => `extname(${pa()})`])()})`))],
    [3, () => add(`const u = new URL("${pick(URLS)}"${chance(0.35) ? "" : ""});\n  ${chance(0.5) ? `u.${pick([() => `pathname = ${q()}`, () => `search = ${q()}`, () => `hash = ${q()}`, () => `port = "${pick(["", "80", "443", "8080", "99999", "x"])}"`, () => `host = "${pick(["z.y:9", "q", ""])}"`, () => `protocol = "${pick(["https", "ftp:", "foo"])}"`, () => `username = ${q()}`])()};` : ""}\n  ${P(`[u.href, u.origin, u.host, u.port, u.pathname, u.search, u.hash, u.username, u.password, u.protocol].map(ss).join()`)}`)],
    [2, () => add(P(`ss(new URL("${pick(REL)}", "${pick(["http://h/a/b/c?d#e", "https://x.y", "file:///a/b", "http://h/a/b/"])}").href)`))],
    [3, () => add(`const u = ${usp()};\n  ${many(0, 3, () => pick([() => `u.append(${q()}, ${q()});`, () => `u.set("a", ${q()});`, () => `u.delete("a");`, () => "u.sort();", () => `u.delete("a", "1");`])()).join("\n  ")}\n  ${P(`ss(u.toString()) + u.size + [...u].map(([k, v]) => ss(k) + ss(v)).join() + String(u.get("a")) + u.getAll("a").length + u.has("a", "1")`)}`)],
    [4, () => add(P(pick([() => `na([...${itc()}])`, () => `na(${itc()}.toArray())`, () => `sn(${itc()}.reduce((x, y) => x * 2 + y, 1))`, () => `String(${itc()}.${pick(["some", "every", "find"])}((x) => x > 3))`, () => `na(Array.from(${itc()}, (x, i) => x * i))`])()))],
    [2, () => add(P(`na([...${set()}.${pick(["union", "intersection", "difference", "symmetricDifference"])}(${set()})]) + ${set()}.${pick(["isSubsetOf", "isSupersetOf", "isDisjointFrom"])}(${set()})`))],
    [4, () => add(`const x = ${buf()};\n  ${P(pick([() => `ss(x.toString(${enc()}))`, () => `ss(x.subarray(${idx()}, ${idx()}).toString("hex"))`, () => `x.indexOf(${pick(['"l"', "0", '"xyz"', '""'])}) + "," + x.lastIndexOf(${pick(['"l"', "0"])}) + x.includes("a")`, () => `ss(x.toString("utf8", ${ri(4)}, ${ri(9)}))`, () => `x.fill(${pick(['"ab"', "300", '"é"'])}, ${ri(3)}).toString("hex")`, () => `x.write(${q()}, ${ri(3)}) + x.toString("hex")`, () => `Buffer.byteLength(${q()}, ${enc()}) + ss(x.toString("latin1"))`])())}`)],
    [2, () => add(P(pick([() => `ss(btoa(${q()}))`, () => `ss(atob(${pick(['"aGk="', '"aGk"', '" a G k = "', '"a"', '"a==="', '"/+8="'])}))`, () => `na(Array.from(new TextEncoder().encode(${q()})))`, () => `ss(new TextDecoder(${pick(["", '"utf-8"', '"utf-8", { ignoreBOM: true }'])}).decode(new Uint8Array([${many(0, 6, () => pick(["65", "0xc3", "0xa9", "0xf0", "0x9f", "0x98", "0x80", "0xed", "0xa0", "0xef", "0xbb", "0xbf", "0"])).join(", ")}])))`])()))],
    [2, () => add(`const e = new ${pick(["Error", "TypeError", "RangeError"])}(${q()});\n  ${P(`String(e) + e.name + ss(e.message) + JSON.stringify(e)`)}`)],
    [2, () => add(`const m = new Map<string, number>();\n  for (const k of [${many(2, 8, q).join(", ")}]) m.set(k, (m.get(k) ?? 0) + 1);\n  m.delete(${q()});\n  ${P(`[...m].map(([k, v]) => ss(k) + v).join() + JSON.stringify(Object.fromEntries(m))`)}`)],
    [2, () => add(P(`sa([${many(2, 8, q).join(", ")}].sort((x, y) => x.localeCompare(y)))`))],
  ];
  const total = kinds.reduce((a, k) => a + k[0], 0);
  for (let i = 0; i < 25; i++) { let r = rnd() * total; for (const [w, f] of kinds) { r -= w; if (r < 0) { f(); break; } } }
  return { src: stmts, head: "" };
}
export const PRE = `import * as path from "node:path";
${P0}function* cnt(n: number): Generator<number> {
  for (let i = 0; i < n; i++) yield i;
}
`;
export function program(seed, skip = new Set()) {
  const { src, head } = gen(seed);
  const keep = src.map((x, i) => [x, i]).filter(([, i]) => !skip.has(i));
  return PRE + head + keep.map(([x]) => x).join("\n") + "\n" + keep.map(([, i]) => `run(${i}, f${i});`).join("\n") + "\n";
}
