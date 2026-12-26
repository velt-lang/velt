type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(x)) return "no"; if (!isMsg(c)) return "no";
await tick();


if (!(x.kind === "b")) {
x = mk(3); if (!isMsg(x)) return out + "n";
if (!isMsg(x)) { out += typeof x; return out; }

} else {
x = mk(9); if (!isMsg(x)) return out + "n";
if (x.kind === "a" || x.kind === "b") {
for (let i1 = 0; i1 < 3; i1++) {
try {

out += JSON.stringify(x);

} finally {

}

}

} else {
x = mk(9); if (!isMsg(x)) return out + "n";
x = mk(10); if (!isMsg(x)) return out + "n";
}
}
return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
