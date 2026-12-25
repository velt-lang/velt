// Copies of an `any` holding a function value, a symbol or a `boolean | undefined` share one box
// (any_borrowed.rs): a copied function is the same function (`===`, its captured variables), a
// copied symbol the same symbol, and a union value keeps its value, through arrays, objects,
// records and calls.

const NOOP = () => {};
const T = Symbol.for("t.Template");
const U = Symbol("u");

function counter() {
  let n = 0;
  return () => {
    n++;
    return n;
  };
}

function pass(x) {
  return x;
}

function main() {
  // Function values.
  const fns = [];
  for (let i = 0; i < 3; i++) fns.push(NOOP);
  const held = NOOP;
  console.log(fns[0] === fns[2], fns[1] === held, pass(held) === NOOP);
  const c = counter();
  const a = c;
  const b = pass(a);
  const box = { f: a, g: b };
  console.log((a)(), (b)(), (box.f)(), c());
  console.log(box.f === box.g, a === c);

  // Symbols.
  const syms = [T, T, U];
  const rec = { type: T, other: U };
  const copy = rec["type"];
  console.log(syms[0] === syms[1], syms[0] === syms[2], copy === T, rec["other"] === U, typeof copy);
  console.log(String(copy), String(rec["other"]));

  // Unions of plain values.
  const flags = [true, undefined, false];
  const anys = [];
  for (const f of flags) {
    const v = f;
    anys.push(v);
    anys.push(pass(v));
  }
  console.log(anys.map((v) => String(v)).join(" "));
  console.log(anys[0] === anys[1], anys[2] === anys[3], anys[4] === true);

  // Many copies, then the originals go away: the copies keep their values.
  let keep = [];
  for (let i = 0; i < 1000; i++) {
    const f = i % 2 == 0 ? NOOP : c;
    const s = i % 3 == 0 ? T : U;
    const u = i % 5 == 0 ? undefined : i % 2 == 0;
    keep.push(f);
    keep.push(s);
    keep.push(u);
  }
  let same = 0;
  for (let i = 0; i < keep.length; i += 3) {
    if (keep[i] === NOOP || keep[i] === c) same++;
    if (keep[i + 1] === T || keep[i + 1] === U) same++;
    if (keep[i + 2] === undefined || typeof keep[i + 2] === "boolean") same++;
  }
  keep = [];
  console.log(same, keep.length);
}
main();
