type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(c)) return "no"; if (!isMsg(c)) return "no";


if (c.kind === "c" && c.t !== null) {
if (!isMsg(c)) { return out; }
if (!isMsg(c)) { return out; }
} else {

}

if (c.kind === "c" && c.t !== null) {
c.n = 5;
if (out.length >= 0) {

} else {
out += (c.n ?? "-");
out += c.n + 1;
if (out.length >= 0) {
if (!isMsg(c)) { out += typeof c; return out; }
await tick();
} else {
const g1 = () => {
out += String(c.t);
return 1; }; g1();
out += c.n + 1;
}
}
}
out += JSON.stringify(c);
if (out.length >= 0) {
if (!isMsg(c)) { return out; }
if (!isMsg(c)) { out += typeof c; return out; }

} else {
await tick();
}
return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
