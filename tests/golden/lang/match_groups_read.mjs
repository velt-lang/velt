// Every way a program reads a group of `s.match(re)`: as Node, and what needs an array keeps one.
const RX = /^(\w+)=(\w+)?;?(\d+)?$/;
function want(s) { return s.toUpperCase(); }
function gen (x) { return x; }
const table = { a: 1, b: 2 };
function f1(s) { const m = s.match(RX); return m ? m[1].length + m[1].toUpperCase() : ""; }
function f2(s) { const m = s.match(RX); return parseInt(m[3]) + Number(m[3]); }
function f3(s) { const m = s.match(RX); return want(m[1]) + m[1] + "x" + `${m[1]}`; }
function f4(s) { const m = s.match(RX); return { k: m[1], v: m[2] ?? "" }; }
function f5(s) { const m = s.match(RX); switch (m[1]) { case "a": return "A"; default: return "?"; } }
function f6(s) { const m = s.match(RX); return table[m[1]]; }
function f7(s) { const m = s.match(RX); let r = ""; for (const i of [1, 2, 3]) r += m[i] === undefined ? "-" : m[i]; return r; }
function f8(s) { const m = s.match(RX); const out = []; out.push(m[1]); let x = m[1]; x = x + "b"; out.push(x); return out.join(); }
function f9(s) { const m = s.match(RX); return (m && m[1]) || "none"; }
function f10(s) { const m = s.match(RX); return m ? m[2] : undefined; }
function f11(s) { return s.match(RX)?.[1]?.trim() ?? "nothing"; }
function f12(s) { const m = s.match(RX); const g = gen(m[1]); const [a, b] = [m[1], g]; return a === b && m[1] === "a"; }
function f13(s) { const m = s.match(RX); return [m[1], m[2] || "e", m[3] ? 1 : 0].join(); }
function f14(s) { let n = 0; const m = s.match(RX); while (m && n < 2) n++; return n; }
function f15(s) { const m = s.match(RX); if (m == null || m[2] == null) return "a"; return m[2]; }
function f16(s) { const m = s.match(RX); if (!m) return 0; const n = m[1] ? +m[3] : 0; return m.index + (Number.isNaN(n) ? 0 : n); }
function f17(s) { const m = s.match(RX); return m[2]; }
function f18(s) { const m = s.match(RX); const o = new Map (); o.set(m[1], m[1]); return (o.get(m[1]) ?? "") + o.size; }
function f19(s) { const m = s.match(RX); try { return m[1].padEnd(3, "."); } finally { if (m.length > 9) console.log("no"); } }
async function f20(s) { const m = s.match(RX); await Promise.resolve(); const t = await Promise.all([m[1], m[1]].map(async (x) => x + (m[2] === undefined))); return t.join(); }
class K { #s; constructor(s) { const m = s.match(RX); this.#s = m[1]; } get s() { return this.#s; } static of(s) { const m = s.match(RX); return m && new K(s); } }
const objs = ["a=b", "c="].map((s) => { const m = s.match(RX); return { name: m[1], val: m[2] }; });
function f21(s) { const m = /^\s*$/.test(s) ? null : s.match(RX); return m?.[1]; }
function f22(s) { let m = s.match(RX); if (!m) m = "z=z".match(RX); return m [1]; }
function f23(s) { return !!s.match(RX) && s.match(RX) !== null ? "yes" : "no"; }
function f24(s) { if (s.match(/(a)?/)) return 1; return 2; }
function f25(s) { const m = s.match(RX); const { length } = m; return length; }
function f26(s) { const m = s.match(RX); return JSON.stringify(m[1]) + typeof m[1] + (m[1] < "b"); }
function t1(s) { const m = s.match(RX); return [m[3] ? 1 : 0, !m[3], m[3] || "d", m[3] === "4", m[3] !== "4"].join(); }
function t2(s) { const m = s.match(RX); return [m[3] < "b", m[3] > "b", m[3] === ""].join(); }
function t3(s) { const m = s.match(RX); const f = (x = m.map((t) => t).length) => x; return [f(), m[3] === "x"].join(); }
function t4(s) { const m = s.match(RX); if (m[3]) return "three"; while (m[2]) return "two"; return "one"; }
async function main() {
  console.log(t1("a="), t1("a=;4"), t2("a="), t2("a=;1"), t3("a="), t4("a="), t4("a=b"), t4("a=;1"));
  console.log(f1("a=b"), f2("a=b;4"), f3("a=b"), f4("a="), f4("a=q"), f5("a="), f5("b="), f6("b="), f7("a="), f7("a=b;1"), f8("a="));
  console.log(f9("a="), f9(""), f10("a="), f10("a=1"), f10(""), f11("a="), f11(""), f12("a="), f13("a="), f14("a="), f15("a="), f15("a=v"));
  console.log(f16("a=;7"), f16("a="), f17("a="), f17("a=w"), f18("a="), f19("a="), await f20("a="), new K("kk=").s, K.of("") === null);
  console.log(objs, f21("a="), f21(" "), f22("q"), f22("b="), f23("a="), f23(""), f24("x"), f25("a="), f26("a="));
}
main();
