type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(o.m)) return "no"; if (!isMsg(c)) return "no";



out += JSON.stringify(o.m);
for (let i1 = 0; i1 < 3; i1++) {
if (out.length >= 0) {
o.m = mk(2);
if (isMsg(o.m)) {


}
if (out.length >= 0) {
if (out.length >= 0) {


}
o.m = mk(5);
o.m = mk(6); if (!isMsg(o.m)) return out + "n";
}
}
if (out.length >= 0) {

} else {

if (out.length >= 0) {

}

}
}
const y2 = o.m;


if (out.length >= 0) {

} else {
if (!isMsg(o.m)) { out += typeof o.m; return out; }
if (out.length >= 0) {
if (out.length >= 0) {

} else {
out += JSON.stringify(o.m);
o.m = mk(6);
}
}
for (let i3 = 0; i3 < 3; i3++) {

}
}
return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
