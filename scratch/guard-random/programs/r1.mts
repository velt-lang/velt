type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(x)) return "no"; if (!isMsg(c)) return "no";
for (let i1 = 0; i1 < 3; i1++) {
const y2 = x;

out += y2.kind;
if (!isMsg(x)) { x = mk(0); if (!isMsg(x)) return out; }
for (let i3 = 0; i3 < 3; i3++) {
x = mk(11); if (!isMsg(x)) return out + "n";
}
}
await tick();
if (x.kind === "c" && x.t) {
for (let i4 = 0; i4 < 3; i4++) {

if (out.length >= 0) {
out += JSON.stringify(x);

x = mk(6); if (!isMsg(x)) return out + "n";
} else {

}
x = mk(11);
}

if (!isMsg(x)) { return out; }
}
if (x.kind === "c" && x.t) {
if (out.length >= 0) {
x.t = null;
for (let i5 = 0; i5 < 3; i5++) {
if (x.kind === "c" && x.t) {



}
if (x.kind === "c" && x.t) {
out += JSON.stringify(x);

x.n = undefined;
}
const g6 = () => {

return 1; }; g6();
}
}
for (let i7 = 0; i7 < 3; i7++) {
if (out.length >= 0) {
x = mk(3);
if (out.length >= 0) {


} else {


}
x = mk(5);
} else {
for (let i8 = 0; i8 < 3; i8++) {



}
}
for (let i9 = 0; i9 < 3; i9++) {

out += JSON.stringify(x);
}

}
}


return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
