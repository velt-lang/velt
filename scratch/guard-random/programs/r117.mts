type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(x)) return "no"; if (!isMsg(c)) return "no";
if (!isMsg(x)) { return out; }
out += JSON.stringify(x);
for (let i1 = 0; i1 < 3; i1++) {
if (x.kind === "a" || x.kind === "b") {
const g2 = () => {

return 1; }; g2();
if (out.length >= 0) {
if (out.length >= 0) {

}

} else {
x = mk(0); if (!isMsg(x)) return out + "n";
}
} else {
out += x.kind;
if (isMsg(x)) {
if (isMsg(x)) {
x.n = undefined;

} else {



}
}
}
for (let i3 = 0; i3 < 3; i3++) {
out += x.kind;
if (x.kind === "a" || x.kind === "b") {
const y4 = x;
out += JSON.stringify(y4);

} else {
x = mk(7);
if (!isMsg(x)) { x = mk(0); if (!isMsg(x)) return out; }
}

}
if (x.kind === "a" || x.kind === "b") continue;
}
for (let i5 = 0; i5 < 3; i5++) {
if (x.kind === "a") {
for (let i6 = 0; i6 < 3; i6++) {
for (let i7 = 0; i7 < 3; i7++) {
out += x.kind;
}
}
if (x.kind === "a" && x.v > 2) continue;

}
x = mk(11); if (!isMsg(x)) return out + "n";
}
const g8 = () => {

return 1; }; g8();

return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
