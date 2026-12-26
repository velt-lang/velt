type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(x)) return "no"; if (!isMsg(c)) return "no";
if (x.kind === "c" && x.t) {
x = mk(1);
if (out.length >= 0) {

}
}
if (out.length >= 0) {
for (let i1 = 0; i1 < 3; i1++) {
if (out.length >= 0) {
if (out.length >= 0) {

} else {

out += JSON.stringify(x);

}
out += JSON.stringify(x);
}
x = mk(2); if (!isMsg(x)) return out + "n";

}
} else {
const g2 = () => {

return 1; }; g2();
if (out.length >= 0) {

} else {
const y3 = x;


if (out.length >= 0) {

} else {
for (let i4 = 0; i4 < 3; i4++) {

out += JSON.stringify(x);
}
for (let i5 = 0; i5 < 3; i5++) {


}
await tick();
}
}
for (let i6 = 0; i6 < 3; i6++) {
x = mk(8); if (!isMsg(x)) return out + "n";

out += JSON.stringify(x);
}
}
if (out.length >= 0) {
if (out.length >= 0) {
if (out.length >= 0) {
if (out.length >= 0) {


}
} else {
for (let i7 = 0; i7 < 3; i7++) {
out += JSON.stringify(x);


}
}
if (!isMsg(x)) { return out; }
for (let i8 = 0; i8 < 3; i8++) {

if (!isMsg(x)) { x = mk(0); if (!isMsg(x)) return out; }
}
}
} else {

try {

const y9 = x;
out += JSON.stringify(y9);

} finally {

}
}
if (!isMsg(x)) { x = mk(0); if (!isMsg(x)) return out; }
const y10 = x;


x = mk(3); if (!isMsg(x)) return out + "n";
return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
