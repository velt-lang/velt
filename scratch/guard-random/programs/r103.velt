type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(x)) return "no"; if (!isMsg(c)) return "no";


if ("s" in x) {
if (!isMsg(x)) { return out; }
const y1 = x;
out += y1.kind;
y1.s += "x";
if (out.length >= 0) {
const y2 = x;


} else {
try {
for (let i3 = 0; i3 < 3; i3++) {
x.s += "x";
}
if (!isMsg(x)) { out += typeof x; return out; }
} finally {

}
}
} else {
try {
if (out.length >= 0) {


for (let i4 = 0; i4 < 3; i4++) {


}
} else {
if (x.kind === "a") {
x.v += 1;
out += x.v;
}
if (x.kind === "c" && x.t) {
x.n = 5;
}
x = mk(1);
}
if (out.length >= 0) {
if (out.length >= 0) {


} else {


}
if (out.length >= 0) {


} else {
out += JSON.stringify(x);

}
} else {
if (out.length >= 0) {



}
}
} finally {

}
x = mk(4); if (!isMsg(x)) return out + "n";
}
if (x.kind === "b") {
if (!(x.kind === "b")) {
x.s += "x";
x = mk(8);
}
for (let i5 = 0; i5 < 3; i5++) {
const g6 = () => {

return 1; }; g6();

if (!isMsg(x)) { return out; }
}
} else {
if (!isMsg(x)) { out += typeof x; return out; }
}
x = mk(1);
const y7 = x;


return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
