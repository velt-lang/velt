type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(o.m)) return "no"; if (!isMsg(c)) return "no";
if (o.m.kind === "a") {
try {
if (!isMsg(o.m)) { out += typeof o.m; return out; }
o.m = mk(1); if (!isMsg(o.m)) return out + "n";
} finally {

}
await tick();
if ("s" in o.m) {
o.m = mk(7); if (!isMsg(o.m)) return out + "n";
for (let i1 = 0; i1 < 3; i1++) {
await tick();
}

}
} else {
if (isMsg(o.m)) {
const g2 = () => {

return 1; }; g2();
if (o.m.kind === "c" && o.m.t) {
if (!isMsg(o.m)) { out += typeof o.m; return out; }
} else {
if (out.length >= 0) {



} else {


}
o.m = mk(10); if (!isMsg(o.m)) return out + "n";
if (o.m.kind !== "c") {



} else {

}
}
} else {

await tick();
o.m = mk(10);
}

}


if (!isMsg(o.m)) { o.m = mk(0); if (!isMsg(o.m)) return out; }
return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
