type Msg = { kind: "a"; v: number } | { kind: "b"; s: string } | { kind: "c"; n?: number; t: string | null };
function isMsg(x: unknown): x is Msg { if (typeof x !== "object" || x === null) return false; const k = (x as { kind?: unknown }).kind; return k === "a" || k === "b" || k === "c"; }
const mk = (i: number): unknown => { const j = ((i % 6) + 6) % 6; if (j === 0) return { kind: "a", v: i }; if (j === 1) return { kind: "b", s: "s" + i }; if (j === 2) return { kind: "c", t: null }; if (j === 3) return { kind: "c", n: i, t: "t" + i }; if (j === 4) return i; return { kind: "c", n: 0, t: "" }; };
const tick = () => new Promise<void>((r) => setTimeout(r, 0));
async function f(a: unknown): Promise<string> { let out = ""; let x: unknown = a; const c: unknown = a; const o: { m: unknown } = { m: a }; if (!isMsg(x)) return "no"; if (!isMsg(c)) return "no";
const y1 = x;
out += y1.kind;
out += y1.kind;
if (!isMsg(x)) { return out; }
if (x.kind === "a") {

} else {
out += JSON.stringify(x);
if ("s" in x) {

if ("s" in x) {

} else {

}
if (isMsg(x)) {

out += x.kind;
} else {
if ("s" in x) {


}
if (out.length >= 0) {

}
}
}
}
if (!(x.kind === "b")) {
if (isMsg(x)) {
if (out.length >= 0) {
x = mk(8);
if (out.length >= 0) {
out += JSON.stringify(x);

}
} else {
x = mk(7); if (!isMsg(x)) return out + "n";
if ("s" in x) {

out += x.s.length;

} else {

out += x.kind;
}
}

} else {

}

} else {

x = mk(8);
}
if (out.length >= 0) {

if (out.length >= 0) {
if (out.length >= 0) {
for (let i2 = 0; i2 < 3; i2++) {

out += JSON.stringify(x);
}
} else {

for (let i3 = 0; i3 < 3; i3++) {


}
}
x = mk(9); if (!isMsg(x)) return out + "n";
try {


if (x.kind === "c" && x.n !== undefined) {

}
} finally {

}
}
}
if (isMsg(x)) {
const g4 = () => {

return 1; }; g4();

if (x.kind === "b") {
await tick();

x = mk(9);
} else {
x = mk(3);
}
} else {
try {
if (out.length >= 0) {

}

} finally {

}
}
if (out.length >= 0) {
if (out.length >= 0) {
x = mk(8); if (!isMsg(x)) return out + "n";
if (x.kind === "b") {

const g5 = () => {

return 1; }; g5();
for (let i6 = 0; i6 < 3; i6++) {
out += x.s.length;
}
} else {
if (x.kind === "a" && x.v > 2) {

out += x.v;

} else {

out += x.kind;
}

out += JSON.stringify(x);
}
}
}
return out; }
async function main() { for (let i = 0; i < 6; i++) { try { console.log(i, await f(mk(i))); } catch (e) { console.log(i, "threw", e instanceof TypeError); } } }
main();
