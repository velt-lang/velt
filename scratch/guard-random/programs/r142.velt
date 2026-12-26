type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(x)) return "no"; if (!isMsg(c)) return "no";

out += x.kind;
const y1 = x;


for (let i2 = 0; i2 < 3; i2++) {
if (x.kind === "a" && x.v > 2) {
if (!isMsg(x)) { x = mk(0); if (!isMsg(x)) return out; }
} else {
try {
if (x.kind !== "c") {



}
} finally {

}
if (!(x.kind === "b")) {

}
}
}

await tick();
if (x.kind === "a" && x.v > 2) {
if (out.length >= 0) {
if (isMsg(x)) {

} else {

x = mk(11); if (!isMsg(x)) return out + "n";
x = mk(1); if (!isMsg(x)) return out + "n";
}
if (x.kind === "c" && x.n !== undefined) {
x = mk(4);
if (out.length >= 0) {



} else {



}
if (!isMsg(x)) { return out; }
}
} else {
await tick();
if (!isMsg(x)) { x = mk(0); if (!isMsg(x)) return out; }

}
if (x.kind !== "c") {
x = mk(0);
} else {
x = mk(6);
out += JSON.stringify(x);
}
} else {

const y3 = x;


}
return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
