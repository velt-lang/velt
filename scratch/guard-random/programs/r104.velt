type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(c)) return "no"; if (!isMsg(c)) return "no";
if (c.kind === "a" || c.kind === "b") {
if ("s" in c) {
if (!isMsg(c)) { out += typeof c; return out; }
if (out.length >= 0) {
if (!isMsg(c)) { return out; }
} else {
if (out.length >= 0) {


} else {
out += c.kind;


}
if (out.length >= 0) {

}
}
const y1 = c;

out += JSON.stringify(y1);
}
const y2 = c;
out += JSON.stringify(y2);

} else {
if (!isMsg(c)) { return out; }
}
const y3 = c;
out += y3.kind;


try {

if (!isMsg(c)) { out += typeof c; return out; }
} finally {

}
for (let i4 = 0; i4 < 3; i4++) {

}

return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
