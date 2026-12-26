type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(x)) return "no"; if (!isMsg(c)) return "no";
if (!(x.kind === "b")) {
if ("s" in x) {
x = mk(6);
}
}
if (out.length >= 0) {
if (out.length >= 0) {

if (out.length >= 0) {
if (out.length >= 0) {

} else {

}
x = mk(4); if (!isMsg(x)) return out + "n";
}
x = mk(5); if (!isMsg(x)) return out + "n";
}
} else {
if (out.length >= 0) {
x = mk(2); if (!isMsg(x)) return out + "n";
x = mk(11);
if (out.length >= 0) {

if (out.length >= 0) {


} else {
out += JSON.stringify(x);


}
if (!isMsg(x)) { x = mk(0); if (!isMsg(x)) return out; }
}
} else {
if (!isMsg(x)) { out += typeof x; return out; }

}

}
if (out.length >= 0) {
if (out.length >= 0) {
for (let i1 = 0; i1 < 3; i1++) {


}

} else {

if (out.length >= 0) {

for (let i2 = 0; i2 < 3; i2++) {

}

} else {


}
}

} else {
for (let i3 = 0; i3 < 3; i3++) {


}

}

if (isMsg(x)) {

const g4 = () => {

return 1; }; g4();

} else {


}
const y5 = x;


try {
if (!isMsg(x)) { return out; }

} finally {

}
return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
